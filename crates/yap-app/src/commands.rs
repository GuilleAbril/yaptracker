//! Órdenes que puede dar la interfaz. Todas son `async` para que Tauri las ejecute
//! fuera del hilo de la ventana, que nunca debe pararse.

use crate::dto::{AggDto, CurveDto, FilterDto, Game, Group, HudDto, groups, numbered};
use crate::state::{App, lock};
use serde::Serialize;
use std::cmp::Ordering;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use yap_core::analyze::analyze;
use yap_core::hand::{Act, Hand, Site};
use yap_core::import::ANONYMOUS;
use yap_core::parse;
use yap_core::query::{self, Agg, Filter};
use yap_core::ranges::Saved;
use yap_core::stats::{ALL, position};
use yap_core::store::Db;

type Result<T> = std::result::Result<T, String>;
type Shared<'a> = State<'a, Arc<App>>;

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

#[derive(Serialize)]
pub struct Boot {
    /// Estadísticas de base: clave, nombre y nombre corto (el de los HUD).
    stats: Vec<(&'static str, &'static str, &'static str)>,
    /// Las derivadas de los HUD (una de base en unas posiciones), para los filtros.
    derived: Vec<yap_core::hud::StatDef>,
    positions: Vec<&'static str>,
    sites: Vec<(u8, &'static str)>,
    heroes: Vec<PlayerId>,
    hands: usize,
    players: usize,
    first: u32,
    last: u32,
    /// Ciegas grandes que hay en cash y en torneos.
    limits: [Vec<u32>; 2],
    sources: Vec<PathBuf>,
    /// Salas marcadas para «Mientras juegas» con su carpeta.
    rooms_on: usize,
    live_at_start: bool,
    dir: PathBuf,
    open_ms: f64,
    /// Importación en directo encendida.
    live: bool,
    /// Archivos por volver a importar: la base era de otro formato y se ha apartado.
    reimport: usize,
}

#[derive(Serialize)]
pub struct PlayerId {
    id: u32,
    name: String,
    site: u8,
}

fn player_id(db: &Db, id: u32) -> PlayerId {
    let p = &db.players[id as usize];
    PlayerId { id, name: p.name.clone(), site: p.site }
}

/// Lo que la interfaz necesita saber al arrancar y después de importar.
#[tauri::command(async)]
pub fn boot(app: Shared) -> Result<Boot> {
    let open_ms = app.opened()?.as_secs_f64() * 1000.0;
    let db = app.read()?;
    let config = app.config();
    let limits = |g: Game| {
        let (on, off) = g.kinds();
        query::limits(&db, on, off)
    };
    Ok(Boot {
        stats: yap_core::hud::catalog(),
        derived: app.huds().stats.clone(),
        positions: (0..position::COUNT as u8).map(position::name).collect(),
        sites: crate::rooms::SITES.map(|s| (s, Site::name(s))).to_vec(),
        heroes: db.heroes().into_iter().map(|p| player_id(&db, p)).collect(),
        hands: db.hands.len(),
        players: db.players.len(),
        first: db.hands.iter().map(|h| h.time).min().unwrap_or(0),
        last: db.hands.iter().map(|h| h.time).max().unwrap_or(0),
        limits: [limits(Game::Cash), limits(Game::Tourney)],
        sources: config.sources.clone(),
        rooms_on: crate::rooms::watched(&config).len(),
        live_at_start: config.live_at_start,
        dir: app.dir.clone(),
        open_ms,
        live: app.live.load(std::sync::atomic::Ordering::Relaxed),
        reimport: crate::state::lock(&app.reimport).len(),
    })
}

/// Los archivos que hay que volver a importar porque la base era de otro formato. Se
/// dan una vez: quien los pide los importa.
#[tauri::command]
pub fn take_reimport(app: Shared) -> Vec<PathBuf> {
    std::mem::take(&mut *crate::state::lock(&app.reimport))
}

#[derive(Serialize)]
pub struct Summary {
    total: AggDto,
    curve: CurveDto,
    /// Clave: año * 100 + mes.
    months: Vec<Group>,
    limits: Vec<Group>,
    positions: Vec<Group>,
    sizes: Vec<Group>,
    /// Clave: `cards::hole_class`, o 169 si no se vieron.
    holes: Vec<Group>,
    ms: f64,
}

/// Todo lo que enseña la pantalla de resumen, en una sola petición.
#[tauri::command(async)]
pub fn summary(app: Shared, filter: FilterDto, points: usize) -> Result<Summary> {
    let t = Instant::now();
    let db = &*app.read()?;
    let f = &filter.one(db);
    let ((curve, months), ((limits, positions), (sizes, holes))) = rayon::join(
        || {
            rayon::join(
                || query::curve(db, &query::select(db, f), points),
                || query::by_month(db, f),
            )
        },
        || {
            rayon::join(
                || rayon::join(|| query::by_limit(db, f), || query::by_position(db, f)),
                || rayon::join(|| query::by_table_size(db, f), || query::by_hole(db, f)),
            )
        },
    );
    Ok(Summary {
        total: (&query::total(db, f)).into(),
        curve: curve.into(),
        months: groups(months.into_iter().map(|((y, m), a)| (y * 100 + m, a))),
        limits: groups(limits),
        positions: numbered(positions),
        sizes: numbered(sizes),
        holes: numbered(holes),
        ms: ms(t),
    })
}

#[derive(Serialize)]
pub struct Selected {
    count: usize,
    net: i64,
    bb: f64,
    ev: i64,
    ev_bb: f64,
    ms: f64,
}

/// Prepara la lista de manos; después se piden trozos con `hands_page`.
#[tauri::command(async)]
pub fn select_hands(app: Shared, filter: FilterDto, sort: String, desc: bool) -> Result<Selected> {
    let t = Instant::now();
    let db = app.read()?;
    let r = &db.rows;
    let rows = app.select(&db, filter.one(&db), sort, desc);
    let net = rows.iter().map(|&i| r.net[i as usize] as i64).sum();
    let milli: i64 = rows.iter().map(|&i| r.milli_bb[i as usize] as i64).sum();
    let ev = rows.iter().map(|&i| r.ev[i as usize] as i64).sum();
    let ev_milli: i64 = rows.iter().map(|&i| r.ev_milli_bb[i as usize] as i64).sum();
    let count = rows.len();
    let (bb, ev_bb) = (milli as f64 / 1000.0, ev_milli as f64 / 1000.0);
    Ok(Selected { count, net, bb, ev, ev_bb, ms: ms(t) })
}

#[derive(Serialize)]
pub struct HandItem {
    hand: u32,
    player: u32,
    time: u32,
    sb: u32,
    bb: u32,
    kind: u8,
    site: u8,
    position: u8,
    players: u8,
    hole: [u8; 2],
    board: [u8; 5],
    net: i32,
    net_bb: f64,
    ev: i32,
    ev_bb: f64,
}

#[tauri::command(async)]
pub fn hands_page(app: Shared, from: usize, count: usize) -> Result<Vec<HandItem>> {
    let db = app.read()?;
    let r = &db.rows;
    let item = |&i: &u32| {
        let i = i as usize;
        let h = &db.hands[r.hand[i] as usize];
        HandItem {
            hand: r.hand[i],
            player: r.player[i],
            time: h.time,
            sb: h.sb,
            bb: h.bb,
            kind: h.kind,
            site: h.site,
            position: r.position[i],
            players: h.players,
            hole: r.hole[i],
            board: h.board,
            net: r.net[i],
            net_bb: r.milli_bb[i] as f64 / 1000.0,
            ev: r.ev[i],
            ev_bb: r.ev_milli_bb[i] as f64 / 1000.0,
        }
    };
    Ok(app.selection(&db).iter().skip(from).take(count.min(1000)).map(item).collect())
}

#[derive(Serialize)]
pub struct Replay {
    game_no: String,
    time: u32,
    site: u8,
    sb: i64,
    bb: i64,
    snap: bool,
    tourney: bool,
    table: String,
    button: u8,
    board: [u8; 5],
    runouts: u8,
    rake: i64,
    /// Dinero que puso la sala en el bote.
    bonus: i64,
    hero: Option<u8>,
    showdown: bool,
    seats: Vec<SeatDto>,
    actions: Vec<ActionDto>,
    raw: String,
    /// Asientos de la mesa (contando los vacíos), para ponerlos como en la sala.
    ring: u8,
    /// Dónde van los paneles del HUD en uso (`yap_core::hud::Layout::places`).
    places: std::collections::BTreeMap<String, [f32; 2]>,
}

#[derive(Serialize)]
pub struct SeatDto {
    id: Option<u32>,
    no: u8,
    /// Sitio en la mesa contando desde el usuario (0 abajo), como en el HUD de mesa.
    slot: Option<u8>,
    name: String,
    stack: i64,
    cards: [u8; 2],
    active: bool,
    position: Option<u8>,
    won: i64,
    returned: i64,
    net: i64,
    hud: Option<HudDto>,
}

#[derive(Serialize)]
pub struct ActionDto {
    seat: u8,
    act: &'static str,
    street: u8,
    amount: i64,
    dead: i64,
    all_in: bool,
}

fn act_name(a: Act) -> &'static str {
    match a {
        Act::PostSb => "sb",
        Act::PostBb => "bb",
        Act::PostDead => "dead",
        Act::Ante => "ante",
        Act::Fold => "fold",
        Act::Check => "check",
        Act::Call => "call",
        Act::Bet => "bet",
        Act::Raise => "raise",
    }
}

/// Una mano entera, releída de su texto original, con el HUD de cada uno. El HUD sale
/// de las manos entre `from` y `to` (las fechas del filtro); con `upto`, solo de las
/// anteriores a esta, como se habría visto en la mesa.
#[tauri::command(async)]
pub fn replay(
    app: Shared,
    window: tauri::Window,
    hand: u32,
    upto: bool,
    from: Option<u32>,
    to: Option<u32>,
) -> Result<Replay> {
    let db = app.read()?;
    let raw = db.raw_text(hand).map_err(text)?;
    let h: Hand = parse::parse(raw.as_bytes()).map_err(|e| format!("mano ilegible: {e:?}"))?;
    let mut rows = Vec::new();
    analyze(&h, &mut rows);
    // Las estadísticas de cada uno, del mismo tipo de juego que la mano.
    let (kind_on, kind_off) = if h.tourney { Game::Tourney } else { Game::Cash }.kinds();
    let huds = app.huds();
    let notes = app.notes();
    let used: Vec<u8> = h.seats.iter().map(|s| s.no).collect();
    let ring = yap_core::hud::ring(h.site, h.max_seats, &used);
    let hero = h.hero.map_or(ring.first().copied().unwrap_or(1), |i| h.seats[i as usize].no);
    let mut panels = Vec::new();
    let seats = h.seats.iter().enumerate().map(|(i, s)| {
        let name =
            if s.anon { ANONYMOUS.into() } else { String::from_utf8_lossy(s.name).into_owned() };
        let id = find_player(&db, h.site as u8, &name).filter(|_| !s.anon);
        let panel = id.map(|p| {
            let to = to.unwrap_or(u32::MAX);
            let to = if upto { to.min(h.time.saturating_sub(1)) } else { to };
            let from = from.unwrap_or(0);
            let f = Filter { kind_on, kind_off, from, to, ..Filter::player(p) };
            let mut panel = huds.panel(&query::by_spot(&db, &f), &name);
            panel.note = notes.get(h.site as u8, &name).to_string();
            panel
        });
        let hud = panel.as_ref().map(HudDto::from);
        let note_to = (h.hero != Some(i as u8)).then(|| (h.site as u8, name.clone()));
        panels.push(panel.map(|panel| crate::state::Seated { panel, note_to }));
        SeatDto {
            id,
            no: s.no,
            slot: yap_core::hud::slot(&ring, s.no, hero),
            name,
            stack: s.stack,
            cards: s.cards,
            active: s.active,
            position: rows.iter().find(|r| r.seat as usize == i).map(|r| r.position),
            won: s.won,
            returned: s.returned,
            net: s.net(),
            hud,
        }
    });
    let seats: Vec<SeatDto> = seats.collect();
    lock(&app.replays).insert(window.label().to_string(), panels);
    let actions = h.actions.iter().map(|a| ActionDto {
        seat: a.seat,
        act: act_name(a.act),
        street: a.street as u8,
        amount: a.amount,
        dead: a.dead,
        all_in: a.all_in,
    });
    Ok(Replay {
        // Como texto: un número de mano puede no caber en un número de JavaScript.
        game_no: h.game_no.to_string(),
        time: h.time,
        site: h.site as u8,
        sb: h.sb,
        bb: h.bb,
        snap: h.snap,
        tourney: h.tourney,
        table: String::from_utf8_lossy(h.table).into_owned(),
        button: h.button,
        board: h.board,
        runouts: h.runouts,
        rake: h.rake,
        bonus: h.bonus,
        hero: h.hero,
        showdown: h.showdown,
        seats,
        actions: actions.collect(),
        raw: raw.clone(),
        ring: ring.len().max(2) as u8,
        places: huds.active().places.clone(),
    })
}

/// Dónde pinta el HUD un reproductor en su ventana (encima, con `yap_hud`, para que los
/// paneles puedan salirse de ella): la mesa en la página y el sitio de cada panel, en
/// píxeles de la ventana. Sin nada, no se pinta.
#[derive(serde::Deserialize)]
pub struct LayerDto {
    area: [i32; 4],
    ring: u8,
    reset: u32,
    /// Tamaño de los paneles (`yap_hud::TableView::scale`).
    scale: f32,
    seats: Vec<LayerSeat>,
}

#[derive(serde::Deserialize)]
pub struct LayerSeat {
    /// Asiento en la mano (como en `Replay::seats`) y sitio en la mesa.
    seat: usize,
    slot: u8,
    /// El panel va centrado en `x`, encima de `y` si `above` y si no debajo; en píxeles
    /// desde la esquina de la mesa.
    x: f32,
    y: f32,
    above: bool,
}

#[tauri::command]
pub fn hud_layer(app: Shared, window: tauri::WebviewWindow, layer: Option<LayerDto>) -> Result<()> {
    let label = window.label().to_string();
    let Some(l) = layer else {
        lock(&app.layers).remove(&label);
        yap_hud::refresh();
        return Ok(());
    };
    let hwnd = window.hwnd().map_err(text)?.0 as isize;
    let huds = app.huds();
    let layout = huds.active();
    let panels = lock(&app.replays).get(&label).cloned().unwrap_or_default();
    let seats = l
        .seats
        .iter()
        .filter_map(|s| {
            let crate::state::Seated { panel, note_to } = panels.get(s.seat)?.clone()?;
            Some(yap_hud::SeatView {
                slot: s.slot,
                name: panel_name(&panel),
                panel,
                at: layout.place(l.ring, s.slot),
                anchor: Some((s.x, s.y, s.above)),
                note_to,
            })
        })
        .collect();
    let view = yap_hud::TableView {
        max_seats: l.ring,
        seats,
        area: Some(l.area),
        reset: l.reset,
        scale: Some(l.scale.clamp(0.5, 1.5)),
    };
    lock(&app.layers).insert(label, (hwnd, view));
    yap_hud::refresh();
    Ok(())
}

/// El nick de un panel (la celda con el nombre), para el título de todo lo del jugador.
fn panel_name(p: &yap_core::hud::Panel) -> String {
    p.lines
        .iter()
        .flatten()
        .find(|c| c.value == yap_core::hud::Value::Name)
        .map(|c| c.text.clone())
        .unwrap_or_default()
}

fn find_player(db: &Db, site: u8, name: &str) -> Option<u32> {
    let key = yap_core::store::PlayerKey { site, name: name.into() };
    db.player_ids.get(&key).copied()
}

#[derive(Serialize)]
pub struct Players {
    count: usize,
    rows: Vec<PlayerRow>,
    ms: f64,
}

#[derive(Serialize)]
pub struct PlayerRow {
    #[serde(flatten)]
    player: PlayerId,
    #[serde(flatten)]
    agg: AggDto,
}

/// Rivales que pasan el filtro. `sort` es `name`, `hands`, `net`, `bb`, `bb100`, `af` o el
/// número de una estadística; quien no tenga dato va siempre al final.
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub fn players(
    app: Shared,
    filter: FilterDto,
    sort: String,
    desc: bool,
    search: String,
    min_hands: u32,
    from: usize,
    count: usize,
) -> Result<Players> {
    let t = Instant::now();
    let db = app.read()?;
    let all = app.all_players(&db, &filter.all());
    let search = search.trim().to_lowercase();
    let mut skip = db.heroes();
    skip.sort_unstable();
    let name = |p: u32| db.players[p as usize].name.as_str();
    let mut ids: Vec<u32> = (0..all.len().min(db.players.len()) as u32)
        .filter(|&p| all[p as usize].hands >= min_hands.max(1))
        .filter(|p| skip.binary_search(p).is_err())
        .filter(|&p| name(p) != ANONYMOUS)
        .filter(|&p| search.is_empty() || name(p).to_lowercase().contains(&search))
        .collect();
    if sort == "name" {
        ids.sort_by_cached_key(|&p| name(p).to_lowercase());
        if desc {
            ids.reverse();
        }
    } else {
        let stat = sort.parse::<usize>().ok().and_then(|i| ALL.get(i)).copied();
        let value = |a: &Agg| match (stat, sort.as_str()) {
            (Some(s), _) => a.pct(s),
            (_, "net") => Some(a.net as f64),
            (_, "bb") => Some(a.milli_bb as f64),
            (_, "bb100") => Some(a.bb100()),
            (_, "af") => a.af(),
            _ => Some(a.hands as f64),
        };
        let mut keyed: Vec<_> = ids.into_iter().map(|p| (value(&all[p as usize]), p)).collect();
        keyed.sort_by(|a, b| match (a.0, b.0) {
            (Some(x), Some(y)) if desc => y.total_cmp(&x),
            (Some(x), Some(y)) => x.total_cmp(&y),
            (None, None) => Ordering::Equal,
            (None, _) => Ordering::Greater,
            (_, None) => Ordering::Less,
        });
        ids = keyed.into_iter().map(|k| k.1).collect();
    }
    let row = |&p: &u32| PlayerRow { player: player_id(&db, p), agg: (&all[p as usize]).into() };
    let rows = ids.iter().skip(from).take(count.min(1000)).map(row).collect();
    Ok(Players { count: ids.len(), rows, ms: ms(t) })
}

/// Abre el diálogo de Windows para elegir una carpeta o archivos sueltos.
#[tauri::command(async)]
pub fn pick(handle: AppHandle, window: tauri::Window, folder: bool) -> Vec<PathBuf> {
    // Con su ventana de dueña: sale encima de ella, aunque esté siempre encima.
    let dialog = handle.dialog().file().set_parent(&window);
    let chosen = if folder {
        dialog.set_title("Carpeta con historiales").blocking_pick_folder().map(|f| vec![f])
    } else {
        dialog
            .set_title("Historiales o copia de PokerTracker 4")
            .add_filter("Historiales (.txt) y copias de PokerTracker 4 (.zip)", &["txt", "zip"])
            .blocking_pick_files()
    };
    chosen.unwrap_or_default().into_iter().filter_map(|p| p.into_path().ok()).collect()
}

#[derive(Serialize)]
pub struct Imported {
    added: usize,
    duplicates: usize,
    files: usize,
    unchanged: usize,
    bytes: u64,
    /// Motivo y cuántas manos se han descartado por él.
    errors: Vec<(&'static str, usize)>,
    /// Motivo y texto de algunas, para investigarlas.
    samples: Vec<(&'static str, String)>,
    ms: f64,
}

/// Importa rutas nuevas o, sin ninguna, las recordadas. Las carpetas se recuerdan.
#[tauri::command(async)]
pub fn import(handle: AppHandle, app: Shared, paths: Vec<PathBuf>) -> Result<Imported> {
    let t = Instant::now();
    let mut config = app.config();
    let paths = if paths.is_empty() {
        config.sources.iter().cloned().chain(crate::rooms::watched(&config)).collect()
    } else {
        paths
    };
    // Que se haya borrado una carpeta recordada no impide importar las demás.
    let paths: Vec<PathBuf> = paths.into_iter().filter(|p| p.exists()).collect();
    if paths.is_empty() {
        return Err("No se encuentra ninguna de las carpetas.".into());
    }
    let r = {
        let mut imp = app.importer()?;
        let imp = imp.as_mut().ok_or("sin importador")?;
        imp.import(app.shared()?, &paths, |r| {
            let _ = handle.emit("import-progress", (r.added, r.duplicates));
        })
        .map_err(text)?
    };
    let known = config.sources.len();
    // Las de las salas ya se recuerdan como suyas.
    let rooms: Vec<PathBuf> = config.rooms.iter().filter_map(|r| r.folder.clone()).collect();
    for p in paths.into_iter().filter(|p| p.is_dir()) {
        if !config.sources.contains(&p) && !rooms.contains(&p) {
            config.sources.push(p);
        }
    }
    if config.sources.len() > known {
        app.save_config(&config)?;
    }
    let mut errors: Vec<_> = r.errors.iter().map(|(e, &n)| (e.label(), n)).collect();
    errors.sort_by_key(|e| std::cmp::Reverse(e.1));
    Ok(Imported {
        added: r.added,
        duplicates: r.duplicates,
        files: r.files,
        unchanged: r.unchanged,
        bytes: r.bytes,
        errors,
        samples: r.samples.into_iter().map(|(e, s)| (e.label(), s)).collect(),
        ms: ms(t),
    })
}

/// Deja de recordar una carpeta. Sus manos ya importadas se quedan.
#[tauri::command(async)]
pub fn forget_source(app: Shared, path: PathBuf) -> Result<()> {
    let mut config = app.config();
    config.sources.retain(|p| *p != path);
    app.save_config(&config)
}

/// Un jugador en la calculadora de equity.
#[derive(Serialize)]
pub struct EquityPlayer {
    /// De 0 a 1.
    equity: f64,
    /// Manos posibles con su peso, quitadas las que chocan con la mesa.
    combos: f64,
    /// Cada mano: `[combo, peso, equity, gana, empata, masa]` (ver
    /// `yap_core::equity::ComboEq`; gana y empata, −1 si no se sabe).
    detail: Vec<[f32; 6]>,
}

#[derive(Serialize)]
pub struct Equity {
    players: Vec<EquityPlayer>,
    exact: bool,
    samples: u64,
    margin: f64,
    ms: f64,
}

/// Calculadora de equity: un rango por jugador (vacío = cualquier mano), la mesa y las
/// cartas muertas.
#[tauri::command(async)]
pub fn equity(players: Vec<String>, board: String, dead: String) -> Result<Equity> {
    use yap_core::equity::{calculate, parse_cards, parse_range};
    let t = Instant::now();
    let ranges = players
        .iter()
        .enumerate()
        .map(|(i, p)| parse_range(p).map_err(|e| format!("Jugador {}: {e}", i + 1)))
        .collect::<Result<Vec<_>>>()?;
    let board = parse_cards(&board).map_err(|e| format!("Mesa: {e}"))?;
    let dead = parse_cards(&dead).map_err(|e| format!("Muertas: {e}"))?;
    let c = calculate(&ranges, &board, &dead, std::time::Duration::from_millis(250))?;
    Ok(Equity {
        players: c
            .equity
            .iter()
            .zip(&c.combos)
            .zip(&c.detail)
            .map(|((&equity, &combos), d)| EquityPlayer {
                equity,
                combos,
                detail: d
                    .iter()
                    .map(|x| [x.combo as f32, x.weight, x.equity, x.win, x.tie, x.mass])
                    .collect(),
            })
            .collect(),
        exact: c.exact,
        samples: c.samples,
        margin: c.margin,
        ms: ms(t),
    })
}

/// El peso (0 a 100) de cada una de las 1.326 manos de un rango escrito. Vacío: ninguna
/// (en la rejilla; para calcular, vacío es cualquier mano).
#[tauri::command]
pub fn range_weights(text: String) -> Result<Vec<u8>> {
    if text.trim().is_empty() {
        return Ok(vec![0; yap_core::equity::COMBOS]);
    }
    let r = yap_core::equity::parse_range(&text)?;
    Ok(r.weights.iter().map(|w| (w * 100.0).round() as u8).collect())
}

/// Lo que se ve en la rejilla (peso 0 a 100 de cada mano), escrito como rango.
#[tauri::command]
pub fn range_text(weights: Vec<u8>) -> String {
    let w: Vec<f32> = weights.iter().map(|&w| w.min(100) as f32 / 100.0).collect();
    yap_core::equity::range_text(&w)
}

/// Qué liga cada mano con la mesa (como Flopzilla; ver `yap_core::hits`).
#[derive(Serialize)]
pub struct BoardHits {
    /// Nombre y explicación de cada jugada hecha y de cada proyecto.
    made: Vec<(&'static str, &'static str)>,
    draws: Vec<(&'static str, &'static str)>,
    /// Por cada una de las 1.326 manos: jugada + proyectos · 16, o −1 si choca.
    hits: Vec<i16>,
}

#[tauri::command(async)]
pub fn board_hits(board: String, dead: String) -> Result<BoardHits> {
    use yap_core::equity::parse_cards;
    let (board, dead) = (parse_cards(&board)?, parse_cards(&dead)?);
    if !(3..=5).contains(&board.len()) {
        return Err("Hacen falta de 3 a 5 cartas en la mesa".into());
    }
    let hits = yap_core::hits::table(&board, &dead)
        .into_iter()
        .map(|h| h.map_or(-1, |h| h.made as i16 | (h.draws as i16) << 4))
        .collect();
    Ok(BoardHits {
        made: yap_core::hits::MADE.to_vec(),
        draws: yap_core::hits::DRAWS.to_vec(),
        hits,
    })
}

/// Una carta que puede salir en la calle siguiente: la equity de cada jugador con ella
/// (sin ella si alguno se queda sin manos o hay menos de dos) y lo que liga cada mano
/// (como en `BoardHits::hits`).
#[derive(Serialize)]
pub struct NextCardDto {
    card: u8,
    equity: Option<Vec<f64>>,
    hits: Vec<i16>,
}

/// Lo que pasa con cada carta que puede salir en la calle siguiente (turn o river).
#[tauri::command(async)]
pub fn next_cards(players: Vec<String>, board: String, dead: String) -> Result<Vec<NextCardDto>> {
    use yap_core::equity::{next_card, parse_cards, parse_range};
    let board = parse_cards(&board).map_err(|e| format!("Mesa: {e}"))?;
    let dead = parse_cards(&dead).map_err(|e| format!("Muertas: {e}"))?;
    if !matches!(board.len(), 3 | 4) {
        return Err("Hace falta el flop o el turn".into());
    }
    let ranges = players
        .iter()
        .enumerate()
        .map(|(i, p)| parse_range(p).map_err(|e| format!("Jugador {}: {e}", i + 1)))
        .collect::<Result<Vec<_>>>()?;
    let equity: Vec<_> = if ranges.len() >= 2 {
        next_card(&ranges, &board, &dead, std::time::Duration::from_millis(40))?
    } else {
        Vec::new()
    };
    let used = yap_core::eval::mask(&board) | yap_core::eval::mask(&dead);
    Ok((0..52u8)
        .filter(|&c| used & yap_core::eval::bit(c) == 0)
        .map(|card| {
            let mut next = board.clone();
            next.push(card);
            let hits = yap_core::hits::table(&next, &dead)
                .into_iter()
                .map(|h| h.map_or(-1, |h| h.made as i16 | (h.draws as i16) << 4))
                .collect();
            let equity = equity.iter().find(|n| n.card == card).and_then(|n| n.equity.clone());
            NextCardDto { card, equity, hits }
        })
        .collect())
}

/// Las clases de la rejilla de mejor a peor, para elegir «el x % mejor».
#[tauri::command(async)]
pub fn hand_ranking() -> Vec<u8> {
    yap_core::equity::ranking().to_vec()
}

/// Los rangos guardados de la calculadora.
#[tauri::command(async)]
pub fn ranges_list(state: Shared) -> Result<Vec<Saved>> {
    yap_core::ranges::load(&state.dir)
}

/// Guarda un rango con su nombre (si ya hay uno con ese nombre, lo sustituye) y avisa a
/// todas las ventanas.
#[tauri::command(async)]
pub fn ranges_save(
    app: AppHandle,
    state: Shared,
    name: String,
    text: String,
) -> Result<Vec<Saved>> {
    let new = yap_core::ranges::check(&name, &text)?;
    let mut list = yap_core::ranges::load(&state.dir)?;
    yap_core::ranges::upsert(&mut list, new);
    ranges_store(&app, &state, list)
}

#[tauri::command(async)]
pub fn ranges_delete(app: AppHandle, state: Shared, name: String) -> Result<Vec<Saved>> {
    let mut list = yap_core::ranges::load(&state.dir)?;
    list.retain(|s| s.name != name);
    ranges_store(&app, &state, list)
}

fn ranges_store(app: &AppHandle, state: &App, list: Vec<Saved>) -> Result<Vec<Saved>> {
    yap_core::ranges::save(&state.dir, &list)?;
    let _ = app.emit("ranges-changed", &list);
    Ok(list)
}

#[derive(Serialize)]
pub struct RangesImported {
    list: Vec<Saved>,
    added: usize,
    errors: Vec<String>,
}

/// Elige archivos de rangos (JSON o texto, `Nombre: rango` por línea) y los añade a los
/// guardados. Los que no se entienden se cuentan y se dice por qué.
#[tauri::command(async)]
pub fn ranges_import(
    app: AppHandle,
    window: tauri::Window,
    state: Shared,
) -> Result<Option<RangesImported>> {
    // Encima de la calculadora, que está siempre encima de todo.
    let Some(files) = app
        .dialog()
        .file()
        .set_parent(&window)
        .set_title("Importar rangos")
        .add_filter("Rangos (.txt, .json)", &["txt", "json"])
        .blocking_pick_files()
    else {
        return Ok(None);
    };
    let mut list = yap_core::ranges::load(&state.dir)?;
    let (mut added, mut errors) = (0, Vec::new());
    for f in files {
        let path = f.into_path().map_err(text)?;
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let read = yap_core::ranges::read(&bytes, &stem);
        added += read.ranges.len();
        errors.extend(read.errors.into_iter().map(|e| format!("{stem}: {e}")));
        for r in read.ranges {
            yap_core::ranges::upsert(&mut list, r);
        }
    }
    let list = ranges_store(&app, &state, list)?;
    Ok(Some(RangesImported { list, added, errors }))
}

/// Guarda en un archivo los rangos con estos nombres (todos si no se dice ninguno): en
/// JSON o, si el archivo acaba en `.txt`, una línea por rango. Devuelve dónde.
#[tauri::command(async)]
pub fn ranges_export(
    app: AppHandle,
    window: tauri::Window,
    state: Shared,
    names: Option<Vec<String>>,
) -> Result<Option<PathBuf>> {
    let mut list = yap_core::ranges::load(&state.dir)?;
    if let Some(names) = names {
        list.retain(|s| names.contains(&s.name));
    }
    if list.is_empty() {
        return Err("No hay rangos guardados que exportar".into());
    }
    let Some(file) = app
        .dialog()
        .file()
        .set_parent(&window)
        .set_title("Exportar rangos")
        .set_file_name("rangos.txt")
        .add_filter("Texto, una línea por rango (.txt)", &["txt"])
        .add_filter("JSON (.json)", &["json"])
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let path = file.into_path().map_err(text)?;
    let json = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"));
    let body = if json {
        serde_json::to_vec_pretty(&list).map_err(text)?
    } else {
        yap_core::ranges::to_text(&list).into_bytes()
    };
    std::fs::write(&path, body).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Some(path))
}

/// Abre una ventana aparte: `kind` es `replayer` (el reproductor, una ventana por mano) o
/// `equity` (la calculadora). `init` es con qué empieza. Si esa mano ya está abierta en un
/// reproductor, en vez de repetirla trae su ventana delante, por donde fuera.
/// Asíncrona: en Windows, crear una ventana desde una orden síncrona la deja en blanco
/// (wry#583).
#[tauri::command(async)]
pub fn open_window(
    app: AppHandle,
    window: tauri::Window,
    state: Shared,
    kind: String,
    init: serde_json::Value,
) -> Result<()> {
    let (page, title, size, min) = match kind.as_str() {
        "replayer" => {
            ("replayer.html", "Reproductor · YAPTracker", (1080.0, 780.0), (620.0, 460.0))
        }
        "equity" => ("equity.html", "Equity · YAPTracker", (1240.0, 900.0), (640.0, 420.0)),
        _ => return Err(format!("ventana desconocida: {kind}")),
    };
    let label = {
        // Con el mismo candado se mira y se apunta: dos clics seguidos en una mano no la
        // abren dos veces.
        let mut windows = crate::state::lock(&state.windows);
        let already = (kind == "replayer")
            .then(|| {
                windows.iter().find(|(_, i)| i["hand"] == init["hand"] && !i["hand"].is_null())
            })
            .flatten()
            .map(|(label, _)| label.clone());
        if let Some(label) = already {
            drop(windows);
            // Si aún se está creando, ya saldrá delante ella sola.
            if let Some(w) = app.get_webview_window(&label) {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
            return Ok(());
        }
        let n = state.next_window.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let label = format!("{kind}-{n}");
        windows.insert(label.clone(), init);
        label
    };
    // La calculadora va encima de la ventana que la abre (si la abre otra calculadora,
    // de la principal: al cerrarse su dueña, Windows la cerraría con ella); el
    // reproductor, suelto.
    let from = if window.label().starts_with("equity") { "main" } else { window.label() };
    let owner = (kind == "equity").then(|| app.get_webview_window(from)).flatten();
    build_window(&app, &label, page, title, size, min, owner.as_ref()).inspect_err(|_| {
        crate::state::lock(&state.windows).remove(&label);
    })
}

/// El reproductor que llama pasa a otra mano de la lista, `by` más abajo. Devuelve cuál
/// (ninguna si se acaba la lista) y avisa a la ventana principal para que la marque.
#[tauri::command(async)]
pub fn replayer_step(
    app: AppHandle,
    window: tauri::Window,
    state: Shared,
    by: i64,
) -> Result<Option<u32>> {
    let db = state.read()?;
    let list = state.selection(&db);
    let hand_at = |i: usize| list.get(i).map(|&row| db.rows.hand[row as usize]);
    let mut windows = crate::state::lock(&state.windows);
    let Some(now) = windows.get_mut(window.label()) else { return Ok(None) };
    let hand = now["hand"].as_u64().unwrap_or(u64::MAX) as u32;
    let mut at = now["index"].as_u64().unwrap_or(0) as usize;
    // La lista puede haber cambiado desde que se abrió (otro orden, otro filtro o manos
    // nuevas): se busca dónde está ahora. Si ya no está, se sigue por el mismo número.
    if hand_at(at) != Some(hand)
        && let Some(i) = list.iter().position(|&row| db.rows.hand[row as usize] == hand)
    {
        at = i;
    }
    let Some(to) = at.checked_add_signed(by as isize) else { return Ok(None) };
    let Some(next) = hand_at(to) else { return Ok(None) };
    *now = serde_json::json!({ "hand": next, "index": to });
    drop(windows);
    app.emit_to("main", "replayer-at", to).map_err(text)?;
    Ok(Some(next))
}

fn build_window(
    app: &AppHandle,
    label: &str,
    page: &str,
    title: &str,
    size: (f64, f64),
    min: (f64, f64),
    owner: Option<&tauri::WebviewWindow>,
) -> Result<()> {
    let mut b = tauri::WebviewWindowBuilder::new(app, label, tauri::WebviewUrl::App(page.into()))
        .title(title)
        .inner_size(size.0, size.1)
        .min_inner_size(min.0, min.1)
        .background_color(tauri::window::Color(0x15, 0x17, 0x16, 0xff));
    // Con dueña, la ventana queda siempre por encima de ella (y se esconde si se
    // minimiza), pero cualquier otro programa la tapa. Nunca «siempre encima» de todo al
    // abrirse: solo si se pide con la chincheta.
    if let Some(o) = owner {
        b = b.parent(o).map_err(text)?;
    }
    let state = app.state::<Arc<App>>();
    // De una en una, para que dos abiertas a la vez no elijan el mismo sitio.
    let _one = crate::state::lock(&state.opening);
    if let Some(g) = crate::places::choose(&state, app, label, size, min) {
        b = b.inner_size(g.w, g.h).position(g.x, g.y).maximized(g.max);
    }
    b.build().map(|_| ()).map_err(text)
}

/// Para una ventana aparte al abrirse: con qué empieza.
#[tauri::command]
pub fn window_init(window: tauri::Window, state: Shared) -> Option<serde_json::Value> {
    crate::state::lock(&state.windows).get(window.label()).cloned()
}

/// La calculadora de quien llama (un reproductor): `equity-<su etiqueta>`.
fn companion(source: &str) -> String {
    format!("equity-{source}")
}

/// Abre (o trae delante) la calculadora que sigue al reproductor que llama, con este
/// momento de la mano. Cada reproductor tiene la suya.
#[tauri::command(async)]
pub fn open_equity(
    app: AppHandle,
    window: tauri::Window,
    state: Shared,
    now: serde_json::Value,
) -> Result<()> {
    let label = companion(window.label());
    crate::state::lock(&state.follow).insert(window.label().to_string(), now.clone());
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.unminimize();
        let _ = w.set_focus();
        return app.emit_to(&label, "equity-follow", now).map_err(text);
    }
    let (title, size, min) = ("Equity · YAPTracker", (1240.0, 900.0), (640.0, 420.0));
    // Encima de su reproductor, al que sigue, pero no de los demás programas.
    let owner = app.get_webview_window(window.label());
    build_window(&app, &label, "equity.html", title, size, min, owner.as_ref())
}

/// El reproductor que llama ha cambiado de momento: si su calculadora está abierta, la
/// pone al día. Si no, solo lo recuerda.
#[tauri::command]
pub fn follow_equity(app: AppHandle, window: tauri::Window, state: Shared, now: serde_json::Value) {
    let label = companion(window.label());
    crate::state::lock(&state.follow).insert(window.label().to_string(), now.clone());
    if app.get_webview_window(&label).is_some() {
        let _ = app.emit_to(&label, "equity-follow", now);
    }
}

/// Para una calculadora al abrirse: cómo está la mano del reproductor al que sigue
/// (ninguna si es una calculadora suelta).
#[tauri::command]
pub fn equity_now(window: tauri::Window, state: Shared) -> Option<serde_json::Value> {
    let source = window.label().strip_prefix("equity-")?;
    crate::state::lock(&state.follow).get(source).cloned()
}

/// Enciende o apaga la importación en directo (y con ella el HUD de mesa).
#[tauri::command]
pub fn set_live(state: Shared, on: bool) -> bool {
    use std::sync::atomic::Ordering;
    state.live.store(on, Ordering::Relaxed);
    state.sources_changed.fetch_add(1, Ordering::Relaxed);
    on
}

/// Todas las notas de los jugadores.
#[tauri::command(async)]
pub fn notes(app: Shared) -> Result<Vec<crate::state::Note>> {
    app.opened()?;
    Ok(app.notes().list())
}

/// Cambia la nota de un jugador (vacía: la quita). El HUD de las mesas la enseña ya, y se
/// avisa a todas las ventanas (`note`).
#[tauri::command(async)]
pub fn note_set(
    app: Shared,
    handle: AppHandle,
    site: u8,
    name: String,
    text: String,
) -> Result<()> {
    app.opened()?;
    app.set_note(site, &name, &text)?;
    yap_hud::refresh();
    let now = crate::state::Note { site, text: app.notes().get(site, &name).into(), name };
    handle.emit("note", now).map_err(|e| e.to_string())
}

/// Abre la ventana de la nota de un jugador desde la página; `x` e `y`, dónde se ha
/// pulsado, en píxeles de la ventana.
#[tauri::command(async)]
pub fn note_open(window: tauri::Window, site: u8, name: String, x: f64, y: f64) -> Result<()> {
    let p = window.inner_position().map_err(text)?;
    show_note(window.app_handle(), site, &name, (p.x + x as i32, p.y + y as i32))
}

/// Abre una ventana pequeña para escribir la nota de un jugador, junto a `at` (en píxeles
/// de la pantalla). Si la suya ya está abierta, la trae delante.
pub fn show_note(app: &AppHandle, site: u8, name: &str, at: (i32, i32)) -> Result<()> {
    let state = app.state::<Arc<App>>();
    state.opened()?;
    let label = {
        let mut windows = lock(&state.windows);
        let same = |l: &str, i: &serde_json::Value| {
            l.starts_with("note-") && i["site"] == site && i["name"] == name
        };
        let already = windows.iter().find(|(l, i)| same(l, i)).map(|(l, _)| l.clone());
        if let Some(label) = already {
            drop(windows);
            if let Some(w) = app.get_webview_window(&label) {
                let _ = w.set_focus();
            }
            return Ok(());
        }
        let n = state.next_window.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let label = format!("note-{n}");
        let text = state.notes().get(site, name).to_string();
        windows
            .insert(label.clone(), serde_json::json!({ "site": site, "name": name, "text": text }));
        label
    };
    build_note(app, &label, name, at).inspect_err(|_| {
        lock(&state.windows).remove(&label);
    })
}

fn build_note(app: &AppHandle, label: &str, name: &str, at: (i32, i32)) -> Result<()> {
    let (w, h) = (340.0, 170.0);
    // Escondida hasta que esté en su sitio y con la escala de su pantalla.
    let page = tauri::WebviewUrl::App("note.html".into());
    let window = tauri::WebviewWindowBuilder::new(app, label, page)
        .title(format!("Nota · {name}"))
        .inner_size(w, h)
        .min_inner_size(240.0, 120.0)
        .maximizable(false)
        .minimizable(false)
        .skip_taskbar(true)
        .background_color(tauri::window::Color(0x15, 0x17, 0x16, 0xff))
        .visible(false)
        .build()
        .map_err(text)?;
    let monitors = app.available_monitors().map_err(text)?;
    let on = |m: &&tauri::Monitor| {
        let (p, s) = (m.position(), m.size());
        (p.x..p.x + s.width as i32).contains(&at.0) && (p.y..p.y + s.height as i32).contains(&at.1)
    };
    if let Some(m) = monitors.iter().find(on) {
        let (s, a) = (m.scale_factor(), m.work_area());
        // Con los bordes y la barra de título que pone Windows.
        let (w, h) = (((w + 16.0) * s) as i32, ((h + 40.0) * s) as i32);
        let gap = (12.0 * s) as i32;
        let (right, bottom) =
            (a.position.x + a.size.width as i32, a.position.y + a.size.height as i32);
        // A la derecha de donde se ha pulsado; si no cabe, a la izquierda.
        let x = if at.0 + gap + w <= right { at.0 + gap } else { at.0 - gap - w };
        let x = x.min(right - w).max(a.position.x);
        let y = (at.1 - gap).min(bottom - h).max(a.position.y);
        let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
    }
    window.show().map_err(text)?;
    window.set_focus().map_err(text)
}

/// Las salas con su carpeta y cómo van (ver `rooms`).
#[tauri::command(async)]
pub fn rooms(app: Shared) -> Vec<crate::rooms::RoomDto> {
    crate::rooms::status(&app)
}

/// Marca o desmarca una sala, o le cambia la carpeta. Vigilar una sala que no estaba
/// importa lo que tenga (lo hace la vigilancia al ver la carpeta nueva).
#[tauri::command(async)]
pub fn room_set(
    app: Shared,
    site: u8,
    on: Option<bool>,
    folder: Option<PathBuf>,
) -> Result<Vec<crate::rooms::RoomDto>> {
    let mut c = app.config();
    let room = c.rooms.iter_mut().find(|r| r.site == site).ok_or("sala desconocida")?;
    if let Some(on) = on {
        room.on = on;
    }
    if let Some(f) = folder {
        // Si estaba entre las de importar, ahora es de la sala.
        c.sources.retain(|s| *s != f);
        room.folder = Some(f);
    }
    app.save_config(&c)?;
    Ok(crate::rooms::status(&app))
}

/// Encender «Mientras juegas» al abrir el programa, o no.
#[tauri::command(async)]
pub fn live_at_start(app: Shared, on: bool) -> Result<()> {
    let mut c = app.config();
    c.live_at_start = on;
    app.save_config(&c)?;
    Ok(())
}

#[derive(Serialize)]
pub struct HudSetup {
    config: Arc<yap_core::hud::Config>,
    /// Las de serie, para poder recuperarlas.
    defaults: yap_core::hud::Config,
    /// Estadísticas de base: clave, nombre y nombre corto.
    base: Vec<(&'static str, &'static str, &'static str)>,
}

/// Los HUD, las estadísticas derivadas y lo necesario para editarlos.
#[tauri::command(async)]
pub fn hud_config(app: Shared) -> Result<HudSetup> {
    app.opened()?;
    Ok(HudSetup {
        config: app.huds(),
        defaults: yap_core::hud::Config::default(),
        base: yap_core::hud::catalog(),
    })
}

/// Guarda los HUD. Las mesas y el reproductor los usan en cuanto se guardan.
#[tauri::command(async)]
pub fn hud_save(app: Shared, config: yap_core::hud::Config) -> Result<()> {
    if config.layouts.is_empty() {
        return Err("Tiene que quedar algún HUD".into());
    }
    app.save_huds(config)
}

/// Cómo se ve un HUD con las manos de un jugador (sin él, las del usuario) entre dos
/// fechas.
#[tauri::command(async)]
pub fn hud_preview(
    app: Shared,
    layout: yap_core::hud::Layout,
    stats: Vec<yap_core::hud::StatDef>,
    player: Option<u32>,
    from: Option<u32>,
    to: Option<u32>,
) -> Result<HudDto> {
    let db = app.read()?;
    let (players, name) = match player.filter(|&p| (p as usize) < db.players.len()) {
        Some(p) => (vec![p], db.players[p as usize].name.clone()),
        None => (db.heroes(), "Tú".to_string()),
    };
    let (from, to) = (from.unwrap_or(0), to.unwrap_or(u32::MAX));
    let f = Filter { players: Some(players), from, to, ..Filter::default() };
    let cfg = yap_core::hud::Config { active: layout.id.clone(), layouts: vec![], stats };
    Ok((&cfg.panel_of(&layout, &query::by_spot(&db, &f), &name)).into())
}
