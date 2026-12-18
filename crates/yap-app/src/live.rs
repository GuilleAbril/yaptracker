//! Importación en directo («Mientras juegas»): mientras está encendida (`App::live`;
//! al arrancar, según `Config::live_at_start`), vigila las carpetas de las salas
//! marcadas (`rooms`) e importa cada mano en cuanto la sala la escribe. Avisa a la página
//! con `hands-added`. Apagada no vigila nada ni hay HUD de mesa.

use crate::state::App;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime};
use tauri::{AppHandle, Emitter};
use yap_core::watch::Watch;

/// Cada cuánto se repasan las carpetas enteras, por si se escapó algún aviso.
const FULL_SCAN: Duration = Duration::from_secs(5 * 60);

#[derive(Serialize, Clone)]
pub struct Added {
    added: usize,
    hands: usize,
    /// Desde que la sala escribió el archivo hasta que las manos están en la base.
    lag_ms: f64,
    /// Lo que ha tardado la importación.
    ms: f64,
    /// Fecha de la mano más reciente que ha entrado.
    last: u32,
    /// Manos descartadas por no poderse leer, con el motivo.
    errors: Vec<(&'static str, usize)>,
}

pub fn start(handle: AppHandle, app: Arc<App>) {
    std::thread::Builder::new()
        .name("vigilancia".into())
        .spawn(move || run(&handle, &app))
        .expect("no se ha podido crear el hilo de vigilancia");
}

fn run(handle: &AppHandle, app: &App) {
    if app.opened().is_err() {
        return;
    }
    let mut seen = u64::MAX;
    let mut watch = Watch::new(&[]);
    let mut scanned = Instant::now();
    loop {
        let now = app.sources_changed.load(Ordering::Relaxed);
        let on = app.live.load(Ordering::Relaxed);
        if now != seen {
            seen = now;
            let roots: Vec<PathBuf> =
                if on { crate::rooms::watched(&app.config()) } else { Vec::new() };
            if roots != watch.roots() {
                watch = Watch::new(&roots);
                // Lo que se jugó con la importación apagada, y las mesas que ya estaban
                // abiertas. Apagada, el HUD de mesa se quita.
                import(handle, app, roots);
                crate::state::lock(&app.tables).clear();
                crate::state::lock(&app.on_screen).clear();
                for p in watch.hot() {
                    crate::tables::update(app, &p);
                }
                scanned = Instant::now();
            }
        }
        if !on {
            std::thread::sleep(Duration::from_millis(200));
            continue;
        }
        if scanned.elapsed() >= FULL_SCAN {
            import(handle, app, watch.roots().to_vec());
            scanned = Instant::now();
        }
        let changed = watch.next(Duration::from_millis(500));
        if !changed.is_empty() {
            import(handle, app, changed.clone());
            for p in &changed {
                crate::tables::update(app, p);
            }
        }
    }
}

fn import(handle: &AppHandle, app: &App, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    let t = Instant::now();
    let written = paths
        .iter()
        .filter_map(|p| std::fs::metadata(p).ok()?.modified().ok())
        .max()
        .unwrap_or_else(SystemTime::now);
    let report = {
        let (Ok(mut imp), Ok(db)) = (app.importer(), app.shared()) else { return };
        let Some(imp) = imp.as_mut() else { return };
        imp.import(db, &paths, |_| ())
    };
    let r = match report {
        Ok(r) => r,
        Err(e) => {
            let _ = handle.emit("live-error", e.to_string());
            return;
        }
    };
    if r.added == 0 && r.errors.is_empty() {
        return;
    }
    let lag = SystemTime::now().duration_since(written).unwrap_or_default();
    let Ok(db) = app.read() else { return };
    let added = Added {
        added: r.added,
        hands: db.hands.len(),
        lag_ms: lag.as_secs_f64() * 1000.0,
        ms: t.elapsed().as_secs_f64() * 1000.0,
        last: db.hands.iter().rev().take(r.added).map(|h| h.time).max().unwrap_or(0),
        errors: r.errors.iter().map(|(e, &n)| (e.label(), n)).collect(),
    };
    let _ = handle.emit("hands-added", added);
}
