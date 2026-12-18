//! Vigilar carpetas de historiales para importar cada mano en cuanto la sala la escribe.
//!
//! Dos vías a la vez:
//! - los avisos de Windows (`ReadDirectoryChangesW`, a través de `notify`), que llegan
//!   al instante cuando aparece o cambia un archivo en la carpeta o sus subcarpetas;
//! - y, por si un aviso se retrasa (Windows puede esperar a vaciar su caché de disco
//!   para avisar de que un archivo ha crecido), mirar cada poco el tamaño de los
//!   archivos «calientes»: los que han cambiado hace poco, que son las mesas abiertas.
//!   Son pocos, así que cuesta nada.

use crate::import::is_history;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use rustc_hash::FxHashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant, SystemTime};

/// Cada cuánto se mira el tamaño de los archivos calientes.
const POLL: Duration = Duration::from_millis(500);
/// Tras un aviso, cuánto se esperan otros (una mano llega en una o pocas escrituras).
const SETTLE: Duration = Duration::from_millis(15);
/// Un archivo sin cambios desde hace tanto deja de estar caliente.
const HOT_FOR: Duration = Duration::from_secs(30 * 60);

pub struct Watch {
    roots: Vec<PathBuf>,
    _watcher: Option<RecommendedWatcher>,
    events: Receiver<notify::Result<Event>>,
    hot: FxHashMap<PathBuf, Hot>,
    last_poll: Instant,
}

struct Hot {
    len: u64,
    modified: Option<SystemTime>,
    changed: Instant,
}

impl Watch {
    /// Empieza a vigilar unas carpetas. Las que no existen se ignoran.
    pub fn new(roots: &[PathBuf]) -> Watch {
        let (tx, events) = channel();
        let mut watcher = notify::recommended_watcher(tx).ok();
        if let Some(w) = &mut watcher {
            for r in roots.iter().filter(|r| r.is_dir()) {
                let _ = w.watch(r, RecursiveMode::Recursive);
            }
        }
        let mut w = Watch {
            roots: roots.to_vec(),
            _watcher: watcher,
            events,
            hot: FxHashMap::default(),
            last_poll: Instant::now(),
        };
        let now = SystemTime::now();
        for r in roots {
            w.seed(r, now);
        }
        w
    }

    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    /// Los archivos que han cambiado hace poco: las mesas que probablemente están abiertas.
    pub fn hot(&self) -> Vec<PathBuf> {
        self.hot.keys().cloned().collect()
    }

    /// Los archivos que han cambiado hace poco empiezan calientes.
    fn seed(&mut self, dir: &Path, now: SystemTime) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let path = e.path();
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                self.seed(&path, now);
            } else if is_history(&path)
                && let Ok(t) = m.modified()
                && now.duration_since(t).is_ok_and(|d| d < HOT_FOR)
            {
                self.hot
                    .insert(path, Hot { len: m.len(), modified: Some(t), changed: Instant::now() });
            }
        }
    }

    /// Espera como mucho `timeout` a que aparezcan o crezcan archivos, y los devuelve.
    pub fn next(&mut self, timeout: Duration) -> Vec<PathBuf> {
        let end = Instant::now() + timeout;
        let mut changed = Vec::new();
        loop {
            let now = Instant::now();
            if now >= end && changed.is_empty() {
                return changed;
            }
            let wait = if changed.is_empty() {
                (self.last_poll + POLL).min(end).saturating_duration_since(now)
            } else {
                SETTLE
            };
            match self.events.recv_timeout(wait) {
                Ok(Ok(e)) => self.event(e, &mut changed),
                Ok(Err(_)) => {}
                Err(RecvTimeoutError::Timeout) if !changed.is_empty() => break,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => std::thread::sleep(wait),
            }
            if self.last_poll.elapsed() >= POLL {
                self.poll(&mut changed);
            }
        }
        changed.sort();
        changed.dedup();
        changed
    }

    fn event(&mut self, e: Event, changed: &mut Vec<PathBuf>) {
        if !matches!(e.kind, EventKind::Create(_) | EventKind::Modify(_) | EventKind::Any) {
            return;
        }
        for p in e.paths {
            if is_history(&p) && p.is_file() {
                self.touch(&p);
                changed.push(p);
            } else if p.is_dir() {
                // Una carpeta nueva o movida entera (PT4 crea una por día).
                self.seed(&p, SystemTime::now());
                changed.extend(self.recent_in(&p));
            }
        }
    }

    fn recent_in(&self, dir: &Path) -> Vec<PathBuf> {
        self.hot.keys().filter(|p| p.starts_with(dir)).cloned().collect()
    }

    /// Anota cómo está un archivo ahora; devuelve si ha cambiado desde la última vez.
    fn touch(&mut self, path: &Path) -> bool {
        let Ok(m) = fs::metadata(path) else {
            self.hot.remove(path);
            return false;
        };
        let (len, modified) = (m.len(), m.modified().ok());
        let h = self.hot.entry(path.into()).or_insert(Hot {
            len: u64::MAX,
            modified: None,
            changed: Instant::now(),
        });
        let moved = h.len != len || h.modified != modified;
        if moved {
            (h.len, h.modified, h.changed) = (len, modified, Instant::now());
        }
        moved
    }

    fn poll(&mut self, changed: &mut Vec<PathBuf>) {
        self.last_poll = Instant::now();
        let paths: Vec<PathBuf> = self.hot.keys().cloned().collect();
        for p in paths {
            if self.touch(&p) {
                changed.push(p);
            }
        }
        self.hot.retain(|_, h| h.changed.elapsed() < HOT_FOR);
    }
}
