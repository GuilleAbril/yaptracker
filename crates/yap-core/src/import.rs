//! Importación: archivos `.txt` o copias `.zip` de PokerTracker 4 -> manos -> lote
//! ordenado por fecha -> segmento.
//!
//! Pensada para ir mientras se juega: de cada archivo solo se lee lo que ha crecido
//! desde la última vez (`Source::read`), una última mano a medias se deja para la
//! siguiente, y leer, analizar y escribir el segmento van sin bloquear la base: las
//! consultas solo esperan a `Db::commit`, que dura milisegundos.

use crate::analyze::{PlayerRow, analyze};
use crate::check::{self, Checks};
use crate::ev;
use crate::hand::{Hand, HandError};
use crate::parse;
use crate::pt4;
use crate::store::{self, Db, HandRow, NO_HERO, NewHands, PlayerKey};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Texto que se procesa de una vez; limita la memoria con historiales enormes.
const BATCH_BYTES: u64 = 512 * 1024 * 1024;
/// Todos los jugadores con nombre oculto comparten este.
pub const ANONYMOUS: &str = "(oculto)";
const SOURCES: &str = "sources.tsv";
/// Bytes del principio y de antes del punto de lectura que se comprueban para saber
/// que el archivo solo ha crecido (y no se ha reescrito ni es otro con el mismo nombre).
const TAIL: u64 = 256;
/// Un archivo sin cambios desde hace tanto ya no se está escribiendo: una mano a
/// medias al final no se va a completar.
const SETTLED: Duration = Duration::from_secs(60);

#[derive(Default, Debug)]
pub struct Report {
    pub files: usize,
    pub unchanged: usize,
    /// Archivos que no se han podido abrir porque otro programa los estaba moviendo o
    /// escribiendo; se reintentan la próxima vez.
    pub busy: usize,
    pub bytes: u64,
    pub added: usize,
    pub duplicates: usize,
    /// Manos a medias al final de un archivo, que se leerán cuando acaben.
    pub pending: usize,
    pub errors: FxHashMap<HandError, usize>,
    /// Los primeros textos que no se han podido leer, para poder investigarlos.
    pub samples: Vec<(HandError, String)>,
}

impl Report {
    fn error(&mut self, e: HandError, text: &[u8]) {
        *self.errors.entry(e).or_default() += 1;
        if self.samples.iter().filter(|s| s.0 == e).count() < 5 {
            self.samples.push((e, String::from_utf8_lossy(text).into_owned()));
        }
    }
}

/// Una mano leída, con los nombres todavía como texto.
struct Parsed<'a> {
    row: HandRow,
    hero: Option<u8>,
    names: Vec<&'a [u8]>,
    rows: Vec<PlayerRow>,
    text: &'a [u8],
    /// Hubo all-in antes del river: falta calcular el EV (ver `add_ev`).
    all_in: bool,
}

type Reading<'a> = Result<Parsed<'a>, (HandError, &'a [u8])>;

/// Quien importa. Solo puede haber uno a la vez por base; las consultas pueden seguir.
pub struct Importer {
    dir: PathBuf,
    sources: Sources,
    /// Hilos propios: con los de siempre, una consulta tendría que esperar a que
    /// acabaran los trozos de importación que ya estaban en cola.
    pool: std::sync::Arc<rayon::ThreadPool>,
}

/// Un archivo que hay que leer, desde `from`.
struct Todo {
    path: PathBuf,
    /// Bytes que hay por leer, más o menos (para repartir los lotes).
    size: u64,
    from: u64,
    /// Ver `Source::tail`.
    tail: u32,
}

/// Lo leído de un archivo: `buf[at..]` es lo nuevo, que empieza en `from` del archivo.
struct Loaded {
    /// Los primeros bytes del archivo.
    head: Vec<u8>,
    buf: Vec<u8>,
    at: usize,
    from: u64,
    len: u64,
    modified: u64,
    settled: bool,
}

impl Importer {
    pub fn open(dir: &Path) -> io::Result<Importer> {
        let pool = rayon::ThreadPoolBuilder::new()
            .thread_name(|i| format!("importar-{i}"))
            .build()
            .map_err(io::Error::other)?;
        Ok(Importer { dir: dir.into(), sources: Sources::load(dir)?, pool: pool.into() })
    }

    /// Importa archivos o carpetas. `progress` se llama después de guardar cada lote.
    pub fn import(
        &mut self,
        db: &RwLock<Db>,
        paths: &[PathBuf],
        progress: impl FnMut(&Report) + Send,
    ) -> io::Result<Report> {
        let pool = self.pool.clone();
        pool.install(|| self.import_here(db, paths, progress))
    }

    fn import_here(
        &mut self,
        db: &RwLock<Db>,
        paths: &[PathBuf],
        mut progress: impl FnMut(&Report),
    ) -> io::Result<Report> {
        let mut report = Report::default();
        let mut files = Vec::new();
        for p in paths {
            collect(p, &mut files)?;
        }
        files.sort();
        files.dedup();
        report.files = files.len();

        let (backups, texts): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| is_backup(f));
        let mut todo = Vec::new();
        for f in texts {
            match self.todo(f)? {
                Some(t) => todo.push(t),
                None => report.unchanged += 1,
            }
        }
        let mut rest = &todo[..];
        while !rest.is_empty() {
            let (mut bytes, mut n) = (0, 0);
            while n < rest.len() && (n == 0 || bytes + rest[n].size <= BATCH_BYTES) {
                bytes += rest[n].size;
                n += 1;
            }
            let (now, later) = rest.split_at(n);
            rest = later;
            self.import_texts(db, now, &mut report)?;
            progress(&report);
        }
        for f in backups {
            let Ok(stamp) = Stamp::of(&f) else {
                report.busy += 1;
                continue;
            };
            if self.sources.files.get(&f).is_some_and(|s| s.stamp() == stamp) {
                report.unchanged += 1;
                continue;
            }
            let (mut texts, mut size) = (Vec::new(), 0);
            pt4::read(&f, |t| {
                size += t.len() as u64;
                texts.push(t);
                if size >= BATCH_BYTES {
                    add_texts(db, &texts, &mut report)?;
                    progress(&report);
                    texts.clear();
                    size = 0;
                }
                Ok(())
            })?;
            add_texts(db, &texts, &mut report)?;
            let source =
                Source { len: stamp.len, modified: stamp.modified, read: stamp.len, tail: 0 };
            self.sources.files.insert(f, source);
            self.sources.save(&self.dir)?;
            progress(&report);
        }
        Ok(report)
    }

    /// Qué hay que leer de un archivo, o nada si no ha cambiado.
    fn todo(&mut self, path: PathBuf) -> io::Result<Option<Todo>> {
        let stamp = match Stamp::of(&path) {
            Ok(s) => s,
            // Lo ha movido otro programa mientras tanto: se verá en su sitio nuevo.
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        if let Some(s) = self.sources.files.get(&path) {
            let size = stamp.len.saturating_sub(s.read);
            let todo = Todo { path, size, from: s.read, tail: s.tail };
            return Ok((s.stamp() != stamp).then_some(todo));
        }
        // PokerTracker 4 mueve los archivos tal cual a otra carpeta: si hay uno con el
        // mismo nombre ya leído, se sigue desde donde se quedó (se comprueba al leer).
        let moved = path.file_name().and_then(|n| self.sources.by_name(n)).and_then(|same| {
            same.iter().filter(|s| s.read <= stamp.len).max_by_key(|s| s.read).copied()
        });
        Ok(Some(match moved {
            Some(s) => Todo { path, size: stamp.len - s.read, from: s.read, tail: s.tail },
            None => Todo { path, size: stamp.len, from: 0, tail: 0 },
        }))
    }

    fn import_texts(
        &mut self,
        db: &RwLock<Db>,
        todo: &[Todo],
        report: &mut Report,
    ) -> io::Result<()> {
        let now = SystemTime::now();
        let loaded: Vec<Option<Loaded>> =
            todo.par_iter().map(|t| load(t, now)).collect::<io::Result<_>>()?;
        let read: Vec<(Vec<Reading>, usize, usize)> = loaded
            .par_iter()
            .map(|l| match l {
                Some(l) => read_new(&l.buf[l.at..], l.settled),
                None => (Vec::new(), 0, 0),
            })
            .collect();
        let mut hands = Vec::new();
        for ((t, l), (reads, used, pending)) in todo.iter().zip(&loaded).zip(read) {
            let Some(l) = l else {
                report.busy += 1;
                continue;
            };
            report.bytes += (l.buf.len() - l.at) as u64;
            report.pending += pending;
            for r in reads {
                match r {
                    Ok(h) => hands.push(h),
                    Err((e, text)) => report.error(e, text),
                }
            }
            let end = l.at + used;
            let read = l.from + used as u64;
            let tail = mark(&l.head, &l.buf[end.saturating_sub(TAIL as usize)..end], read);
            let s = Source { len: l.len, modified: l.modified, read, tail };
            self.sources.files.insert(t.path.clone(), s);
        }
        save(db, hands, report)?;
        // Después de guardar las manos: si se corta antes, se vuelven a leer y se descartan.
        self.sources.save(&self.dir)
    }
}

/// Lee lo nuevo de un archivo. `None` si otro programa lo tiene ocupado o lo ha movido.
fn load(t: &Todo, now: SystemTime) -> io::Result<Option<Loaded>> {
    let busy = |e: &io::Error| {
        // 32 y 33: el archivo o una parte está en uso por otro proceso (Windows).
        e.kind() == io::ErrorKind::NotFound || matches!(e.raw_os_error(), Some(32 | 33))
    };
    let mut f = match File::open(&t.path) {
        Ok(f) => f,
        Err(e) if busy(&e) => return Ok(None),
        Err(e) => return Err(e),
    };
    let m = f.metadata()?;
    let modified = m.modified()?;
    let mut l = Loaded {
        head: Vec::new(),
        buf: Vec::new(),
        at: 0,
        from: t.from,
        len: m.len(),
        modified: millis(modified),
        settled: now.duration_since(modified).is_ok_and(|d| d >= SETTLED),
    };
    (&f).take(TAIL).read_to_end(&mut l.head)?;
    if t.from > 0 && t.from <= l.len {
        let back = t.from.min(TAIL);
        f.seek(SeekFrom::Start(t.from - back))?;
        f.read_to_end(&mut l.buf)?;
        l.at = back as usize;
        if l.buf.len() >= l.at && mark(&l.head, &l.buf[..l.at], t.from) == t.tail {
            return Ok(Some(l));
        }
    }
    // Nuevo, o no es el mismo que se leyó: entero. Las manos repetidas se descartan.
    (l.buf, l.at, l.from) = (Vec::new(), 0, 0);
    f.seek(SeekFrom::Start(0))?;
    f.read_to_end(&mut l.buf)?;
    Ok(Some(l))
}

/// Huella de lo leído hasta `read`: su principio y lo que hay justo antes de `read`.
fn mark(head: &[u8], before: &[u8], read: u64) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(&head[..head.len().min(read as usize)]);
    h.update(before);
    h.finalize()
}

/// Las manos de un texto que acaba donde acaba el archivo por ahora. Devuelve las
/// manos, cuántos bytes se han leído del todo y cuántas manos quedan a medias.
///
/// La última mano puede estar escribiéndose. Se da por acabada si se lee bien y la
/// sigue un salto de línea; si no se lee, solo se cuenta como error si después hay una
/// línea en blanco (888 deja varias tras cada mano) o si el archivo ya no cambia.
fn read_new(text: &[u8], settled: bool) -> (Vec<Reading<'_>>, usize, usize) {
    let chunks: Vec<&[u8]> = parse::split(text).collect();
    let mut out = Vec::with_capacity(chunks.len());
    let mut used = 0;
    for (i, &c) in chunks.iter().enumerate() {
        let end = c.as_ptr().addr() - text.as_ptr().addr() + c.len();
        let r = read_hand(c);
        if i + 1 == chunks.len() && !settled {
            let lines = text[end..].iter().filter(|&&b| b == b'\n').count();
            if lines < if r.is_ok() { 1 } else { 2 } {
                return (out, used, 1);
            }
        }
        out.push(r);
        used = end;
    }
    if settled {
        used = text.len();
    }
    (out, used, 0)
}

/// Lee y guarda las manos de unos textos completos.
pub fn add_texts(db: &RwLock<Db>, texts: &[Vec<u8>], report: &mut Report) -> io::Result<()> {
    let parsed: Vec<Vec<Reading>> = texts.par_iter().map(|t| read_new(t, true).0).collect();
    let mut hands = Vec::new();
    for r in parsed.into_iter().flatten() {
        match r {
            Ok(h) => hands.push(h),
            Err((e, text)) => report.error(e, text),
        }
    }
    save(db, hands, report)
}

fn read_db(db: &RwLock<Db>) -> RwLockReadGuard<'_, Db> {
    db.read().unwrap_or_else(PoisonError::into_inner)
}

fn write_db(db: &RwLock<Db>) -> RwLockWriteGuard<'_, Db> {
    db.write().unwrap_or_else(PoisonError::into_inner)
}

/// Descarta las repetidas y guarda las demás. La base solo se bloquea para añadirlas.
fn save(db: &RwLock<Db>, mut hands: Vec<Parsed>, report: &mut Report) -> io::Result<()> {
    {
        let db = read_db(db);
        let mut here = FxHashSet::default();
        hands.retain(|h| {
            let key = (h.row.site, h.row.game_no);
            let new = !db.seen().contains(&key) && here.insert(key);
            report.duplicates += !new as usize;
            new
        });
    }
    if hands.is_empty() {
        return Ok(());
    }
    hands.par_sort_by_key(|h| (h.row.time, h.row.game_no));
    add_ev(&mut hands);
    report.added += hands.len();

    let new = new_hands(hands);
    let mut staged = read_db(db).stage(new);
    staged.write()?;
    write_db(db).commit(staged)?;
    // Los segmentos pequeños de la importación en directo se juntan al ir llegando.
    loop {
        let Some(merge) = read_db(db).plan_merge() else { break };
        let merged = merge.build()?;
        write_db(db).commit_merge(&merged)?;
        merged.clean();
    }
    Ok(())
}

fn new_hands(hands: Vec<Parsed>) -> NewHands {
    let mut b = NewHands::default();
    // Todo del tamaño justo desde el principio: crecer a saltos copia cientos de MB.
    b.raw.reserve_exact(hands.iter().map(|h| h.text.len() + 1).sum());
    b.hands.reserve_exact(hands.len());
    b.hero_row.reserve_exact(hands.len());
    let rows: usize = hands.iter().map(|h| h.rows.len()).sum();
    let r = &mut b.rows;
    r.player.reserve_exact(rows);
    r.hand.reserve_exact(rows);
    r.net.reserve_exact(rows);
    r.ev.reserve_exact(rows);
    r.stack.reserve_exact(rows);
    r.reserve_masks(rows);
    r.aggr.reserve_exact(rows);
    r.position.reserve_exact(rows);
    r.opener.reserve_exact(rows);
    r.hole.reserve_exact(rows);
    let mut ids: FxHashMap<(u8, &[u8]), u32> = FxHashMap::default();
    for mut h in hands {
        (h.row.raw_block, h.row.raw_off) = Db::raw_pos(b.raw.len());
        h.row.raw_len = h.text.len() as u32;
        b.raw.extend(h.text);
        b.raw.push(b'\n'); // para poder volver a separarlas leyendo solo el .raw
        let mut hero = NO_HERO;
        for (r, name) in h.rows.iter().zip(&h.names) {
            let site = h.row.site;
            let id = *ids.entry((site, name)).or_insert_with(|| {
                let name = String::from_utf8_lossy(name).into_owned();
                b.names.push(PlayerKey { site, name });
                b.names.len() as u32 - 1
            });
            if h.hero == Some(r.seat) {
                hero = b.rows.player.len() as u32;
            }
            b.rows.player.push(id);
            b.rows.hand.push(b.hands.len() as u32);
            b.rows.net.push(r.net);
            b.rows.ev.push(r.ev);
            b.rows.stack.push(r.stack);
            b.rows.push_masks(r.opps, r.acts);
            b.rows.aggr.push(r.aggr);
            b.rows.position.push(r.position);
            b.rows.opener.push(r.opener);
            b.rows.hole.push(r.hole);
        }
        b.hero_row.push(hero);
        b.hands.push(h.row);
    }
    b
}

fn read_hand(text: &[u8]) -> Reading<'_> {
    let text = text.trim_ascii_end();
    let h = parse::parse(text).map_err(|e| (e, text))?;
    let mut rows = Vec::with_capacity(h.seats.len());
    analyze(&h, &mut rows);
    let names = rows
        .iter()
        .map(|r| {
            let s = &h.seats[r.seat as usize];
            if s.anon { ANONYMOUS.as_bytes() } else { s.name }
        })
        .collect();
    let row = hand_row(&h, rows.len());
    let all_in = ev::wanted(&h);
    Ok(Parsed { row, hero: h.hero, names, rows, text, all_in })
}

/// El EV de las manos con all-in. Va aparte y solo con las manos nuevas: es lo único
/// caro de leer una mano, y en una copia de PT4 casi todas están repetidas.
fn add_ev(hands: &mut [Parsed]) {
    hands.par_iter_mut().filter(|p| p.all_in).for_each(|p| {
        let Some(a) = parse::parse(p.text).ok().as_ref().and_then(ev::all_in) else { return };
        for r in &mut p.rows {
            r.ev = a.net[r.seat as usize].clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        }
        p.row.kind |= store::KIND_ALL_IN;
    });
}

fn hand_row(h: &Hand, players: usize) -> HandRow {
    let flags = [
        (h.tourney, store::KIND_TOURNEY),
        (h.snap, store::KIND_SNAP),
        (h.showdown, store::KIND_SHOWDOWN),
        (h.runouts > 1, store::KIND_TWO_RUNOUTS),
    ];
    HandRow {
        game_no: h.game_no,
        time: h.time,
        bb: h.bb as u32,
        sb: h.sb as u32,
        rake: h.rake as u32,
        raw_block: 0,
        raw_off: 0,
        raw_len: 0,
        hero: NO_HERO,
        board: h.board,
        site: h.site as u8,
        kind: flags.iter().filter(|f| f.0).fold(0, |k, f| k | f.1),
        players: players as u8,
        max_seats: h.max_seats,
        street: h.street as u8,
        pad: [0; 6],
    }
}

/// Aplica las comprobaciones de `check` a archivos o carpetas, sin importar nada.
pub fn check_files(paths: &[PathBuf]) -> io::Result<Checks> {
    let mut files = Vec::new();
    for p in paths {
        collect(p, &mut files)?;
    }
    files.retain(|f| !is_backup(f));
    files
        .par_iter()
        .map(|f| Ok(check::check(&fs::read(f)?)))
        .try_reduce(Checks::default, |a, b| Ok(a.merge(b)))
}

pub fn is_backup(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

/// Si es un archivo que se puede importar: un historial o una copia de PT4.
pub fn is_history(path: &Path) -> bool {
    is_backup(path) || path.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt"))
}

fn collect(path: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    if path.is_dir() {
        for e in fs::read_dir(path)? {
            collect(&e?.path(), out)?;
        }
    } else if is_history(path) {
        out.push(path.to_path_buf());
    }
    Ok(())
}

fn millis(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Stamp {
    len: u64,
    modified: u64,
}

impl Stamp {
    fn of(path: &Path) -> io::Result<Stamp> {
        let m = fs::metadata(path)?;
        Ok(Stamp { len: m.len(), modified: millis(m.modified()?) })
    }
}

/// Lo que se sabe de un archivo ya importado.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Source {
    len: u64,
    modified: u64,
    /// Hasta dónde se ha leído (sin la mano a medias del final, si la había).
    read: u64,
    /// Huella del principio del archivo y de lo que hay justo antes de `read` (`mark`).
    tail: u32,
}

impl Source {
    fn stamp(&self) -> Stamp {
        Stamp { len: self.len, modified: self.modified }
    }
}

/// Aparta una base de datos de otro formato (`store::other_format`): sus segmentos y la
/// lista de lo importado pasan a la carpeta `formato-N` dentro de `dir`, sin borrar
/// nada, y la base queda vacía. Devuelve los archivos que tenía importados y siguen
/// ahí, para volver a importarlos.
pub fn set_aside(dir: &Path, format: u32) -> io::Result<Vec<PathBuf>> {
    let sources = Sources::load(dir)?;
    let mut to = dir.join(format!("formato-{format}"));
    let mut n = 1;
    while to.exists() {
        n += 1;
        to = dir.join(format!("formato-{format}-{n}"));
    }
    fs::create_dir(&to)?;
    for e in fs::read_dir(dir)?.flatten() {
        let path = e.path();
        let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("");
        if path.is_file() && (matches!(ext, "seg" | "raw") || e.file_name() == SOURCES) {
            fs::rename(&path, to.join(e.file_name()))?;
        }
    }
    let mut files: Vec<PathBuf> = sources.files.into_keys().filter(|p| p.is_file()).collect();
    files.sort();
    Ok(files)
}

/// Archivos ya importados, para no releer los que no han cambiado ni lo ya leído de
/// los que crecen. Si se pierde no pasa nada: las manos repetidas se descartan.
#[derive(Default)]
struct Sources {
    files: FxHashMap<PathBuf, Source>,
    names: Option<FxHashMap<OsString, Vec<Source>>>,
}

impl Sources {
    fn load(dir: &Path) -> io::Result<Sources> {
        let text = match fs::read_to_string(dir.join(SOURCES)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            t => t?,
        };
        let line = |l: &str| {
            let f: Vec<&str> = l.splitn(5, '\t').collect();
            let n = |i: usize| f.get(i)?.parse().ok();
            let source = match f.len() {
                // Formato anterior, sin el punto de lectura: si cambia, se relee entero.
                3 => Source { len: n(0)?, modified: n(1)?, read: 0, tail: 0 },
                _ => Source {
                    len: n(0)?,
                    modified: n(1)?,
                    read: n(2)?,
                    tail: f.get(3)?.parse().ok()?,
                },
            };
            Some((PathBuf::from(f.last()?), source))
        };
        Ok(Sources { files: text.lines().filter_map(line).collect(), names: None })
    }

    fn save(&mut self, dir: &Path) -> io::Result<()> {
        self.names = None;
        let mut out = String::new();
        for (p, s) in &self.files {
            if let Some(p) = p.to_str() {
                out += &format!("{}\t{}\t{}\t{}\t{p}\n", s.len, s.modified, s.read, s.tail);
            }
        }
        let tmp = dir.join("sources.tmp");
        fs::write(&tmp, out)?;
        fs::rename(tmp, dir.join(SOURCES))
    }

    /// Los archivos ya leídos que se llaman así, estén donde estén.
    fn by_name(&mut self, name: &std::ffi::OsStr) -> Option<&Vec<Source>> {
        let files = &self.files;
        let names = self.names.get_or_insert_with(|| {
            let mut m: FxHashMap<OsString, Vec<Source>> = FxHashMap::default();
            for (p, s) in files {
                if let Some(n) = p.file_name() {
                    m.entry(n.into()).or_default().push(*s);
                }
            }
            m
        });
        names.get(name)
    }
}
