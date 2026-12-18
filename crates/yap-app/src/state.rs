//! Lo que la aplicación tiene en memoria: la base de datos y los últimos resultados,
//! para que desplazarse por una lista o reordenarla no repita la consulta.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::RwLockReadGuard;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock};
use std::time::{Duration, Instant};
use yap_core::import::Importer;
use yap_core::query::{self, Agg, Filter};
use yap_core::store::Db;

pub struct App {
    pub dir: PathBuf,
    db: RwLock<Db>,
    /// Cuánto ha tardado en abrirse, o por qué no se ha podido.
    opened: OnceLock<Result<Duration, String>>,
    /// Quien importa: uno a la vez (la orden `import` o la vigilancia de carpetas).
    importer: Mutex<Option<Importer>>,
    /// Lista de manos, en el orden en que se muestran.
    selection: Mutex<Option<Selection>>,
    players: Mutex<Option<PlayersCache>>,
    /// Mesas abiertas, por su archivo (ver `tables`).
    pub tables: Mutex<std::collections::HashMap<PathBuf, crate::tables::TableNow>>,
    /// Mesas (por su archivo) con el HUD encima: sala y cuándo se vio su ventana.
    pub on_screen: Mutex<std::collections::HashMap<PathBuf, (u8, Instant)>>,
    /// Sube cuando cambian las carpetas recordadas, para que la vigilancia lo note.
    pub sources_changed: std::sync::atomic::AtomicU64,
    /// Lo último que ha mandado cada reproductor (por la etiqueta de su ventana) a su
    /// calculadora (manos, mesa y muertas de ese momento), para abrirla como esté la mano.
    pub follow: Mutex<std::collections::HashMap<String, serde_json::Value>>,
    /// Las ventanas aparte abiertas (reproductores y calculadoras), por su etiqueta, y con
    /// qué empiezan. La de un reproductor, siempre al día: `{ hand, index }`, la mano que
    /// enseña y su número en la lista.
    pub windows: Mutex<std::collections::HashMap<String, serde_json::Value>>,
    /// Para abrirlas de una en una (ver `places::choose`).
    pub opening: Mutex<()>,
    /// Para numerar las ventanas aparte.
    pub next_window: std::sync::atomic::AtomicU32,
    /// Importación en directo (y HUD de mesa): apagada al arrancar; se enciende al jugar.
    pub live: std::sync::atomic::AtomicBool,
    /// Los HUD (`huds.json`) y cuántas veces han cambiado, para rehacer los de las mesas.
    huds: RwLock<std::sync::Arc<yap_core::hud::Config>>,
    pub huds_version: std::sync::atomic::AtomicU64,
    /// Notas del usuario sobre los jugadores, por sala y nick (`notes.json`). Al
    /// cambiar sube también `huds_version`: las mesas las enseñan.
    notes: RwLock<Arc<Notes>>,
    /// Archivos por volver a importar porque la base era de otro formato (ver `open`).
    pub reimport: Mutex<Vec<PathBuf>>,
    /// El HUD de cada reproductor en su ventana, que pinta `yap_hud` encima (por la
    /// etiqueta de la ventana: su `HWND` y lo que se enseña).
    pub layers: Mutex<std::collections::HashMap<String, (isize, yap_hud::TableView)>>,
    /// Los paneles de la última mano de cada reproductor, por asiento (ver `replay`).
    pub replays: Mutex<std::collections::HashMap<String, Vec<Option<Seated>>>>,
    /// Dónde estaba cada tipo de ventana (ver `places`).
    pub places: Mutex<crate::places::Places>,
}

/// Un jugador en un reproductor: su panel y de quién es la nota que se puede escribir desde
/// él (`yap_hud::SeatView::note_to`).
#[derive(Clone)]
pub struct Seated {
    pub panel: yap_core::hud::Panel,
    pub note_to: Option<(u8, String)>,
}

/// Totales de todos los jugadores: versión de la base, filtro y resultado.
type PlayersCache = (u64, Filter, Arc<Vec<Agg>>);

/// Lo que pidió la lista de manos, para rehacerla si entran manos nuevas: los números
/// de fila cambian.
struct Selection {
    version: u64,
    filter: Filter,
    sort: String,
    desc: bool,
    rows: Arc<Vec<u32>>,
}

/// Carpetas de las que se importan manos y salas con las que se juega.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Carpetas que solo se importan (al pedirlo o al encender «Mientras juegas»).
    pub sources: Vec<PathBuf>,
    /// Salas: su carpeta y si se vigila mientras se juega (ver `rooms`).
    pub rooms: Vec<Room>,
    /// Encender «Mientras juegas» al abrir el programa.
    pub live_at_start: bool,
    /// De versiones anteriores: dónde se habían dejado los paneles del HUD de mesa,
    /// iguales para todos los HUD. Al abrir pasan a ser los del HUD en uso
    /// (`yap_core::hud::Layout::places`) y esto se vacía.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub table_hud: std::collections::BTreeMap<String, [f32; 2]>,
}

/// Notas del usuario sobre los jugadores, por sala y nick.
#[derive(Clone, Default)]
pub struct Notes(std::collections::HashMap<(u8, String), String>);

/// Una nota en `notes.json`.
#[derive(Clone, Serialize, Deserialize)]
pub struct Note {
    pub site: u8,
    pub name: String,
    pub text: String,
}

impl Notes {
    /// Lee `notes.json`; si no está o no se entiende, sin notas (un archivo que no se
    /// entiende no se pisa hasta que se escriba una nota).
    fn load(dir: &std::path::Path) -> Notes {
        let list: Vec<Note> = std::fs::read(dir.join("notes.json"))
            .ok()
            .and_then(|b| {
                serde_json::from_slice(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)).ok()
            })
            .unwrap_or_default();
        Notes(list.into_iter().map(|n| ((n.site, n.name), n.text)).collect())
    }

    /// Se escribe en otro archivo y se cambia por el bueno: un corte no deja las notas
    /// a medias.
    fn save(&self, dir: &std::path::Path) -> std::io::Result<()> {
        let mut list = self.list();
        list.sort_by(|a, b| (a.site, &a.name).cmp(&(b.site, &b.name)));
        let text = serde_json::to_vec_pretty(&list)?;
        let tmp = dir.join("notes.json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, dir.join("notes.json"))
    }

    pub fn get(&self, site: u8, name: &str) -> &str {
        self.0.get(&(site, name.to_string())).map_or("", String::as_str)
    }

    fn set(&mut self, site: u8, name: &str, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            self.0.remove(&(site, name.to_string()));
        } else {
            self.0.insert((site, name.to_string()), text.to_string());
        }
    }

    pub fn list(&self) -> Vec<Note> {
        self.0
            .iter()
            .map(|((site, name), text)| Note {
                site: *site,
                name: name.clone(),
                text: text.clone(),
            })
            .collect()
    }
}

/// Una sala con la que se juega.
#[derive(Clone, Serialize, Deserialize)]
pub struct Room {
    /// `yap_core::hand::Site`.
    pub site: u8,
    /// La carpeta de la cuenta, donde la sala escribe las manos.
    pub folder: Option<PathBuf>,
    /// Vigilarla mientras se juega: sus manos entran en cuanto acaban y sus mesas
    /// llevan HUD.
    pub on: bool,
}

/// Si un hilo falla con el candado cogido los datos siguen valiendo: solo se
/// modifican al final de cada lote.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl App {
    pub fn new(dir: PathBuf) -> App {
        App {
            dir,
            db: RwLock::default(),
            opened: OnceLock::new(),
            importer: Mutex::default(),
            selection: Mutex::default(),
            players: Mutex::default(),
            tables: Mutex::default(),
            on_screen: Mutex::default(),
            sources_changed: Default::default(),
            follow: Default::default(),
            windows: Default::default(),
            opening: Mutex::default(),
            next_window: Default::default(),
            live: Default::default(),
            huds: Default::default(),
            huds_version: Default::default(),
            notes: Default::default(),
            reimport: Mutex::default(),
            layers: Mutex::default(),
            replays: Mutex::default(),
            places: Mutex::default(),
        }
    }

    /// Los HUD tal como están ahora.
    pub fn huds(&self) -> Arc<yap_core::hud::Config> {
        self.huds.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn save_huds(&self, mut c: yap_core::hud::Config) -> Result<(), String> {
        c.complete();
        c.save(&self.dir).map_err(|e| e.to_string())?;
        *self.huds.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(c);
        self.huds_version.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    pub fn open(&self) {
        let t = Instant::now();
        *self.huds.write().unwrap_or_else(PoisonError::into_inner) =
            Arc::new(yap_core::hud::Config::load(&self.dir));
        self.adopt_table_hud();
        *self.notes.write().unwrap_or_else(PoisonError::into_inner) =
            Arc::new(Notes::load(&self.dir));
        let mut result = Db::open(&self.dir);
        // De otro formato (una versión anterior del programa): se aparta y la página
        // vuelve a importar lo que tenía (`take_reimport`).
        if result.is_err()
            && let Some(format) = yap_core::store::other_format(&self.dir)
        {
            result = yap_core::import::set_aside(&self.dir, format).and_then(|files| {
                *lock(&self.reimport) = files;
                Db::open(&self.dir)
            });
        }
        let result = result.map(|db| {
            *self.db.write().unwrap_or_else(PoisonError::into_inner) = db;
            t.elapsed()
        });
        let _ = self.opened.set(result.map_err(|e| e.to_string()));
    }

    /// Lo que se había arrastrado en las mesas con versiones anteriores pasa a ser la
    /// posición de los paneles del HUD en uso, si aún no tenía.
    fn adopt_table_hud(&self) {
        let mut config = self.config();
        if config.table_hud.is_empty() {
            return;
        }
        let mut huds = (*self.huds()).clone();
        let active = huds.active.clone();
        if let Some(l) = huds.layouts.iter_mut().find(|l| l.id == active)
            && l.places.is_empty()
        {
            l.places = std::mem::take(&mut config.table_hud);
            if self.save_huds(huds).is_err() {
                return;
            }
        }
        config.table_hud.clear();
        let _ = self.save_config(&config);
    }

    pub fn opened(&self) -> Result<Duration, String> {
        self.opened.wait().clone()
    }

    pub fn read(&self) -> Result<RwLockReadGuard<'_, Db>, String> {
        self.opened()?;
        Ok(self.db.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// La base compartida, para importar: el importador solo la bloquea para añadir.
    pub fn shared(&self) -> Result<&RwLock<Db>, String> {
        self.opened()?;
        Ok(&self.db)
    }

    /// El importador, esperando si otro está importando.
    pub fn importer(&self) -> Result<MutexGuard<'_, Option<Importer>>, String> {
        self.opened()?;
        let mut imp = lock(&self.importer);
        if imp.is_none() {
            *imp = Some(Importer::open(&self.dir).map_err(|e| e.to_string())?);
        }
        Ok(imp)
    }

    /// Prepara la lista de manos.
    pub fn select(&self, db: &Db, filter: Filter, sort: String, desc: bool) -> Arc<Vec<u32>> {
        let rows = Arc::new(sorted(db, &filter, &sort, desc));
        let s = Selection { version: db.version, filter, sort, desc, rows: rows.clone() };
        *lock(&self.selection) = Some(s);
        rows
    }

    /// La lista de manos, rehecha si han entrado manos desde que se pidió.
    pub fn selection(&self, db: &Db) -> Arc<Vec<u32>> {
        let mut s = lock(&self.selection);
        match &mut *s {
            None => Arc::default(),
            Some(s) if s.version == db.version => s.rows.clone(),
            Some(s) => {
                s.rows = Arc::new(sorted(db, &s.filter, &s.sort, s.desc));
                s.version = db.version;
                s.rows.clone()
            }
        }
    }

    /// Totales de todos los jugadores, repitiendo la consulta solo si cambia el filtro
    /// o entran manos.
    pub fn all_players(&self, db: &Db, f: &Filter) -> Arc<Vec<Agg>> {
        let mut last = lock(&self.players);
        match &*last {
            Some((v, g, all)) if *v == db.version && g == f => all.clone(),
            _ => {
                let all = Arc::new(query::by_player(db, f));
                *last = Some((db.version, f.clone(), all.clone()));
                all
            }
        }
    }

    /// Las notas de los jugadores tal como están ahora.
    pub fn notes(&self) -> Arc<Notes> {
        self.notes.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Cambia la nota de un jugador (vacía: la quita) y la guarda.
    pub fn set_note(&self, site: u8, name: &str, text: &str) -> Result<(), String> {
        let mut notes = (*self.notes()).clone();
        notes.set(site, name, text);
        notes.save(&self.dir).map_err(|e| e.to_string())?;
        *self.notes.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(notes);
        self.huds_version.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    pub fn config(&self) -> Config {
        std::fs::read(self.dir.join("config.json"))
            .ok()
            // El Bloc de notas y PowerShell lo guardan con BOM delante.
            .and_then(|b| {
                serde_json::from_slice(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)).ok()
            })
            .unwrap_or_default()
    }

    pub fn save_config(&self, c: &Config) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(c).map_err(|e| e.to_string())?;
        std::fs::write(self.dir.join("config.json"), text).map_err(|e| e.to_string())?;
        self.sources_changed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }
}

/// Las filas que pasan el filtro, en el orden pedido.
fn sorted(db: &Db, f: &Filter, sort: &str, desc: bool) -> Vec<u32> {
    use rayon::prelude::*;
    let r = &db.rows;
    let mut rows = query::select(db, f);
    match sort {
        "net" => rows.par_sort_by_key(|&i| r.net[i as usize]),
        "bb" => rows.par_sort_by_key(|&i| r.milli_bb[i as usize]),
        "ev" => rows.par_sort_by_key(|&i| r.ev[i as usize]),
        "ev_bb" => rows.par_sort_by_key(|&i| r.ev_milli_bb[i as usize]),
        "limit" => rows.par_sort_by_key(|&i| r.bb[i as usize]),
        _ => {} // ya van por fecha
    }
    if desc {
        rows.reverse();
    }
    rows
}
