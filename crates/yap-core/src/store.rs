//! Base de datos propia, en columnas.
//!
//! En disco son segmentos inmutables, uno por importación: `NNNNNN.seg` con las
//! columnas y `NNNNNN.raw` con el texto original comprimido. Un segmento solo
//! existe cuando su `.seg` tiene el nombre definitivo, y eso es lo último que se
//! escribe; un corte a mitad no deja datos a medias. Los segmentos pequeños del
//! final (los de la importación en directo, una mano o pocas cada uno) se juntan en
//! uno nuevo que dice a cuáles sustituye (ver `Merge`).
//!
//! En memoria se juntan todos los segmentos y las filas se ordenan por jugador: las
//! de cada uno quedan seguidas, y cualquier consulta recorre memoria contigua. Hay
//! dos zonas: la principal, grande, y detrás la de filas recientes, pequeña, también
//! ordenada por jugador. Añadir manos solo reordena la zona reciente; cuando crece
//! demasiado, se junta con la principal.
//!
//! Abrir es casi solo leer: cada segmento guarda sus filas ya ordenadas por jugador y con
//! los datos de la mano copiados, y cada columna se lee directamente en su sitio. El
//! primer segmento (casi siempre el grande) es la zona principal tal cual.
//!
//! Guardar manos va en tres pasos para que las consultas no esperen a la parte lenta:
//! `Db::stage` (leyendo la base), `Staged::write` (sin tocarla: comprime y escribe
//! los archivos) y `Db::commit` (el único que la cambia, y es rápido).

use bytemuck::{Pod, Zeroable};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

mod old;

/// Subir al cambiar las columnas o el significado de algún bit. Si solo cambia cómo se
/// guardan, se puede convertir al abrir (ver `old`) en vez de reimportar.
pub const FORMAT: u32 = 5;
const MAGIC: [u8; 4] = *b"YAPS";
const HEADER: usize = 16;
const RAW_BLOCK: usize = 256 * 1024;
/// Filas recientes a partir de las cuales se juntan con las principales.
const RECENT_MAX: usize = 1 << 17;
/// Segmentos con menos manos que esto se juntan con sus vecinos.
const SMALL: u32 = 16_384;
/// Cuántos segmentos pequeños de tamaño parecido se juntan de una vez.
const MERGE_FAN: usize = 4;

pub const KIND_TOURNEY: u8 = 1;
pub const KIND_SNAP: u8 = 2;
pub const KIND_SHOWDOWN: u8 = 4;
pub const KIND_TWO_RUNOUTS: u8 = 8;
/// Hubo all-in con cartas por salir y se sabe su EV (ver `ev`).
pub const KIND_ALL_IN: u8 = 16;
/// Solo en `Rows::kind`, en memoria: la fila tiene algún bit en la mitad alta de las
/// máscaras (`opps_hi`, `acts_hi`). Así las consultas no leen esa mitad en las demás.
pub const KIND_HIGH_STATS: u8 = 128;
pub const NO_HERO: u32 = u32::MAX;

/// Datos de una mano que no dependen del jugador.
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
#[repr(C)]
pub struct HandRow {
    pub game_no: u64,
    /// Segundos desde 1970 en la hora local que escribe la sala.
    pub time: u32,
    /// Importes en céntimos (cash) o fichas (torneo).
    pub bb: u32,
    pub sb: u32,
    pub rake: u32,
    /// Dónde está el texto original: bloque comprimido, desplazamiento y longitud.
    pub raw_block: u32,
    pub raw_off: u32,
    pub raw_len: u32,
    /// Id del usuario, o `NO_HERO`.
    pub hero: u32,
    pub board: [u8; 5],
    pub site: u8,
    pub kind: u8,
    pub players: u8,
    pub max_seats: u8,
    pub street: u8,
    pub pad: [u8; 6],
}

/// Una fila por jugador y mano, en columnas. Ver `analyze::PlayerRow`.
#[derive(Default, Clone)]
pub struct Rows {
    pub player: Vec<u32>,
    pub hand: Vec<u32>,
    pub net: Vec<i32>,
    /// Ganancia esperada: como `net`, pero con los all-in repartidos por equity.
    pub ev: Vec<i32>,
    pub stack: Vec<u32>,
    /// Máscaras de `stats` (tuvo la ocasión / lo hizo), partidas en dos mitades de 64
    /// bits: contar bits de 128 en 128 costaba casi el doble (2026-12-17), y la mitad
    /// alta solo la usan un 5 % de las filas. En disco van enteras. Ver `Rows::opps`.
    pub opps_lo: Vec<u64>,
    pub opps_hi: Vec<u64>,
    pub acts_lo: Vec<u64>,
    pub acts_hi: Vec<u64>,
    pub aggr: Vec<u32>,
    pub position: Vec<u8>,
    /// Posición de quien abrió (ver `analyze::PlayerRow::opener`).
    pub opener: Vec<u8>,
    pub hole: Vec<[u8; 2]>,
    // Copia de datos de la mano, para filtrar sin ir a buscarla (`Rows::derive`).
    pub time: Vec<u32>,
    pub bb: Vec<u32>,
    pub kind: Vec<u8>,
    pub players: Vec<u8>,
    // Solo en memoria: salen de otras columnas (`Rows::milli`).
    pub milli_bb: Vec<i32>,
    pub ev_milli_bb: Vec<i32>,
}

/// Llama a `$f(columna…, argumentos…)` con cada columna que va a disco, en el orden en que
/// van. Con varias `Rows`, la misma columna de cada una.
macro_rules! on_disk {
    ($f:ident, [$($r:expr),+] $(, $a:expr)*) => {
        on_disk!(@ $f, [$($r),+], [$($a),*], player hand net ev stack opps_lo opps_hi
            acts_lo acts_hi aggr position opener hole time bb kind players)
    };
    (@ $f:ident, $r:tt, $a:tt, $($c:ident)+) => { $(on_disk!(# $f, $c, $r, $a);)+ };
    (# $f:ident, $c:ident, [$($r:expr),+], [$($a:expr),*]) => { $f($(&mut $r.$c,)+ $($a),*) };
}

/// Cuántas son.
const ROW_COLUMNS: usize = 17;

impl Rows {
    pub fn len(&self) -> usize {
        self.player.len()
    }

    pub fn is_empty(&self) -> bool {
        self.player.is_empty()
    }

    /// Máscara de lo que tuvo ocasión de hacer en la fila `i`, entera.
    #[inline]
    pub fn opps(&self, i: usize) -> u128 {
        (self.opps_hi[i] as u128) << 64 | self.opps_lo[i] as u128
    }

    /// Máscara de lo que hizo en la fila `i`, entera.
    #[inline]
    pub fn acts(&self, i: usize) -> u128 {
        (self.acts_hi[i] as u128) << 64 | self.acts_lo[i] as u128
    }

    pub fn push_masks(&mut self, opps: u128, acts: u128) {
        self.opps_lo.push(opps as u64);
        self.opps_hi.push((opps >> 64) as u64);
        self.acts_lo.push(acts as u64);
        self.acts_hi.push((acts >> 64) as u64);
    }

    pub fn reserve_masks(&mut self, n: usize) {
        self.opps_lo.reserve_exact(n);
        self.opps_hi.reserve_exact(n);
        self.acts_lo.reserve_exact(n);
        self.acts_hi.reserve_exact(n);
    }

    /// Rellena las columnas que copian datos de la mano. `hands` son las manos a las que
    /// apunta `hand`.
    fn derive(&mut self, hands: &[HandRow]) {
        let n = self.len();
        // Todas de una pasada: cada fila va a buscar su mano una sola vez.
        let (mut time, mut bb) = (vec![0u32; n], vec![0u32; n]);
        let (mut players, mut kind) = (vec![0u8; n], vec![0u8; n]);
        let r = &*self;
        (time.par_iter_mut(), bb.par_iter_mut(), players.par_iter_mut(), kind.par_iter_mut())
            .into_par_iter()
            .with_min_len(1 << 12)
            .enumerate()
            .for_each(|(i, (t, b, p, kd))| {
                let h = &hands[r.hand[i] as usize];
                *t = h.time;
                *b = h.bb;
                *p = h.players;
                let high = r.opps_hi[i] | r.acts_hi[i] != 0;
                *kd = h.kind | if high { KIND_HIGH_STATS } else { 0 };
            });
        (self.time, self.bb, self.players, self.kind) = (time, bb, players, kind);
    }

    /// Ganancia y EV en milésimas de ciega, de la fila `from` en adelante; las de antes ya
    /// están.
    fn milli(&mut self, from: usize) {
        fn fill(out: &mut Vec<i32>, from: usize, value: &[i32], bb: &[u32]) {
            out.resize(value.len(), 0);
            let pairs = value[from..].par_iter().zip(&bb[from..]);
            out[from..].par_iter_mut().zip(pairs).with_min_len(1 << 14).for_each(
                |(o, (&v, &b))| {
                    *o = (v as i64 * 1000 / b.max(1) as i64) as i32;
                },
            );
        }
        fill(&mut self.milli_bb, from, &self.net, &self.bb);
        fill(&mut self.ev_milli_bb, from, &self.ev, &self.bb);
    }

    /// Deja un lote como va en disco: con los datos de la mano y por jugador.
    fn arrange(&mut self, hands: &[HandRow]) {
        self.derive(hands);
        let players = self.player.iter().max().map_or(0, |&p| p as usize + 1);
        self.sort(0, players, hands);
    }

    /// Ordena las filas `from..` por jugador y, dentro de cada uno, por fecha. Devuelve
    /// dónde empiezan las de cada jugador (posiciones absolutas, una más al final).
    fn sort(&mut self, from: usize, players: usize, hands: &[HandRow]) -> Vec<u32> {
        let mut index = vec![0u32; players + 1];
        for &p in &self.player[from..] {
            index[p as usize + 1] += 1;
        }
        index[0] = from as u32;
        for i in 1..index.len() {
            index[i] += index[i - 1];
        }
        let mut next = index.clone();
        let mut order = vec![0u32; self.len() - from];
        for (row, &p) in self.player.iter().enumerate().skip(from) {
            let slot = &mut next[p as usize];
            order[*slot as usize - from] = row as u32;
            *slot += 1;
        }
        // Cada lote viene por fechas, pero dos lotes pueden solaparse. Ordenar tramos
        // que ya están ordenados es casi gratis.
        let mut parts = Vec::with_capacity(players);
        let mut rest = &mut order[..];
        for w in index.windows(2) {
            let (part, tail) = rest.split_at_mut((w[1] - w[0]) as usize);
            if part.len() > 1 {
                parts.push(part);
            }
            rest = tail;
        }
        // Por fecha (ya copiada en la fila) y, si coincide, por número de mano.
        let (time, hand) = (&self.time, &self.hand);
        parts.into_par_iter().for_each(|p| {
            p.sort_by(|&a, &b| {
                let (a, b) = (a as usize, b as usize);
                let no = |i: usize| hands[hand[i] as usize].game_no;
                time[a].cmp(&time[b]).then_with(|| no(a).cmp(&no(b)))
            })
        });
        self.permute_tail(from, &order);
        index
    }

    /// Pone las filas `from..` en el orden de `order` (índices absolutos, todos `>= from`).
    /// Las columnas vacías se saltan: un lote que va a disco no lleva las de solo memoria.
    fn permute_tail(&mut self, from: usize, order: &[u32]) {
        fn tail<T: Copy + Send + Sync>(col: &mut Vec<T>, from: usize, order: &[u32]) {
            if col.is_empty() {
                return;
            }
            let sorted: Vec<T> =
                order.par_iter().with_min_len(1 << 14).map(|&i| col[i as usize]).collect();
            if from == 0 {
                *col = sorted; // sin copiarla otra vez
            } else {
                col[from..].copy_from_slice(&sorted);
            }
        }
        on_disk!(tail, [self], from, order);
        tail(&mut self.milli_bb, from, order);
        tail(&mut self.ev_milli_bb, from, order);
    }
}

/// El mismo nick en dos salas son dos personas.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct PlayerKey {
    pub site: u8,
    pub name: String,
}

#[derive(Default)]
pub struct Db {
    pub dir: PathBuf,
    pub hands: Vec<HandRow>,
    pub rows: Rows,
    pub players: Vec<PlayerKey>,
    pub player_ids: FxHashMap<PlayerKey, u32>,
    /// Solo hace falta para importar: se hace la primera vez que se pide (`Db::seen`).
    seen: OnceLock<FxHashSet<(u8, u64)>>,
    /// Sube cada vez que entran manos: lo calculado con una versión anterior ya no vale
    /// (y los números de fila pueden haber cambiado).
    pub version: u64,
    /// Filas de la zona principal: `0..main`. Las del jugador `p` son `index[p]..index[p + 1]`.
    main: usize,
    index: Vec<u32>,
    /// Lo mismo en la zona reciente, `main..`, con posiciones absolutas.
    recent: Vec<u32>,
    segments: Vec<Segment>,
    next_segment: u32,
}

struct Segment {
    id: u32,
    first_hand: u32,
    /// Inicio de cada bloque comprimido en el `.raw`, más el final.
    blocks: Vec<u64>,
}

/// Un lote de manos listo para guardar, con ids de jugador ya globales.
#[derive(Default)]
pub struct Batch {
    pub hands: Vec<HandRow>,
    pub rows: Rows,
    pub raw: Vec<u8>,
}

/// Manos nuevas cuyos jugadores aún van por nombre: `rows.player` es una posición en
/// `names`, y `hero_row` la fila del usuario en cada mano (`NO_HERO` si no está).
#[derive(Default)]
pub struct NewHands {
    pub hands: Vec<HandRow>,
    pub hero_row: Vec<u32>,
    pub rows: Rows,
    pub names: Vec<PlayerKey>,
    pub raw: Vec<u8>,
}

/// Un lote con los jugadores ya resueltos, preparado para escribirse (`Db::stage`).
pub struct Staged {
    id: u32,
    known: usize,
    added: Vec<PlayerKey>,
    batch: Batch,
    blocks: Vec<u64>,
    dir: PathBuf,
}

fn bad(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

fn seg_path(dir: &Path, id: u32, ext: &str) -> PathBuf {
    dir.join(format!("{id:06}.{ext}"))
}

/// Lo que se sabe de un `.seg` sin leer sus columnas grandes.
struct Head {
    id: u32,
    path: PathBuf,
    /// El archivo entero, si es pequeño: ir a buscar cada columna costaría más.
    whole: Option<Vec<u8>>,
    /// Jugadores que había antes de este segmento.
    known: usize,
    crc: u32,
    /// Dónde está cada columna en el archivo y cuánto ocupa.
    spans: [(u64, usize); COLUMNS],
    blocks: Vec<u64>,
    names: Vec<PlayerKey>,
    /// Primer segmento que este sustituye (ver `Merge`); si no sustituye a ninguno, el suyo.
    covers: u32,
}

/// Las columnas de un `.seg`, en orden: las manos, las de `Rows` y estas tres.
const COLUMNS: usize = ROW_COLUMNS + 4;
const BLOCKS: usize = ROW_COLUMNS + 1;
const NAMES: usize = ROW_COLUMNS + 2;
const COVERS: usize = ROW_COLUMNS + 3;

/// Lo que se lee de una vez. En trozos a la vez: desde la caché de Windows una sola
/// lectura va a unos 2,5 GB/s.
const PIECE: usize = 4 << 20;

impl Head {
    fn open(dir: &Path, id: u32) -> io::Result<Head> {
        let path = seg_path(dir, id, "seg");
        let size = fs::metadata(&path)?.len();
        let whole = (size <= PIECE as u64).then(|| fs::read(&path)).transpose()?;
        let mut h = Head {
            id,
            path,
            whole,
            known: 0,
            crc: 0,
            spans: [(0, 0); COLUMNS],
            blocks: Vec::new(),
            names: Vec::new(),
            covers: id,
        };
        let mut head = [0u8; HEADER];
        h.read(0, &mut head)?;
        let word = |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
        if head[..4] != MAGIC {
            return Err(bad("no es un segmento de YAPTracker"));
        }
        if word(4) != FORMAT {
            return Err(bad(format!(
                "tiene el formato {} y este programa usa el {FORMAT}; hay que reimportar",
                word(4)
            )));
        }
        (h.crc, h.known) = (word(8), word(12) as usize);
        let mut at = HEADER as u64;
        for k in 0..COLUMNS {
            let mut len = [0u8; 8];
            h.read(at, &mut len)?;
            let len = u64::from_le_bytes(len);
            at += 8;
            if len > size.saturating_sub(at) {
                return Err(bad("archivo cortado"));
            }
            h.spans[k] = (at, len as usize);
            at += len;
        }
        if at != size {
            return Err(bad("sobran datos"));
        }
        h.blocks = bytemuck::allocation::pod_collect_to_vec(&h.column(BLOCKS)?);
        h.names = read_names(&h.column(NAMES)?)?;
        h.covers = match h.column(COVERS)?[..] {
            [a, b, c, d] => u32::from_le_bytes([a, b, c, d]),
            _ => return Err(bad("columna desconocida")),
        };
        if h.covers > id {
            return Err(bad("sustituye a segmentos posteriores"));
        }
        Ok(h)
    }

    /// Lee `to` desde el punto `at` del archivo. Lo abre cada vez: con un archivo abierto
    /// para todos, Windows hace las lecturas de una en una.
    fn read(&self, at: u64, to: &mut [u8]) -> io::Result<()> {
        if let Some(whole) = &self.whole {
            let part = whole.get(at as usize..at as usize + to.len());
            to.copy_from_slice(part.ok_or_else(|| bad("archivo cortado"))?);
            return Ok(());
        }
        let file = File::open(&self.path)?;
        let mut done = 0;
        while done < to.len() {
            match read_at(&file, &mut to[done..], at + done as u64)? {
                0 => return Err(bad("archivo cortado")),
                n => done += n,
            }
        }
        Ok(())
    }

    fn column(&self, k: usize) -> io::Result<Vec<u8>> {
        let (at, len) = self.spans[k];
        let mut bytes = vec![0; len];
        self.read(at, &mut bytes)?;
        Ok(bytes)
    }

    fn hands(&self) -> usize {
        self.spans[0].1 / size_of::<HandRow>()
    }

    fn rows(&self) -> usize {
        self.spans[1].1 / size_of::<u32>()
    }
}

fn read_names(mut bytes: &[u8]) -> io::Result<Vec<PlayerKey>> {
    let mut names = Vec::new();
    while let [site, a, b, tail @ ..] = bytes {
        let (name, tail) = tail
            .split_at_checked(u16::from_le_bytes([*a, *b]) as usize)
            .ok_or_else(|| bad("nombres cortados"))?;
        names.push(PlayerKey { site: *site, name: String::from_utf8_lossy(name).into() });
        bytes = tail;
    }
    Ok(names)
}

/// Un trozo de una columna de un segmento: de cuál, en qué punto del archivo y dónde va.
struct Piece<'a> {
    seg: usize,
    column: usize,
    at: u64,
    to: &'a mut [u8],
}

/// Lee las manos y las filas de varios segmentos seguidos, cada columna directamente en su
/// sitio y en todos los núcleos, y comprueba sus sumas. Las manos de cada fila quedan
/// contadas desde la primera de todas. Faltan las columnas de `Rows::milli`. `spare` es el
/// sitio que se deja para más filas.
fn load(heads: &[Head], spare: usize) -> io::Result<(Vec<HandRow>, Rows)> {
    /// Hace sitio a una columna entera (la memoria a cero no cuesta nada hasta que se
    /// escribe) y reparte su lectura. `count`: cuántos elementos tiene en cada segmento.
    fn plan<'a, T: Pod>(
        col: &'a mut Vec<T>,
        heads: &[Head],
        count: fn(&Head) -> usize,
        spare: usize,
        column: usize,
        out: &mut Vec<Piece<'a>>,
    ) -> io::Result<()> {
        let total: usize = heads.iter().map(count).sum();
        *col = bytemuck::allocation::zeroed_vec(total + spare);
        col.truncate(total);
        let mut rest: &mut [u8] = bytemuck::cast_slice_mut(&mut col[..]);
        for (seg, h) in heads.iter().enumerate() {
            let (at, len) = h.spans[column];
            if len != count(h) * size_of::<T>() {
                return Err(bad(format!("segmento {:06}.seg: columnas desiguales", h.id)));
            }
            let (mine, tail) = rest.split_at_mut(len);
            rest = tail;
            out.extend(mine.chunks_mut(PIECE).enumerate().map(|(i, to)| {
                let at = at + (i * PIECE) as u64;
                Piece { seg, column, at, to }
            }));
        }
        Ok(())
    }
    /// Lo mismo con la siguiente columna de `Rows`.
    fn plan_rows<'a, T: Pod>(
        col: &'a mut Vec<T>,
        heads: &[Head],
        spare: usize,
        out: &mut Vec<Piece<'a>>,
        (column, result): (&mut usize, &mut io::Result<()>),
    ) {
        *column += 1;
        if result.is_ok() {
            *result = plan(col, heads, Head::rows, spare, *column, out);
        }
    }
    let (mut hands, mut rows) = (Vec::new(), Rows::default());
    let (mut pieces, mut column, mut result) = (Vec::new(), 0, Ok(()));
    plan(&mut hands, heads, Head::hands, 0, 0, &mut pieces)?;
    on_disk!(plan_rows, [rows], heads, spare, &mut pieces, (&mut column, &mut result));
    result?;
    let sums: Vec<(usize, usize, crc32fast::Hasher)> = pieces
        .into_par_iter()
        .with_max_len(1)
        .map(|p| {
            heads[p.seg].read(p.at, p.to)?;
            // Recién leído está en la caché del núcleo: sumarlo aquí sale casi gratis.
            let mut sum = crc32fast::Hasher::new();
            sum.update(p.to);
            Ok((p.seg, p.column, sum))
        })
        .collect::<io::Result<_>>()?;
    let (mut h0, mut r0) = (0, 0);
    for (seg, h) in heads.iter().enumerate() {
        let mut all = crc32fast::Hasher::new();
        for (k, &(_, len)) in h.spans.iter().enumerate() {
            all.update(&(len as u64).to_le_bytes());
            if k >= BLOCKS {
                all.update(&h.column(k)?);
            }
            for (_, _, sum) in sums.iter().filter(|s| (s.0, s.1) == (seg, k)) {
                all.combine(sum);
            }
        }
        if all.finalize() != h.crc {
            let what = "datos dañados (suma de verificación incorrecta)";
            return Err(bad(format!("segmento {:06}.seg: {what}", h.id)));
        }
        if h0 > 0 {
            let mine = &mut rows.hand[r0..r0 + h.rows()];
            mine.par_iter_mut().with_min_len(1 << 14).for_each(|x| *x += h0 as u32);
        }
        (h0, r0) = (h0 + h.hands(), r0 + h.rows());
    }
    Ok((hands, rows))
}

#[cfg(windows)]
fn read_at(file: &fs::File, buf: &mut [u8], at: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buf, at)
}

#[cfg(not(windows))]
fn read_at(file: &fs::File, buf: &mut [u8], at: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buf, at)
}

/// La suma de verificación de varios trozos seguidos, repartida entre los núcleos.
fn crc(parts: &[&[u8]]) -> u32 {
    let mut all = crc32fast::Hasher::new();
    for bytes in parts {
        let sums: Vec<crc32fast::Hasher> = bytes
            .par_chunks(PIECE)
            .map(|p| {
                let mut h = crc32fast::Hasher::new();
                h.update(p);
                h
            })
            .collect();
        sums.iter().for_each(|h| all.combine(h));
    }
    all.finalize()
}

/// Escribe el `.raw` y después el `.seg`; devuelve los bloques del `.raw`. Deja las filas
/// del lote como van en disco (`Rows::arrange`).
fn write_segment(
    dir: &Path,
    id: u32,
    known: usize,
    batch: &mut Batch,
    names: &[PlayerKey],
    covers: u32,
) -> io::Result<Vec<u64>> {
    if seg_path(dir, id, "seg").exists() {
        return Err(bad("otro programa ha importado a la vez; ciérralo y vuelve a abrir este"));
    }
    let packed: Vec<Vec<u8>> = batch
        .raw
        .par_chunks(RAW_BLOCK)
        // Nivel 1: comprime 10 veces más rápido que el 6 y ocupa un 25 % más (2026-12-16).
        .map(|c| zstd::bulk::compress(c, 1))
        .collect::<io::Result<_>>()?;
    let (mut blocks, mut at) = (vec![0u64], 0);
    let mut f = File::create(seg_path(dir, id, "raw"))?;
    for b in &packed {
        f.write_all(b)?;
        at += b.len() as u64;
        blocks.push(at);
    }
    f.sync_all()?;
    batch.rows.arrange(&batch.hands);
    write_columns(dir, id, known, &batch.hands, &mut batch.rows, &blocks, names, covers)?;
    Ok(blocks)
}

/// Escribe un `.seg` con filas ya ordenadas. Si había otro con ese número, lo sustituye al
/// final y de golpe.
#[allow(clippy::too_many_arguments)]
fn write_columns(
    dir: &Path,
    id: u32,
    known: usize,
    hands: &[HandRow],
    rows: &mut Rows,
    blocks: &[u64],
    names: &[PlayerKey],
    covers: u32,
) -> io::Result<()> {
    let mut name_bytes = Vec::new();
    for p in names {
        name_bytes.push(p.site);
        name_bytes.extend((p.name.len() as u16).to_le_bytes());
        name_bytes.extend(p.name.as_bytes());
    }
    fn add<'a, T: Pod>(col: &'a mut [T], out: &mut Vec<&'a [u8]>) {
        out.push(bytemuck::cast_slice(col));
    }
    let covers = covers.to_le_bytes();
    let mut columns: Vec<&[u8]> = vec![bytemuck::cast_slice(hands)];
    on_disk!(add, [rows], &mut columns);
    columns.extend([bytemuck::cast_slice(blocks), &name_bytes[..], &covers[..]]);
    debug_assert_eq!(columns.len(), COLUMNS);
    let lens: Vec<[u8; 8]> = columns.iter().map(|c| (c.len() as u64).to_le_bytes()).collect();
    let parts: Vec<&[u8]> = lens.iter().zip(&columns).flat_map(|(l, c)| [&l[..], *c]).collect();
    let mut head = [0u8; HEADER];
    head[..4].copy_from_slice(&MAGIC);
    head[4..8].copy_from_slice(&FORMAT.to_le_bytes());
    head[8..12].copy_from_slice(&crc(&parts).to_le_bytes());
    head[12..16].copy_from_slice(&(known as u32).to_le_bytes());
    let tmp = seg_path(dir, id, "tmp");
    let mut f = io::BufWriter::new(File::create(&tmp)?);
    f.write_all(&head)?;
    for p in parts {
        f.write_all(p)?;
    }
    f.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    fs::rename(&tmp, seg_path(dir, id, "seg"))
}

/// Si los segmentos de `dir` son de un formato anterior (o posterior) al de este
/// programa, cuál. Así se sabe que hay que reimportar en vez de dar la base por dañada.
/// El que se sabe convertir (`old::FORMAT`) no cuenta: lo hace `Db::open`.
pub fn other_format(dir: &Path) -> Option<u32> {
    for e in fs::read_dir(dir).ok()?.flatten() {
        if e.path().extension().is_none_or(|x| x != "seg") {
            continue;
        }
        let mut head = [0u8; 8];
        let read = File::open(e.path()).and_then(|mut f| f.read_exact(&mut head));
        if read.is_ok() && head[..4] == MAGIC {
            let v = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
            if v != FORMAT && v != old::FORMAT {
                return Some(v);
            }
        }
    }
    None
}

impl Db {
    pub fn open(dir: &Path) -> io::Result<Db> {
        fs::create_dir_all(dir)?;
        let mut ids: Vec<u32> = fs::read_dir(dir)?
            .filter_map(|e| e.ok()?.file_name().to_str()?.strip_suffix(".seg")?.parse().ok())
            .collect();
        ids.sort_unstable();
        let named = |id: u32| move |e: io::Error| bad(format!("segmento {id:06}.seg: {e}"));
        // Los del formato anterior se convierten una vez, sin volver a importar.
        ids.iter().try_for_each(|&id| old::upgrade(dir, id).map_err(named(id)))?;
        let heads: Vec<io::Result<Head>> = ids.par_iter().map(|&id| Head::open(dir, id)).collect();
        // Los segmentos que otro ya junta sobran: quedaron de un corte a mitad.
        let gone: FxHashSet<u32> = heads.iter().flatten().flat_map(|h| h.covers..h.id).collect();
        let mut db = Db { dir: dir.into(), ..Default::default() };
        let (mut used, mut first_hand) = (Vec::new(), 0);
        // En orden: cada segmento trae solo los jugadores que aparecieron con él.
        for (id, h) in ids.into_iter().zip(heads) {
            if gone.contains(&id) {
                remove_segment(dir, id);
                continue;
            }
            let mut h = h.map_err(named(id))?;
            if h.known != db.players.len() {
                return Err(bad(format!("segmento {id:06}.seg: falta un segmento anterior")));
            }
            for p in std::mem::take(&mut h.names) {
                db.add_player(p);
            }
            db.segments.push(Segment { id, first_hand, blocks: std::mem::take(&mut h.blocks) });
            first_hand += h.hands() as u32;
            db.next_segment = id + 1;
            used.push(h);
        }
        // Con sitio para las manos que entren jugando: crecer copiaría la columna entera.
        (db.hands, db.rows) = load(&used, RECENT_MAX)?;
        db.rows.milli(0);
        let players = db.players.len();
        let main = used.first().map_or(0, Head::rows);
        let (zone, all) = (&db.rows.player[..main], &db.rows.player);
        if all.par_iter().any(|&p| p as usize >= players)
            || db.rows.hand.par_iter().any(|&h| h as usize >= db.hands.len())
            || zone.par_windows(2).any(|w| w[0] > w[1])
        {
            return Err(bad("las filas no cuadran con los jugadores o las manos"));
        }
        if all.len() - main <= RECENT_MAX {
            // El primer segmento ya está como tiene que estar.
            let start = |p: usize| zone.partition_point(|&x| (x as usize) < p) as u32;
            db.index = (0..=players).into_par_iter().map(start).collect();
            db.main = main;
            db.sort_recent();
        } else {
            db.sort_all();
        }
        Ok(db)
    }

    /// Manos que ya están, por sala y número.
    pub fn seen(&self) -> &FxHashSet<(u8, u64)> {
        self.seen.get_or_init(|| self.hands.iter().map(|h| (h.site, h.game_no)).collect())
    }

    fn add_player(&mut self, key: PlayerKey) -> u32 {
        let id = self.players.len() as u32;
        self.players.push(key.clone());
        self.player_ids.insert(key, id);
        id
    }

    /// Id de un jugador, creándolo si es nuevo.
    pub fn player_id(&mut self, site: u8, name: &str) -> u32 {
        let key = PlayerKey { site, name: name.into() };
        match self.player_ids.get(&key) {
            Some(&id) => id,
            None => self.add_player(key),
        }
    }

    /// Filas de un jugador en sus dos tramos (principal y reciente). Cada tramo va de la
    /// más antigua a la más reciente, y casi siempre el segundo es posterior al primero:
    /// si hace falta el orden exacto, ver `in_order`.
    pub fn rows_of(&self, player: u32) -> [Range<usize>; 2] {
        let p = player as usize;
        let main = match self.index.get(p..p + 2) {
            Some(w) => w[0] as usize..w[1] as usize,
            None => self.main..self.main,
        };
        let recent = match self.recent.get(p..p + 2) {
            Some(w) => w[0] as usize..w[1] as usize,
            None => self.rows.len()..self.rows.len(),
        };
        [main, recent]
    }

    /// Cuántas filas tiene un jugador.
    pub fn count_of(&self, player: u32) -> usize {
        self.rows_of(player).iter().map(|r| r.len()).sum()
    }

    /// Si el tramo reciente de un jugador va entero después del principal.
    pub fn in_order(&self, player: u32) -> bool {
        let [main, recent] = self.rows_of(player);
        main.is_empty() || recent.is_empty() || self.when(main.end - 1) <= self.when(recent.start)
    }

    fn when(&self, row: usize) -> (u32, u64) {
        let h = &self.hands[self.rows.hand[row] as usize];
        (h.time, h.game_no)
    }

    /// Los jugadores que son el propio usuario: a quienes la sala enseña las cartas.
    pub fn heroes(&self) -> Vec<u32> {
        let mut found = vec![false; self.players.len()];
        for h in self.hands.iter().filter(|h| h.hero != NO_HERO) {
            found[h.hero as usize] = true;
        }
        (0..found.len() as u32).filter(|&p| found[p as usize]).collect()
    }

    /// Junta las dos zonas en la principal.
    fn sort_all(&mut self) {
        self.index = self.rows.sort(0, self.players.len(), &self.hands);
        self.main = self.rows.len();
        self.recent = Vec::new();
    }

    /// Junta las dos zonas si la reciente ha crecido mucho; si no, solo la reordena.
    fn sort_recent(&mut self) {
        if self.rows.len() - self.main > RECENT_MAX {
            self.sort_all();
        } else {
            self.recent = self.rows.sort(self.main, self.players.len(), &self.hands);
        }
    }

    /// Prepara unas manos para guardarlas: da id a sus jugadores, sin cambiar la base.
    /// Entre esto y `commit` no puede entrar nada más.
    pub fn stage(&self, new: NewHands) -> Staged {
        let known = self.players.len();
        let mut added = Vec::new();
        let ids: Vec<u32> = new
            .names
            .into_iter()
            .map(|key| match self.player_ids.get(&key) {
                Some(&id) => id,
                None => {
                    added.push(key);
                    (known + added.len() - 1) as u32
                }
            })
            .collect();
        let mut batch = Batch { hands: new.hands, rows: new.rows, raw: new.raw };
        for p in &mut batch.rows.player {
            *p = ids[*p as usize];
        }
        for (h, &r) in batch.hands.iter_mut().zip(&new.hero_row) {
            h.hero = if r == NO_HERO { NO_HERO } else { batch.rows.player[r as usize] };
        }
        Staged {
            id: self.next_segment,
            known,
            added,
            batch,
            blocks: Vec::new(),
            dir: self.dir.clone(),
        }
    }

    /// Añade a la memoria un lote ya escrito. Es lo único que cambia la base, y es rápido.
    pub fn commit(&mut self, s: Staged) -> io::Result<()> {
        if s.blocks.is_empty() && !s.batch.hands.is_empty() {
            return Err(bad("el lote no se ha escrito"));
        }
        if s.known != self.players.len() || s.id != self.next_segment {
            return Err(bad("la base ha cambiado mientras se guardaba el lote"));
        }
        if s.batch.hands.is_empty() {
            return Ok(());
        }
        for p in s.added {
            self.add_player(p);
        }
        let from = self.rows.len();
        self.add_segment(s.id, s.batch.hands, s.batch.rows, s.blocks);
        self.rows.milli(from);
        self.sort_recent();
        self.version += 1;
        Ok(())
    }

    /// Guarda un lote en un solo paso. Para quien no comparte la base.
    pub fn append(&mut self, new: NewHands) -> io::Result<()> {
        let mut s = self.stage(new);
        s.write()?;
        self.commit(s)?;
        while let Some(m) = self.plan_merge() {
            let built = m.build()?;
            self.commit_merge(&built)?;
            built.clean();
        }
        Ok(())
    }

    /// Añade las filas y manos de un lote ya escrito. Faltan las columnas de `Rows::milli`.
    fn add_segment(&mut self, id: u32, mut hands: Vec<HandRow>, mut rows: Rows, blocks: Vec<u64>) {
        let h0 = self.hands.len() as u32;
        if let Some(seen) = self.seen.get_mut() {
            seen.extend(hands.iter().map(|h| (h.site, h.game_no)));
        }
        if h0 > 0 {
            rows.hand.iter_mut().for_each(|h| *h += h0);
        }
        self.hands.append(&mut hands);
        // Las columnas que van a disco, detrás de las que ya hay.
        fn add<T>(to: &mut Vec<T>, from: &mut Vec<T>) {
            to.append(from);
        }
        on_disk!(add, [self.rows, rows]);
        self.segments.push(Segment { id, first_hand: h0, blocks });
        self.next_segment = self.next_segment.max(id + 1);
    }

    /// Cuántas manos tiene el segmento `i`.
    fn segment_hands(&self, i: usize) -> u32 {
        let end = self.segments.get(i + 1).map_or(self.hands.len() as u32, |s| s.first_hand);
        end - self.segments[i].first_hand
    }

    /// Segmentos pequeños del final que conviene juntar, si los hay. Se juntan de
    /// `MERGE_FAN` en `MERGE_FAN` los de tamaño parecido (mismo nivel en base 4): así
    /// cada mano se reescribe pocas veces y nunca hay muchos segmentos.
    pub fn plan_merge(&self) -> Option<Merge> {
        let level = |n: u32| n.max(1).ilog2() / 2;
        let last = self.segments.len().checked_sub(1)?;
        let top = level(self.segment_hands(last));
        let mut first = last;
        while first > 0 {
            let n = self.segment_hands(first - 1);
            if n >= SMALL || level(n) != top {
                break;
            }
            first -= 1;
        }
        let run = &self.segments[first..];
        if run.len() < MERGE_FAN || self.segment_hands(last) >= SMALL {
            return None;
        }
        Some(Merge {
            id: self.next_segment,
            parts: run.iter().map(|s| s.id).collect(),
            dir: self.dir.clone(),
        })
    }

    /// Pasa a usar el segmento que junta otros. Después hay que llamar a `Merged::clean`.
    pub fn commit_merge(&mut self, m: &Merged) -> io::Result<()> {
        let from = self.segments.len().saturating_sub(m.parts.len());
        let ids: Vec<u32> = self.segments[from..].iter().map(|s| s.id).collect();
        if ids != m.parts || self.next_segment != m.id {
            return Err(bad("la base ha cambiado mientras se juntaban segmentos"));
        }
        let first = self.segments[from].first_hand as usize;
        for (h, &(block, off)) in self.hands[first..].iter_mut().zip(&m.raw_pos) {
            (h.raw_block, h.raw_off) = (block, off);
        }
        self.segments.truncate(from);
        let blocks = m.blocks.clone();
        self.segments.push(Segment { id: m.id, first_hand: first as u32, blocks });
        self.next_segment = m.id + 1;
        Ok(())
    }

    /// Texto original de una mano.
    pub fn raw_text(&self, hand: u32) -> io::Result<String> {
        let h = self.hands.get(hand as usize).ok_or_else(|| bad("no existe esa mano"))?;
        let s = self.segments.partition_point(|s| s.first_hand <= hand) - 1;
        let seg = &self.segments[s];
        let text =
            read_raw(&self.dir, seg.id, &seg.blocks, h.raw_block as usize, h.raw_off, h.raw_len)?;
        Ok(String::from_utf8_lossy(&text).into_owned())
    }

    /// Bloque y desplazamiento de un punto del texto sin comprimir de un lote.
    pub(crate) fn raw_pos(at: usize) -> (u32, u32) {
        ((at / RAW_BLOCK) as u32, (at % RAW_BLOCK) as u32)
    }
}

/// Un trozo del texto sin comprimir de un segmento.
fn read_raw(
    dir: &Path,
    id: u32,
    blocks: &[u64],
    block: usize,
    off: u32,
    len: u32,
) -> io::Result<Vec<u8>> {
    let mut f = File::open(seg_path(dir, id, "raw"))?;
    let (start, end) = (off as usize, (off + len) as usize);
    let (mut text, mut b) = (Vec::new(), block);
    // Una mano puede empezar en un bloque y acabar en el siguiente.
    while text.len() < end {
        let range = blocks.get(b..b + 2).ok_or_else(|| bad("bloque inexistente"))?;
        let mut packed = vec![0; (range[1] - range[0]) as usize];
        f.seek(SeekFrom::Start(range[0]))?;
        f.read_exact(&mut packed)?;
        text.extend(zstd::bulk::decompress(&packed, RAW_BLOCK)?);
        b += 1;
    }
    text.truncate(end);
    text.drain(..start);
    Ok(text)
}

fn remove_segment(dir: &Path, id: u32) {
    // Si no se puede borrar ahora, se reintenta al abrir la próxima vez.
    let _ = fs::remove_file(seg_path(dir, id, "seg"));
    let _ = fs::remove_file(seg_path(dir, id, "raw"));
}

impl Staged {
    /// Comprime y escribe el segmento. No toca la base: puede ir sin cerrojo.
    pub fn write(&mut self) -> io::Result<()> {
        if !self.batch.hands.is_empty() {
            let names = &self.added;
            self.blocks =
                write_segment(&self.dir, self.id, self.known, &mut self.batch, names, self.id)?;
        }
        Ok(())
    }

    pub fn hands(&self) -> usize {
        self.batch.hands.len()
    }
}

/// Segmentos que se van a juntar en uno nuevo (`Db::plan_merge`).
pub struct Merge {
    id: u32,
    parts: Vec<u32>,
    dir: PathBuf,
}

/// El segmento nuevo ya escrito, con dónde queda el texto de cada mano.
pub struct Merged {
    id: u32,
    parts: Vec<u32>,
    raw_pos: Vec<(u32, u32)>,
    blocks: Vec<u64>,
    dir: PathBuf,
}

impl Merge {
    /// Lee los segmentos y escribe el que los junta. No toca la base.
    pub fn build(&self) -> io::Result<Merged> {
        let parts = self.parts.iter().map(|&id| Head::open(&self.dir, id));
        let heads = parts.collect::<io::Result<Vec<Head>>>()?;
        let (hands, rows) = load(&heads, 0)?;
        let mut out = Batch { hands, rows, raw: Vec::new() };
        let known = heads.first().map_or(0, |h| h.known);
        let (mut names, mut from) = (Vec::new(), 0);
        for h in heads {
            let base = out.raw.len();
            out.raw.extend(whole_raw(&self.dir, h.id, &h.blocks)?);
            let to = from + h.hands();
            for h in &mut out.hands[from..to] {
                let at = base + h.raw_block as usize * RAW_BLOCK + h.raw_off as usize;
                (h.raw_block, h.raw_off) = Db::raw_pos(at);
            }
            from = to;
            names.extend(h.names);
        }
        let covers = self.parts.first().copied().unwrap_or(self.id);
        let blocks = write_segment(&self.dir, self.id, known, &mut out, &names, covers)?;
        Ok(Merged {
            id: self.id,
            parts: self.parts.clone(),
            raw_pos: out.hands.iter().map(|h| (h.raw_block, h.raw_off)).collect(),
            blocks,
            dir: self.dir.clone(),
        })
    }
}

/// Todo el texto sin comprimir de un segmento.
fn whole_raw(dir: &Path, id: u32, blocks: &[u64]) -> io::Result<Vec<u8>> {
    let packed = fs::read(seg_path(dir, id, "raw"))?;
    let mut text = Vec::new();
    for w in blocks.windows(2) {
        let part =
            packed.get(w[0] as usize..w[1] as usize).ok_or_else(|| bad("bloque inexistente"))?;
        text.extend(zstd::bulk::decompress(part, RAW_BLOCK)?);
    }
    Ok(text)
}

impl Merged {
    /// Borra los segmentos que ya están en el nuevo.
    pub fn clean(&self) {
        for &id in &self.parts {
            remove_segment(&self.dir, id);
        }
    }
}
