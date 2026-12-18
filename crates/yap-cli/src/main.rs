//! `yap`: línea de comandos para importar, consultar y medir el motor.

use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{PoisonError, RwLock};
use std::time::{Duration, Instant, SystemTime};
use yap_core::hand::Site;
use yap_core::import;
use yap_core::query::{self, Agg, Filter};
use yap_core::stats::{ALL, Stat, position};
use yap_core::store::Db;
use yap_core::watch;

const HELP: &str = "\
yap [--db CARPETA] ORDEN

  import [--samples] RUTA...  importa historiales (.txt), carpetas o copias de
                              seguridad de PokerTracker 4 (.zip)
                              (--samples enseña manos que no se han podido leer)
  stats [NICK]                estadísticas de un jugador (sin nick, las tuyas)
  months [NICK]               resultados mes a mes (sin nick, los tuyos)
  players                     los rivales con más manos
  hand NUMERO                 texto original de una mano
  watch CARPETA...            importa en directo lo que la sala va escribiendo
  feed [--speed N] ORIGEN... DESTINO
                              escribe historiales en DESTINO mano a mano, al ritmo
                              en que se jugaron (N veces más rápido), para probar
                              la importación en directo sin jugar
  check RUTA...               busca errores de lectura en historiales, sin importar
  bench                       mide las consultas principales
  preflop-table ARCHIVO       calcula la tabla de equity preflop (preflop.bin)

La base de datos se guarda en ./data si no se indica --db.";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut dir = PathBuf::from("data");
    if let Some(i) = args.iter().position(|a| a == "--db") {
        if i + 1 >= args.len() {
            eprintln!("--db necesita una carpeta");
            return ExitCode::FAILURE;
        }
        dir = args.remove(i + 1).into();
        args.remove(i);
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match run(&args, dir) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[&str], dir: PathBuf) -> Result<(), Box<dyn Error>> {
    if let ["check", paths @ ..] = args {
        let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        println!("{:#?}", import::check_files(&paths)?);
        return Ok(());
    }
    if let ["feed", rest @ ..] = args {
        return feed(rest);
    }
    if let ["preflop-table", out] = args {
        let t = Instant::now();
        let table = yap_core::preflop::build(|done, all| {
            eprint!("\r{done} de {all} enfrentamientos, {:.0?}", t.elapsed());
        });
        std::fs::write(out, &table)?;
        eprintln!("\n{} enfrentamientos en {:.1?}", table.len() / 8, t.elapsed());
        return Ok(());
    }
    if !matches!(
        args.first(),
        Some(&("import" | "stats" | "months" | "players" | "hand" | "bench" | "watch"))
    ) {
        println!("{HELP}");
        return Ok(());
    }
    let t = Instant::now();
    let mut db = Db::open(&dir)?;
    let opened = t.elapsed();
    match args {
        ["import", "--samples", paths @ ..] => run_import(&mut db, paths, true)?,
        ["import", paths @ ..] => run_import(&mut db, paths, false)?,
        ["watch", paths @ ..] => watch(db, paths)?,
        ["stats", name @ ..] => {
            stats(&db, &name.join(" "))?;
            println!("abrir la base de datos: {opened:.2?}");
        }
        ["months", name @ ..] => months(&db, &name.join(" "))?,
        ["players"] => players(&db),
        ["hand", no] => {
            let no: u64 = no.parse()?;
            let i = db.hands.iter().position(|h| h.game_no == no).ok_or("no está esa mano")?;
            println!("{}", db.raw_text(i as u32)?);
        }
        ["bench"] => {
            println!(
                "{} manos, {} filas, {} jugadores",
                db.hands.len(),
                db.rows.len(),
                db.players.len()
            );
            println!("{opened:>10.2?}  abrir la base de datos");
            benchmarks(&db);
        }
        _ => println!("{HELP}"),
    }
    Ok(())
}

fn run_import(db: &mut Db, paths: &[&str], samples: bool) -> Result<(), Box<dyn Error>> {
    if paths.is_empty() {
        return Err("falta la carpeta o archivo a importar".into());
    }
    let t = Instant::now();
    let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    let mut importer = import::Importer::open(&db.dir)?;
    let shared = RwLock::new(std::mem::take(db));
    let r = importer.import(&shared, &paths, |_| ());
    *db = shared.into_inner().unwrap_or_else(PoisonError::into_inner);
    let r = r?;
    let s = t.elapsed().as_secs_f64();
    println!(
        "{} manos nuevas en {s:.2} s ({:.0} manos/s, {:.0} MB)",
        r.added,
        r.added as f64 / s,
        r.bytes as f64 / 1e6
    );
    println!("{} archivos, {} sin cambios, {} manos repetidas", r.files, r.unchanged, r.duplicates);
    for (e, n) in &r.errors {
        println!("  {n} descartadas: {}", e.label());
    }
    if samples {
        for (e, text) in &r.samples {
            println!("\n=== {e:?}\n{text}");
        }
    }
    Ok(())
}

/// Filtro de cash de un jugador; sin nombre, el propio usuario en todas las salas.
fn player_filter(db: &Db, name: &str) -> Result<Filter, Box<dyn Error>> {
    let ids: Vec<u32> = if name.is_empty() {
        db.heroes()
    } else {
        (0..db.players.len() as u32).filter(|&p| db.players[p as usize].name == name).collect()
    };
    if ids.is_empty() {
        return Err(format!("no hay manos de «{name}»").into());
    }
    Ok(Filter { players: Some(ids), ..Default::default() })
}

fn months(db: &Db, name: &str) -> Result<(), Box<dyn Error>> {
    println!("    mes     manos    ganancia  bb/100");
    for ((y, m), a) in query::by_month(db, &player_filter(db, name)?) {
        println!("{y}-{m:02} {:>9} {:>9.2} € {:>7.2}", a.hands, a.net as f64 / 100.0, a.bb100());
    }
    Ok(())
}

fn stats(db: &Db, name: &str) -> Result<(), Box<dyn Error>> {
    let f = player_filter(db, name)?;
    let a = query::total(db, &f);
    println!(
        "{} manos, {:+.2} €, {:+.2} bb/100, AF {:.2}\n",
        a.hands,
        a.net as f64 / 100.0,
        a.bb100(),
        a.af().unwrap_or(0.0)
    );
    for &s in ALL {
        println!(
            "{:<32} {:>6} %   {} / {}",
            s.label(),
            pct(&a, s),
            a.acts[s as usize],
            a.opps[s as usize]
        );
    }
    println!("\n{:<32} {}", "", COLUMNS);
    for (p, a) in query::by_position(db, &f).iter().enumerate().filter(|(_, a)| a.hands > 0) {
        println!("{:<32} {}", position::name(p as u8), columns(a));
    }
    println!();
    Ok(())
}

fn players(db: &Db) {
    let me = db.heroes();
    let all = query::by_player(db, &Filter::default());
    let mut ids: Vec<usize> = (0..all.len()).filter(|&i| !me.contains(&(i as u32))).collect();
    ids.sort_by_key(|&i| std::cmp::Reverse(all[i].hands));
    println!("{:<32} {}", "", COLUMNS);
    for &i in ids.iter().take(25) {
        let p = &db.players[i];
        println!("{:<21} {:<10} {}", p.name, Site::name(p.site), columns(&all[i]));
    }
}

const COLUMNS: &str = "  manos  bb/100   VPIP    PFR   3bet";

fn columns(a: &Agg) -> String {
    let [v, p, t] = [Stat::Vpip, Stat::Pfr, Stat::ThreeBet].map(|s| pct(a, s));
    format!("{:>7} {:>7.1} {v:>6} {p:>6} {t:>6}", a.hands, a.bb100())
}

fn pct(a: &Agg, s: Stat) -> String {
    a.pct(s).map_or("-".into(), |v| format!("{v:.1}"))
}

fn benchmarks(db: &Db) {
    let all = Filter::default();
    bench("todas las estadísticas de todos los jugadores", || query::by_player(db, &all));
    let btn = Filter { positions: 1 << position::BTN, from: 1_767_225_600, ..Default::default() };
    bench("lo mismo: botón, cash, desde 2026", || query::by_player(db, &btn));
    let me = Filter { players: Some(db.heroes()), ..Default::default() };
    bench("tus totales", || query::total(db, &me));
    bench("tus totales por posición", || query::by_position(db, &me));
    bench("tus totales por mes", || query::by_month(db, &me));
    bench("tu gráfica", || query::curve(db, &query::select(db, &me), 1200));
    bench("  · solo tus manos por fecha", || query::select(db, &me));
    let mine = query::select(db, &me);
    let ordered =
        mine.windows(2).all(|w| db.rows.time[w[0] as usize] <= db.rows.time[w[1] as usize]);
    println!("    ({} filas, {} cuentas, por fecha: {ordered})", mine.len(), db.heroes().len());
    bench("  · solo la curva", || query::curve(db, &mine, 1200));
    let mut ids: Vec<u32> = (0..db.players.len() as u32).collect();
    ids.sort_by_key(|&p| std::cmp::Reverse(db.count_of(p)));
    let table: Vec<Filter> = ids.iter().skip(5).take(6).map(|&p| Filter::player(p)).collect();
    bench("HUD: una mesa con 6 de los rivales más frecuentes", || {
        table.iter().map(|f| query::total(db, f)).collect::<Vec<_>>()
    });
    let middle = db.hands.len() as u32 / 2;
    bench("recuperar el texto de una mano", || db.raw_text(middle));
}

/// Mediana y peor caso de 51 repeticiones.
fn bench<T>(what: &str, mut f: impl FnMut() -> T) {
    let mut t = [std::time::Duration::ZERO; 51];
    for d in &mut t {
        let start = Instant::now();
        std::hint::black_box(f());
        *d = start.elapsed();
    }
    t.sort();
    println!("{:>10.2?}  {what}  (peor: {:.2?})", t[25], t[50]);
}

/// Importa lo que haya y después cada mano según llega, diciendo cuánto ha tardado.
fn watch(db: Db, paths: &[&str]) -> Result<(), Box<dyn Error>> {
    if paths.is_empty() {
        return Err("falta la carpeta que vigilar".into());
    }
    let roots: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    let mut importer = import::Importer::open(&db.dir)?;
    let shared = RwLock::new(db);
    let r = importer.import(&shared, &roots, |_| ())?;
    println!("{} manos nuevas al empezar; vigilando (Ctrl+C para acabar)", r.added);
    let mut w = watch::Watch::new(&roots);
    loop {
        let changed = w.next(Duration::from_secs(1));
        if changed.is_empty() {
            continue;
        }
        let written = changed
            .iter()
            .filter_map(|p| std::fs::metadata(p).ok()?.modified().ok())
            .max()
            .unwrap_or_else(SystemTime::now);
        let t = Instant::now();
        let r = importer.import(&shared, &changed, |_| ())?;
        let lag = SystemTime::now().duration_since(written).unwrap_or_default();
        let total = shared.read().map_or(0, |d| d.hands.len());
        if r.added > 0 || r.pending > 0 {
            println!(
                "+{} manos ({total}), {} a medias: {:.1} ms desde que se escribió, {:.1} ms importando",
                r.added,
                r.pending,
                lag.as_secs_f64() * 1000.0,
                t.elapsed().as_secs_f64() * 1000.0
            );
        }
        for (e, n) in &r.errors {
            println!("  {n} descartadas: {}", e.label());
        }
    }
}

/// Copia historiales a otra carpeta mano a mano, al ritmo en que se jugaron.
fn feed(args: &[&str]) -> Result<(), Box<dyn Error>> {
    let mut args = args.to_vec();
    let mut speed = 1.0;
    if let Some(i) = args.iter().position(|a| *a == "--speed") {
        speed = args.get(i + 1).ok_or("--speed necesita un número")?.parse::<f64>()?;
        args.drain(i..i + 2);
    }
    let Some((dest, sources)) = args.split_last().filter(|(_, s)| !s.is_empty()) else {
        return Err("hace falta al menos un origen y la carpeta de destino".into());
    };
    let sources: Vec<PathBuf> = sources.iter().map(PathBuf::from).collect();
    let feed = yap_core::feed::Feed::load(&sources)?;
    let n = feed.hands.len();
    println!("{n} manos de {} archivos, a {speed}x", feed.files.len());
    feed.run(&PathBuf::from(dest), speed, |i, h| {
        let name = feed.files[h.file].file_name().unwrap_or_default().to_string_lossy();
        println!("{} de {n}: {name}", i + 1);
    })?;
    Ok(())
}
