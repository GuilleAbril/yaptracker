//! Salas con las que se juega: dónde escribe cada una sus historiales y si se vigila
//! mientras se juega («Mientras juegas» en «Importar»: importación en directo y HUD en
//! sus mesas). Las demás carpetas (copias, PokerTracker, descargas) solo se importan.

use crate::state::{App, Config, Room};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use yap_core::hand::Site;

/// Las salas que se leen, por su número (`Site`).
pub const SITES: [u8; 4] =
    [Site::Pacific as u8, Site::Party as u8, Site::PokerStars as u8, Site::Winamax as u8];

/// Una mesa cuenta como «con HUD» si su ventana se ha visto hace menos de esto.
const ON_SCREEN: Duration = Duration::from_secs(3);

/// Dónde escribe una sala los historiales de esta cuenta: la carpeta de la cuenta (la
/// del nick) dentro de su `HandHistory` (en Winamax, `history` dentro de la del nick), o
/// `None` si no está instalada.
pub fn detect(site: u8) -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let mut bases: Vec<PathBuf> = Vec::new();
    // Dentro de cada carpeta de estas, las que empiezan así.
    let (dirs, prefix): (Vec<PathBuf>, &str) = match site {
        // 888: Documentos\888poker.es\HandHistory\<nick> (888poker, 888poker.it…).
        1 => (home.iter().map(|h| h.join("Documents")).collect(), "888"),
        // partypoker: C:\Programs\PartyEspana\PartyPokerES\HandHistory\<nick> (o en
        // Archivos de programa, o partypoker\PartyGaming\PartyPoker…).
        2 => (
            [
                Some("C:\\Programs".into()),
                env("ProgramFiles(x86)"),
                env("ProgramFiles"),
                env("LOCALAPPDATA"),
            ]
            .into_iter()
            .flatten()
            .collect(),
            "party",
        ),
        // PokerStars: AppData\Local\PokerStars.ES\HandHistory\<nick> (PokerStars,
        // PokerStars.EU…).
        3 => (env("LOCALAPPDATA").into_iter().collect(), "pokerstars"),
        // Winamax: AppData\Roaming\winamax\documents\accounts\<nick>\history; los
        // programas antiguos, en Documentos\Winamax Poker\accounts\<nick>\history.
        4 => (
            env("APPDATA").into_iter().chain(home.map(|h| h.join("Documents"))).collect(),
            "winamax",
        ),
        _ => return None,
    };
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if name.starts_with(prefix) && e.path().is_dir() {
                bases.push(e.path());
            }
        }
    }
    if site == Site::Winamax as u8 {
        return bases
            .iter()
            .flat_map(|b| named(b, "history", 4))
            .filter_map(|p| Some((newest(&p, 2)?.0, p)))
            .max()
            .map(|(_, p)| p);
    }
    bases
        .iter()
        .flat_map(|b| named(b, "HandHistory", 3))
        .flat_map(|hh| accounts(&hh))
        .max_by_key(|(_, t)| *t)
        .map(|(p, _)| p)
}

fn env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

/// Las carpetas que se llaman `name` hasta `depth` niveles por debajo de `dir`.
fn named(dir: &Path, name: &str, depth: u32) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return found };
    for e in entries.flatten() {
        if !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        if e.file_name().eq_ignore_ascii_case(name) {
            found.push(e.path());
        } else if depth > 1 {
            found.extend(named(&e.path(), name, depth - 1));
        }
    }
    found
}

/// Las carpetas de cada cuenta en un `HandHistory`, con su historial más reciente.
/// Las que no tienen ninguno (o son de otro formato, como `XMLHandHistory` de party) no
/// valen.
fn accounts(hh: &Path) -> Vec<(PathBuf, SystemTime)> {
    let Ok(entries) = std::fs::read_dir(hh) else { return Vec::new() };
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| !e.file_name().to_string_lossy().to_lowercase().starts_with("xml"))
        .filter_map(|e| Some((e.path(), newest(&e.path(), 2)?.0)))
        .collect()
}

/// El historial escrito más tarde dentro de `dir` (y sus subcarpetas, hasta `depth`), y
/// cuántos hay.
fn newest(dir: &Path, depth: u32) -> Option<(SystemTime, usize)> {
    let mut best: Option<SystemTime> = None;
    let mut count = 0;
    let Ok(entries) = std::fs::read_dir(dir) else { return None };
    for e in entries.flatten() {
        let Ok(m) = e.metadata() else { continue };
        if m.is_dir() {
            if depth > 1
                && let Some((t, n)) = newest(&e.path(), depth - 1)
            {
                best = best.max(Some(t));
                count += n;
            }
        } else if e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("txt"))
            // Winamax deja ahí también el resumen de cada torneo.
            && !e.file_name().to_string_lossy().ends_with("_summary.txt")
        {
            count += 1;
            best = best.max(m.modified().ok());
        }
    }
    best.map(|t| (t, count))
}

/// Pone las salas en la configuración la primera vez (y las que falten): cada una con
/// la carpeta que tenga. Si esa carpeta ya estaba entre las de importar, pasa a ser de
/// la sala, vigilada. Devuelve si ha cambiado algo.
pub fn settle(c: &mut Config) -> bool {
    let mut changed = false;
    for site in SITES {
        if c.rooms.iter().any(|r| r.site == site) {
            continue;
        }
        let folder = detect(site);
        let on = folder.as_ref().is_some_and(|f| c.sources.contains(f));
        if on {
            c.sources.retain(|s| Some(s) != folder.as_ref());
        }
        c.rooms.push(Room { site, folder, on });
        changed = true;
    }
    changed
}

/// Las carpetas que se vigilan mientras se juega: las de las salas marcadas.
pub fn watched(c: &Config) -> Vec<PathBuf> {
    c.rooms
        .iter()
        .filter(|r| r.on)
        .filter_map(|r| r.folder.clone())
        .filter(|f| f.is_dir())
        .collect()
}

/// Una sala tal como la enseña «Importar».
#[derive(Serialize)]
pub struct RoomDto {
    site: u8,
    name: &'static str,
    folder: Option<PathBuf>,
    /// La que se encuentra sola, si es otra.
    detected: Option<PathBuf>,
    on: bool,
    /// La carpeta está.
    exists: bool,
    /// Se está vigilando ahora (marcada, con carpeta y «Mientras juegas» encendido).
    watching: bool,
    /// Historiales en la carpeta y cuándo se escribió el último (segundos desde 1970).
    files: usize,
    last: Option<u64>,
    /// Mesas abiertas de esta sala con el HUD encima ahora.
    tables: usize,
}

/// Cómo está cada sala.
pub fn status(app: &App) -> Vec<RoomDto> {
    let c = app.config();
    let live = app.live.load(std::sync::atomic::Ordering::Relaxed);
    let on_screen = crate::state::lock(&app.on_screen);
    c.rooms
        .iter()
        .map(|r| {
            let exists = r.folder.as_ref().is_some_and(|f| f.is_dir());
            let (last, files) = r
                .folder
                .as_deref()
                .filter(|_| exists)
                .and_then(|f| newest(f, 3))
                .map_or((None, 0), |(t, n)| (Some(t), n));
            let detected = detect(r.site).filter(|d| Some(d) != r.folder.as_ref());
            RoomDto {
                site: r.site,
                name: Site::name(r.site),
                folder: r.folder.clone(),
                detected,
                on: r.on,
                exists,
                watching: live && r.on && exists,
                files,
                last: last.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()),
                tables: on_screen
                    .values()
                    .filter(|(site, seen)| *site == r.site && seen.elapsed() < ON_SCREEN)
                    .count(),
            }
        })
        .collect()
}

/// Apunta que el HUD está encima de una mesa (por su archivo) de esta sala.
pub fn seen(app: &App, table: &Path, site: u8) {
    crate::state::lock(&app.on_screen).insert(table.to_path_buf(), (site, Instant::now()));
}
