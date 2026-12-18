//! Importación en directo: archivos que crecen mano a mano, manos a medias, archivos
//! movidos por PokerTracker 4 y muchos segmentos pequeños. Nicks inventados.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use yap_core::import::Importer;
use yap_core::query::{Filter, Spot, by_player, hands_where, select, total};
use yap_core::stats::{Stat, position};
use yap_core::store::Db;

/// Una mano de 888 como las escribe la sala (CRLF y líneas en blanco detrás). Cambia
/// el número, la hora y quién está en el asiento 3, para que vayan entrando jugadores.
fn hand(no: u64, rival: &str) -> String {
    let (h, m) = (10 + no / 60 % 10, no % 60);
    format!(
        "#Game No : {no}
***** 888.es Hand History for Game {no} *****
0,50 €/1 € Blinds No Limit Holdem - *** 01 02 2026 {h:02}:{m:02}:00
Table Uno 6 Max (Real Money)
Seat 1 is the button
Total number of players : 3
Seat 1: Yo ( 100 € )
Seat 2: Ana ( 100 € )
Seat 3: {rival} ( 100 € )
Ana posts small blind [0,50 €]
{rival} posts big blind [1 €]
** Dealing down cards **
Dealt to Yo [ Ah, Kh ]
Yo raises [2,50 €]
Ana folds
{rival} calls [1,50 €]
** Dealing flop ** [ 2c, 7d, Kc ]
{rival} checks
Yo bets [3 €]
{rival} folds
** Summary **
Yo collected [ 5,50 € ]



"
    )
    .replace('\n', "\r\n")
}

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("yap-live-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("db")).unwrap();
        fs::create_dir_all(dir.join("sala")).unwrap();
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn append(path: &Path, text: &str) {
    let mut f = OpenOptions::new().create(true).append(true).open(path).unwrap();
    f.write_all(text.as_bytes()).unwrap();
}

#[test]
fn growing_file_is_read_once_and_cut_hands_wait() {
    let tmp = Temp::new("grow");
    let db = RwLock::new(Db::open(&tmp.0.join("db")).unwrap());
    let mut imp = Importer::open(&tmp.0.join("db")).unwrap();
    let file = tmp.0.join("sala").join("888.es20260201 Uno 0,50 €-1 € No Limit Holdem.txt");
    let dir = [tmp.0.join("sala")];

    append(&file, &(hand(1, "Beto") + &hand(2, "Beto")));
    let r = imp.import(&db, &dir, |_| ()).unwrap();
    assert_eq!((r.added, r.pending, r.duplicates), (2, 0, 0));

    // La sala está escribiendo la tercera: la mitad no cuenta como error ni avanza.
    let third = hand(3, "Carla");
    let (a, b) = third.split_at(third.find("** Summary").unwrap());
    append(&file, a);
    let r = imp.import(&db, &dir, |_| ()).unwrap();
    assert_eq!((r.added, r.pending, r.errors.len()), (0, 1, 0));
    // Ya leída la parte buena, solo se lee lo que falta.
    let before = fs::metadata(&file).unwrap().len();
    append(&file, b);
    append(&file, &hand(4, "Carla"));
    let r = imp.import(&db, &dir, |_| ()).unwrap();
    assert_eq!((r.added, r.pending, r.duplicates), (2, 0, 0));
    assert!(r.bytes < fs::metadata(&file).unwrap().len() - before + 1024, "{} bytes", r.bytes);

    // Sin cambios no se lee nada.
    let r = imp.import(&db, &dir, |_| ()).unwrap();
    assert_eq!((r.unchanged, r.bytes), (1, 0));

    // Otro importador (la aplicación al abrirse otra vez) sigue donde se quedó.
    let mut again = Importer::open(&tmp.0.join("db")).unwrap();
    append(&file, &hand(5, "Beto"));
    let r = again.import(&db, &dir, |_| ()).unwrap();
    assert_eq!((r.added, r.duplicates), (1, 0));
    assert_eq!(db.read().unwrap().hands.len(), 5);
}

#[test]
fn moved_file_is_recognized_and_rewritten_file_is_reread() {
    let tmp = Temp::new("moved");
    let db = RwLock::new(Db::open(&tmp.0.join("db")).unwrap());
    let mut imp = Importer::open(&tmp.0.join("db")).unwrap();
    let name = "888.es20260201 Uno 0,50 €-1 € No Limit Holdem.txt";
    let file = tmp.0.join("sala").join(name);
    let text: String = (1..=20).map(|n| hand(n, "Beto")).collect();
    append(&file, &text);
    imp.import(&db, &[tmp.0.join("sala")], |_| ()).unwrap();

    // PokerTracker 4 lo mueve a otra carpeta y después la sala añade una mano.
    let processed = tmp.0.join("Processed").join("2026").join("02-01");
    fs::create_dir_all(&processed).unwrap();
    fs::rename(&file, processed.join(name)).unwrap();
    append(&processed.join(name), &hand(21, "Beto"));
    let r = imp.import(&db, std::slice::from_ref(&tmp.0), |_| ()).unwrap();
    assert_eq!((r.added, r.duplicates), (1, 0));
    assert!(r.bytes < 2 * hand(21, "Beto").len() as u64, "{} bytes", r.bytes);

    // La sala vuelve a crear el archivo en su sitio con una mano nueva: se lee entero.
    append(&file, &hand(22, "Beto"));
    let r = imp.import(&db, &[tmp.0.join("sala")], |_| ()).unwrap();
    assert_eq!((r.added, r.duplicates), (1, 0));
    // Y si alguien lo reescribe con otro contenido del mismo tamaño o más, también.
    fs::write(&file, hand(23, "Beto") + &hand(22, "Beto")).unwrap();
    let r = imp.import(&db, &[tmp.0.join("sala")], |_| ()).unwrap();
    assert_eq!((r.added, r.duplicates), (1, 1));
}

#[test]
fn many_small_imports_are_merged_and_queries_see_everything() {
    let tmp = Temp::new("merge");
    let dir = tmp.0.join("db");
    let db = RwLock::new(Db::open(&dir).unwrap());
    let mut imp = Importer::open(&dir).unwrap();
    let file = tmp.0.join("sala").join("mesa.txt");
    let rivals = ["Beto", "Carla", "Dani", "Eva", "Fede"];
    for n in 1..=150u64 {
        // A veces llegan dos a la vez, como con varias mesas.
        append(&file, &hand(n, rivals[n as usize % 5]));
        if n % 7 != 0 {
            imp.import(&db, std::slice::from_ref(&file), |_| ()).unwrap();
        }
        let db = db.read().unwrap();
        let me = Filter { players: Some(db.heroes()), ..Default::default() };
        let rows = select(&db, &me);
        assert!(rows.is_sorted_by_key(|&i| db.rows.time[i as usize]));
    }
    let segments = || {
        fs::read_dir(&dir)
            .unwrap()
            .filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "seg"))
            .count()
    };
    // 4 por nivel como mucho: 1, 4, 16, 64…
    assert!(segments() <= 12, "{} segmentos", segments());
    let db = db.into_inner().unwrap();
    assert_eq!(db.hands.len(), 150);

    // Lo mismo que se ve al abrir la base desde cero, con todo en la zona principal.
    let again = Db::open(&dir).unwrap();
    let all = Filter::default();
    assert_eq!(by_player(&again, &all), by_player(&db, &all));
    assert_eq!(total(&again, &all), total(&db, &all));
    for (i, h) in again.hands.iter().enumerate() {
        let raw = again.raw_text(i as u32).unwrap();
        assert!(raw.contains(&format!("Game {} ", h.game_no)), "mano {i}");
        assert_eq!(raw, db.raw_text(i as u32).unwrap());
    }
    let me = Filter { players: Some(again.heroes()), ..Default::default() };
    assert_eq!(total(&again, &me).hands, 150);
}

#[test]
fn interrupted_merge_is_finished_on_open() {
    let tmp = Temp::new("cut");
    let dir = tmp.0.join("db");
    let db = RwLock::new(Db::open(&dir).unwrap());
    let mut imp = Importer::open(&dir).unwrap();
    let file = tmp.0.join("sala").join("mesa.txt");
    let mut copies = Vec::new();
    for n in 1..=4u64 {
        append(&file, &hand(n, "Beto"));
        if n == 3 {
            // Lo que había antes de juntar los cuatro primeros.
            for e in fs::read_dir(&dir).unwrap() {
                let p = e.unwrap().path();
                copies.push((p.clone(), fs::read(&p).unwrap()));
            }
        }
        imp.import(&db, std::slice::from_ref(&file), |_| ()).unwrap();
    }
    // Como si se hubiera cortado la luz antes de borrar los juntados.
    for (p, bytes) in &copies {
        if p.extension().is_some_and(|x| x == "seg" || x == "raw") {
            fs::write(p, bytes).unwrap();
        }
    }
    let again = Db::open(&dir).unwrap();
    assert_eq!(again.hands.len(), 4);
    let left = fs::read_dir(&dir)
        .unwrap()
        .filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "seg"))
        .count();
    assert_eq!(left, 1);
}

#[test]
fn villain_and_position_conditions() {
    let tmp = Temp::new("rival");
    let dir = tmp.0.join("db");
    let db = RwLock::new(Db::open(&dir).unwrap());
    let mut imp = Importer::open(&dir).unwrap();
    let file = tmp.0.join("sala").join("mesa.txt");
    let rivals = ["Beto", "Carla", "Dani", "Eva", "Fede"];
    for n in 1..=50u64 {
        append(&file, &hand(n, rivals[n as usize % 5]));
    }
    imp.import(&db, std::slice::from_ref(&file), |_| ()).unwrap();
    let db = db.into_inner().unwrap();
    let me = db.heroes();
    let id = |name: &str| db.players.iter().position(|p| p.name == name).unwrap() as u32;
    // Lo del rival se pide sobre los demás; el usuario se salta.
    let mine = |villain: Filter| {
        let hands = hands_where(&db, &villain, &me);
        let f =
            Filter { players: Some(me.clone()), hands: Some(hands.into()), ..Default::default() };
        total(&db, &f).hands
    };
    let mask = |p: u8| 1u16 << p;
    assert_eq!(mine(Filter::player(id("Beto"))), 10);
    // Ana está siempre en la ciega pequeña y se retira; el del asiento 3 iguala en la grande.
    assert_eq!(mine(Filter { positions: mask(position::SB), ..Default::default() }), 50);
    assert_eq!(mine(Filter { positions: mask(position::BTN), ..Default::default() }), 0);
    let did = |s: Stat| Filter { did: s.bit(), ..Default::default() };
    assert_eq!(mine(did(Stat::CallOpen)), 50);
    assert_eq!(mine(Filter { positions: mask(position::BB), ..did(Stat::FoldToOpen) }), 0);
    assert_eq!(mine(Filter { positions: mask(position::SB), ..did(Stat::FoldToOpen) }), 50);
    // El usuario mismo no cuenta como rival: él es quien abre.
    assert_eq!(mine(did(Stat::Rfi)), 0);

    // Jugadas en una posición y contra quien abrió (las derivadas de los HUD).
    let spot = |stat: Stat, at: u8, vs: u16| Filter {
        players: Some(me.clone()),
        spots: vec![Spot { stat: stat.bit(), positions: mask(at), openers: vs }],
        ..Default::default()
    };
    assert_eq!(total(&db, &spot(Stat::Rfi, position::BTN, u16::MAX)).hands, 50);
    assert_eq!(total(&db, &spot(Stat::Rfi, position::CO, u16::MAX)).hands, 0);
    let bb_vs_btn = Filter {
        spots: vec![Spot {
            stat: Stat::CallOpen.bit(),
            positions: mask(position::BB),
            openers: mask(position::BTN),
        }],
        ..Default::default()
    };
    assert_eq!(total(&db, &bb_vs_btn).hands, 50);
    let bb_vs_co = Filter {
        spots: vec![Spot {
            stat: Stat::CallOpen.bit(),
            positions: mask(position::BB),
            openers: mask(position::CO),
        }],
        ..Default::default()
    };
    assert_eq!(total(&db, &bb_vs_co).hands, 0);
}
