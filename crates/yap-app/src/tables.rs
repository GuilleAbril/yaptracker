//! Mesas abiertas: quién está sentado en cada una según la última mano de su archivo, y
//! lo que el HUD de mesa enseña de cada jugador.
//!
//! Cada mesa va por su archivo, no por su nombre: dos mesas pueden llamarse igual (888
//! repite nombres en el mismo día). Para saber qué ventana es cada una: el nombre en el
//! título como palabras enteras y, si hay varias con ese nombre, las ciegas que aparezcan
//! en el título; si aún empatan, la que tuvo la última mano más tarde.

use crate::dto::Game;
use crate::state::{App, lock};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use yap_core::hand::Site;
use yap_core::hud;
use yap_core::query::{self, Filter};
use yap_core::store::PlayerKey;
use yap_hud::{SeatView, Source, TableView};

/// Una mesa sin manos nuevas desde hace tanto ya no se considera abierta.
const OPEN_FOR: Duration = Duration::from_secs(2 * 60 * 60);
/// Lo que se lee del final de un archivo para encontrar su última mano.
const TAIL: u64 = 32 * 1024;

/// Una mesa según su última mano.
#[derive(Clone, Debug)]
pub struct TableNow {
    name: String,
    site: u8,
    /// Ciegas en céntimos (o fichas).
    blinds: (i64, i64),
    max_seats: u8,
    game: Game,
    /// (sitio contado desde el usuario, nick); sin los de nombre oculto.
    seats: Vec<(u8, String)>,
    /// El usuario está jugando en ella (en el sitio 0); si no, solo la mira.
    playing: bool,
    seen: Instant,
}

/// Lee la última mano de un historial y apunta quién hay en su mesa.
pub fn update(app: &App, path: &Path) {
    let Some(t) = last_hand(path) else { return };
    lock(&app.tables).insert(path.to_path_buf(), t);
}

fn last_hand(path: &Path) -> Option<TableNow> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(TAIL))).ok()?;
    let mut text = Vec::new();
    f.read_to_end(&mut text).ok()?;
    let chunks: Vec<&[u8]> = yap_core::parse::split(&text).collect();
    let h = chunks.iter().rev().find_map(|c| yap_core::parse::parse(c).ok())?;
    // En las mesas rápidas (Snap, Zoom, Go Fast) los rivales cambian en cada mano: los de
    // la última ya no están, y no hay HUD.
    if h.snap {
        return None;
    }
    let used: Vec<u8> = h.seats.iter().map(|s| s.no).collect();
    let ring = hud::ring(h.site, h.max_seats, &used);
    let n = ring.len().max(2) as u8;
    // Sin usuario (una mesa que solo se mira), el primer asiento abajo.
    let hero = h.hero.map_or(ring.first().copied().unwrap_or(1), |i| h.seats[i as usize].no);
    let seats = h
        .seats
        .iter()
        .filter(|s| !s.anon)
        .filter_map(|s| {
            Some((hud::slot(&ring, s.no, hero)?, String::from_utf8_lossy(s.name).into_owned()))
        })
        .collect();
    let game = if h.tourney { Game::Tourney } else { Game::Regular };
    let table = title_name(h.site, h.tourney, String::from_utf8_lossy(h.table).trim());
    (!table.is_empty()).then(|| TableNow {
        name: table,
        site: h.site as u8,
        blinds: (h.sb, h.bb),
        max_seats: n,
        game,
        seats,
        playing: h.hero.is_some(),
        seen: Instant::now(),
    })
}

/// Cómo sale en el título de su ventana una mesa que el historial llama `table`. En los
/// torneos no es igual: PokerStars escribe `999000301 7` y titula `… 999000301 Table 7`;
/// Winamax, `Expresso(999000401)#0`, y en el título no siempre está el número de mesa.
/// Sin probar con las salas.
fn title_name(site: Site, tourney: bool, table: &str) -> String {
    match (site, tourney) {
        (Site::PokerStars, true) => table.replacen(' ', " Table ", 1),
        (Site::Winamax, true) => table.rsplit_once('#').map_or(table, |t| t.0).to_string(),
        _ => table.to_string(),
    }
}

/// Lo que pide el HUD de mesa: se busca la mesa por su nombre en el título de la ventana.
pub struct AppSource {
    app: Arc<App>,
    /// Para abrir la ventana de una nota.
    handle: tauri::AppHandle,
    /// Lo último calculado para cada mesa (por su archivo), con la versión de la base (y
    /// de los HUD) y cuándo se leyó.
    cache: HashMap<PathBuf, ((u64, u64), Instant, TableView)>,
}

impl AppSource {
    pub fn new(app: Arc<App>, handle: tauri::AppHandle) -> AppSource {
        AppSource { app, handle, cache: HashMap::new() }
    }

    /// La vista con los paneles donde dice el HUD en uso (lo que se arrastra en la mesa
    /// lo lleva la capa).
    fn placed(&self, mut view: TableView) -> TableView {
        let huds = self.app.huds();
        let layout = huds.active();
        for s in &mut view.seats {
            s.at = layout.place(view.max_seats, s.slot);
        }
        view
    }
}

impl Source for AppSource {
    fn table(&mut self, title: &str) -> Option<TableView> {
        let (file, now) = {
            let tables = lock(&self.app.tables);
            let (file, t) =
                pick(title, tables.iter().filter(|(_, t)| t.seen.elapsed() < OPEN_FOR))?;
            (file.clone(), t.clone())
        };
        crate::rooms::seen(&self.app, &file, now.site);
        let db = self.app.read().ok()?;
        let version =
            (db.version, self.app.huds_version.load(std::sync::atomic::Ordering::Relaxed));
        if let Some((v, seen, view)) = self.cache.get(&file)
            && *v == version
            && *seen == now.seen
        {
            return Some(self.placed(view.clone()));
        }
        let (kind_on, kind_off) = now.game.kinds();
        let huds = self.app.huds();
        let notes = self.app.notes();
        let seats = now
            .seats
            .iter()
            .filter_map(|(slot, nick)| {
                let key = PlayerKey { site: now.site, name: nick.clone() };
                let p = *db.player_ids.get(&key)?;
                let f = Filter { kind_on, kind_off, ..Filter::player(p) };
                let mut panel = huds.panel(&query::by_spot(&db, &f), nick);
                panel.note = notes.get(now.site, nick).to_string();
                Some(SeatView {
                    slot: *slot,
                    name: nick.clone(),
                    panel,
                    at: (0.0, 0.0),
                    anchor: None,
                    note_to: (!now.playing || *slot != 0).then(|| (now.site, nick.clone())),
                })
            })
            .collect();
        let view = TableView { max_seats: now.max_seats, seats, ..Default::default() };
        self.cache.insert(file, (version, now.seen, view.clone()));
        Some(self.placed(view))
    }

    fn window(&mut self, hwnd: isize) -> Option<TableView> {
        let layers = lock(&self.app.layers);
        layers.values().find(|(h, _)| *h == hwnd).map(|(_, v)| v.clone())
    }

    fn note(&mut self, site: u8, name: &str, at: (i32, i32)) {
        // En otro hilo: crear una ventana espera al principal, y el HUD no puede pararse.
        let (handle, name) = (self.handle.clone(), name.to_string());
        std::thread::spawn(move || {
            if let Err(e) = crate::commands::show_note(&handle, site, &name, at) {
                eprintln!("nota: {e}");
            }
        });
    }
}

/// La mesa de una ventana por su título (ver arriba).
fn pick<'a>(
    title: &str,
    tables: impl Iterator<Item = (&'a PathBuf, &'a TableNow)>,
) -> Option<(&'a PathBuf, &'a TableNow)> {
    let amounts = amounts(title);
    tables.filter(|(_, t)| contains_word(title, &t.name)).max_by_key(|(_, t)| {
        let (sb, bb) = t.blinds;
        let stakes = amounts.contains(&bb) as u8 + amounts.contains(&sb) as u8;
        // El nombre más largo («Loriga 6 Max» antes que «Loriga»), luego las ciegas.
        (t.name.len(), stakes, t.seen)
    })
}

/// Las cantidades con decimales de un título, en céntimos: «0,12 € / 0,25 €» o «$0.12»
/// dan 12 y 25. Las de fichas, sin decimales, tal cual.
fn amounts(title: &str) -> Vec<i64> {
    let mut found = Vec::new();
    let b = title.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.' || b[i] == b',') {
            i += 1;
        }
        let num = title[start..i].trim_end_matches(['.', ',']);
        // El separador de decimales es el último, si lleva uno o dos dígitos detrás; los
        // demás, de miles.
        let (whole, cents) = match num.rfind(['.', ',']) {
            Some(k) if num.len() - k - 1 <= 2 => {
                let c = &num[k + 1..];
                (&num[..k], if c.len() == 1 { format!("{c}0") } else { c.to_string() })
            }
            _ => (num, String::new()),
        };
        let whole: String = whole.chars().filter(char::is_ascii_digit).collect();
        if let Ok(w) = whole.parse::<i64>() {
            match cents.parse::<i64>() {
                Ok(c) => found.push(w * 100 + c),
                Err(_) => found.push(w),
            }
        }
    }
    found
}

/// Si `name` está en `title` como palabras enteras («Loriga» no vale para «Lorigas»).
fn contains_word(title: &str, name: &str) -> bool {
    title.match_indices(name).any(|(i, _)| {
        let before = title[..i].chars().next_back();
        let after = title[i + name.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_names_match_whole_words() {
        assert!(contains_word("Loriga - 0,10 € / 0,20 € - No Limit Hold'em", "Loriga"));
        assert!(contains_word("Mesa: Loriga 6 Max", "Loriga 6 Max"));
        assert!(!contains_word("Lorigas - 0,10 €", "Loriga"));
        assert!(!contains_word("SLoriga", "Loriga"));
    }

    #[test]
    fn tournament_tables_in_titles() {
        let stars = title_name(Site::PokerStars, true, "999000301 7");
        assert!(contains_word("€4.50+€0.50 NLHE - Tournament 999000301 Table 7 - Yo", &stars));
        assert!(!contains_word("€4.50+€0.50 NLHE - Tournament 999000301 Table 71", &stars));
        let expresso = title_name(Site::Winamax, true, "Expresso Nitro(999000401)#0");
        assert!(contains_word("Winamax Expresso Nitro(999000401)", &expresso));
        assert_eq!(title_name(Site::Winamax, false, "Ejemplo 14"), "Ejemplo 14");
    }

    #[test]
    fn amounts_in_titles() {
        assert_eq!(amounts("Loriga - 0,12 € / 0,25 € - No Limit Hold'em"), [12, 25]);
        assert_eq!(amounts("Table $0.5/$1 NL"), [50, 1]);
        assert_eq!(amounts("Torneo 1.500 / 3.000"), [1500, 3000]);
        assert_eq!(amounts("Mesa 7"), [7]);
    }

    /// La misma mano, en una mesa normal y en una rápida.
    #[test]
    fn no_hud_on_fast_tables() {
        let hand = |title: &str| {
            format!(
                "***** {title} Hand History for Game 1 *****
0,50 €/1 € Blinds No Limit Holdem - *** 01 02 2026 10:00:00
Table Uno 6 Max (Real Money)
Seat 1 is the button
Total number of players : 2
Seat 1: Yo ( 100 € )
Seat 2: Ana ( 100 € )
Yo posts small blind [0,50 €]
Ana posts big blind [1 €]
** Dealing down cards **
Dealt to Yo [ Ah, Kh ]
Yo folds
** Summary **
Ana collected [ 1 € ]


"
            )
        };
        let file = std::env::temp_dir().join(format!("yap-mesa-{}.txt", std::process::id()));
        std::fs::write(&file, hand("888.es")).unwrap();
        assert!(last_hand(&file).is_some());
        std::fs::write(&file, hand("888.es Snap Poker")).unwrap();
        assert!(last_hand(&file).is_none());
        std::fs::remove_file(&file).unwrap();
    }

    fn table(name: &str, blinds: (i64, i64), age: u64) -> TableNow {
        TableNow {
            name: name.into(),
            site: 1,
            blinds,
            max_seats: 6,
            game: Game::Regular,
            seats: Vec::new(),
            playing: true,
            seen: Instant::now() - Duration::from_secs(age),
        }
    }

    /// Dos mesas que se llaman igual: cada ventana la suya por las ciegas.
    #[test]
    fn same_name_tables_by_blinds() {
        let tables = [
            ("a.txt".into(), table("Moscavide", (5, 10), 1)),
            ("b.txt".into(), table("Moscavide", (12, 25), 30)),
            ("c.txt".into(), table("Loriga", (12, 25), 0)),
        ];
        let tables: Vec<(PathBuf, TableNow)> = tables.into_iter().collect();
        let of = |title| pick(title, tables.iter().map(|(p, t)| (p, t))).map(|(p, _)| p.clone());
        assert_eq!(of("Moscavide - 0,12 € / 0,25 €"), Some("b.txt".into()));
        assert_eq!(of("Moscavide - 0,05 € / 0,10 €"), Some("a.txt".into()));
        // Sin ciegas en el título: la de la mano más reciente.
        assert_eq!(of("Moscavide"), Some("a.txt".into()));
        assert_eq!(of("Ourense"), None);
    }
}
