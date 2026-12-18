//! Dónde estaba cada tipo de ventana (la principal, los reproductores y las calculadoras)
//! la última vez que se movió, para abrirla igual (`windows.json`, junto a la base).
//!
//! En píxeles lógicos (sin la escala de la pantalla): la esquina de fuera y el tamaño
//! del contenido, que es lo que piden los constructores de ventanas de Tauri.

use crate::state::{App, lock};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tauri::{Manager, Runtime};

const FILE: &str = "windows.json";

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Geometry {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Estaba maximizada (y el resto es dónde estaba antes).
    #[serde(default)]
    pub max: bool,
}

/// Lo que se sabe de cada tipo de ventana y si hay algo sin guardar.
#[derive(Default)]
pub struct Places {
    loaded: bool,
    dirty: bool,
    by_kind: HashMap<String, Geometry>,
    /// Ventanas desplazadas para no tapar a otra de su tipo, donde se han puesto.
    /// Mientras nadie las mueva no cuentan como sitio del usuario: si no, cada tanda de
    /// manos abiertas se iría corriendo hacia una esquina.
    shifted: HashMap<String, Geometry>,
}

/// El tipo de una ventana por su etiqueta: `main`, `replayer` o `equity`.
pub fn kind(label: &str) -> &str {
    label.split('-').next().unwrap_or(label)
}

fn with<T>(app: &App, f: impl FnOnce(&mut Places) -> T) -> T {
    let mut p = lock(&app.places);
    if !p.loaded {
        p.loaded = true;
        p.by_kind = std::fs::read(app.dir.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
    }
    f(&mut p)
}

/// Una ventana se ha movido o ha cambiado de tamaño: se apunta (se guarda al cerrarse).
pub fn note<R: Runtime>(app: &App, w: &tauri::Window<R>) {
    // Las de notas salen siempre junto al panel del jugador.
    if kind(w.label()) == "note" || w.is_minimized().unwrap_or(true) {
        return;
    }
    let max = w.is_maximized().unwrap_or(false);
    let (Ok(scale), Ok(pos), Ok(size)) = (w.scale_factor(), w.outer_position(), w.inner_size())
    else {
        return;
    };
    let kind = kind(w.label()).to_string();
    let now = Geometry {
        x: pos.x as f64 / scale,
        y: pos.y as f64 / scale,
        w: size.width as f64 / scale,
        h: size.height as f64 / scale,
        max,
    };
    with(app, |p| {
        let near = |a: f64, b: f64| (a - b).abs() < 2.0;
        let ours = p.shifted.get(w.label()).is_some_and(|s| {
            near(s.x, now.x) && near(s.y, now.y) && near(s.w, now.w) && near(s.h, now.h)
        });
        let g = p.by_kind.entry(kind).or_insert(Geometry { x: 0.0, y: 0.0, w: 0.0, h: 0.0, max });
        // Maximizada: se apunta, pero no su tamaño, para volver al de antes.
        if !max && !ours {
            *g = now;
            p.shifted.remove(w.label());
        }
        g.max = max;
        p.dirty = true;
    });
}

/// Escribe lo apuntado, si ha cambiado algo.
pub fn save(app: &App) {
    with(app, |p| {
        if !p.dirty {
            return;
        }
        if let Ok(text) = serde_json::to_vec_pretty(&p.by_kind)
            && std::fs::write(app.dir.join(FILE), text).is_ok()
        {
            p.dirty = false;
        }
    });
}

/// Una ventana se ha cerrado.
pub fn closed(app: &App, label: &str) {
    with(app, |p| p.shifted.remove(label));
}

/// El área útil de una pantalla (sin la barra de Windows): x, y, ancho y alto.
fn area(m: &tauri::Monitor) -> (f64, f64, f64, f64) {
    let (s, a) = (m.scale_factor(), m.work_area());
    (
        a.position.x as f64 / s,
        a.position.y as f64 / s,
        a.size.width as f64 / s,
        a.size.height as f64 / s,
    )
}

/// Lo que añade Windows alrededor del contenido: bordes y barra de título.
const FRAME: (f64, f64) = (16.0, 40.0);

/// Dónde estaba la última ventana de este tipo, si se sabe, dentro del área útil de
/// alguna pantalla, y cuál es esa área.
fn saved<R: Runtime>(
    app: &App,
    handle: &tauri::AppHandle<R>,
    kind: &str,
    min: (f64, f64),
) -> Option<(Geometry, (f64, f64, f64, f64))> {
    let g = with(app, |p| p.by_kind.get(kind).copied())?;
    if g.w <= 0.0 || g.h <= 0.0 {
        return None;
    }
    let monitors = handle.available_monitors().ok()?;
    // La pantalla donde estaba (por su centro); si ya no está, la principal.
    let (cx, cy) = (g.x + g.w / 2.0, g.y + g.h / 2.0);
    let inside = |m: &&tauri::Monitor| {
        let (x, y, w, h) = area(m);
        cx >= x && cx < x + w && cy >= y && cy < y + h
    };
    let m = monitors.iter().find(inside).cloned().or_else(|| handle.primary_monitor().ok()?)?;
    let on = area(&m);
    Some((fit(g, min, on), on))
}

/// Mete una ventana en un área, encogiéndola si no cabe.
fn fit(g: Geometry, min: (f64, f64), (ax, ay, aw, ah): (f64, f64, f64, f64)) -> Geometry {
    let w = g.w.min(aw - FRAME.0).max(min.0);
    let h = g.h.min(ah - FRAME.1).max(min.1);
    let x = g.x.min(ax + aw - w - FRAME.0).max(ax);
    let y = g.y.min(ay + ah - h - FRAME.1).max(ay);
    Geometry { x, y, w, h, max: g.max }
}

/// Dónde abrir la ventana `label`: donde estuvo la última de su tipo o, si no se sabe, en
/// medio de la pantalla de la principal, con tamaño `size`. Si ahí ya hay otra de su
/// tipo, un poco más abajo y a la derecha, en el primer hueco. Sin pantallas, `None`.
pub fn choose<R: Runtime>(
    app: &App,
    handle: &tauri::AppHandle<R>,
    label: &str,
    size: (f64, f64),
    min: (f64, f64),
) -> Option<Geometry> {
    let of = kind(label);
    let (base, on) = saved(app, handle, of, min).or_else(|| {
        let m = handle
            .get_webview_window("main")
            .and_then(|w| w.current_monitor().ok().flatten())
            .or_else(|| handle.primary_monitor().ok().flatten())?;
        let on = area(&m);
        let mut g = fit(Geometry { x: on.0, y: on.1, w: size.0, h: size.1, max: false }, min, on);
        g.x = (on.0 + (on.2 - g.w - FRAME.0) / 2.0).max(on.0);
        g.y = (on.1 + (on.3 - g.h - FRAME.1) / 2.0).max(on.1);
        Some((g, on))
    })?;
    let taken: Vec<(f64, f64)> = handle
        .webview_windows()
        .iter()
        .filter(|(l, _)| kind(l) == of && l.as_str() != label)
        .filter_map(|(_, w)| {
            let (s, p) = (w.scale_factor().ok()?, w.outer_position().ok()?);
            Some((p.x as f64 / s, p.y as f64 / s))
        })
        .collect();
    let g = free(base, on, &taken);
    if (g.x, g.y) != (base.x, base.y) {
        with(app, |p| p.shifted.insert(label.to_string(), g));
    }
    Some(g)
}

/// El primer hueco desde `base`, bajando en diagonal y siguiendo por el borde contrario
/// al llegar al final del área. Con todo ocupado, en `base`.
fn free(base: Geometry, (ax, ay, aw, ah): (f64, f64, f64, f64), taken: &[(f64, f64)]) -> Geometry {
    let room_x = (aw - base.w - FRAME.0).max(0.0);
    let room_y = (ah - base.h - FRAME.1).max(0.0);
    let wrap = |v: f64, room: f64| if v <= room { v } else { v % (room + 1.0) };
    (0..200)
        .map(|k| {
            let by = k as f64 * STEP;
            let x = ax + wrap(base.x - ax + by, room_x);
            let y = ay + wrap(base.y - ay + by, room_y);
            Geometry { x, y, ..base }
        })
        .find(|g| !taken.iter().any(|&(x, y)| (x - g.x).abs() < NEAR && (y - g.y).abs() < NEAR))
        .unwrap_or(base)
}

/// Cuánto se desplaza cada ventana de la anterior, y a menos de cuánto se taparían.
const STEP: f64 = 28.0;
const NEAR: f64 = 12.0;

/// Pone la ventana principal donde estaba la última vez.
pub fn restore_main<R: Runtime>(app: &App, w: &tauri::WebviewWindow<R>) {
    let Some((g, _)) = saved(app, w.app_handle(), "main", (980.0, 620.0)) else { return };
    let _ = w.set_size(tauri::LogicalSize::new(g.w, g.h));
    let _ = w.set_position(tauri::LogicalPosition::new(g.x, g.y));
    if g.max {
        let _ = w.maximize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: (f64, f64, f64, f64) = (0.0, 0.0, 1920.0, 1040.0);

    /// Abre `n` ventanas seguidas y devuelve dónde quedan.
    fn open(base: Geometry, n: usize) -> Vec<(f64, f64)> {
        let mut at = Vec::new();
        for _ in 0..n {
            let g = free(base, ON, &at);
            assert!(g.x >= 0.0 && g.x + g.w + FRAME.0 <= ON.2, "se sale: {g:?}");
            assert!(g.y >= 0.0 && g.y + g.h + FRAME.1 <= ON.3, "se sale: {g:?}");
            at.push((g.x, g.y));
        }
        at
    }

    #[test]
    fn varias_ventanas_no_se_tapan_ni_se_salen() {
        let base = Geometry { x: 412.0, y: 110.0, w: 1080.0, h: 780.0, max: false };
        let at = open(base, 25);
        assert_eq!(at[0], (412.0, 110.0));
        assert_eq!(at[1], (440.0, 138.0));
        for (i, a) in at.iter().enumerate() {
            for b in &at[..i] {
                assert!((a.0 - b.0).abs() >= NEAR || (a.1 - b.1).abs() >= NEAR, "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn el_hueco_de_una_cerrada_se_vuelve_a_usar() {
        let base = Geometry { x: 100.0, y: 100.0, w: 800.0, h: 600.0, max: false };
        let g = free(base, ON, &[(128.0, 128.0)]);
        assert_eq!((g.x, g.y), (100.0, 100.0));
    }

    #[test]
    fn sin_sitio_para_desplazarla_se_queda_donde_estaba() {
        let base = Geometry { x: 0.0, y: 0.0, w: 1904.0, h: 1000.0, max: false };
        assert_eq!(open(base, 3), [(0.0, 0.0); 3]);
    }
}
