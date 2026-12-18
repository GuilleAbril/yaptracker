//! Consultas: filtrar filas y sumar estadísticas, agrupando por lo que se quiera.

use crate::analyze::{AGGR_BETS, AGGR_CALLS, AGGR_FOLD};
use crate::cards::hole_class;
use crate::parse::year_month;
use crate::stats::{ALL, Stat, position};
use crate::store::{Db, KIND_HIGH_STATS, KIND_TOURNEY, Rows};
use rayon::prelude::*;
use std::ops::Range;
use std::sync::Arc;

const STATS: usize = ALL.len();

#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    /// Solo estos jugadores; `None` son todos.
    pub players: Option<Vec<u32>>,
    pub from: u32,
    pub to: u32,
    /// Bits de `HandRow::kind` que deben estar encendidos / apagados.
    pub kind_on: u8,
    pub kind_off: u8,
    pub site: Option<u8>,
    /// Máscaras de bits: posición y número de jugadores repartidos.
    pub positions: u16,
    pub table_sizes: u16,
    /// Solo estas ciegas grandes; vacío son todas.
    pub limits: Vec<u32>,
    /// Posición de quien abrió (`analyze::PlayerRow::opener`), como máscara de bits.
    pub openers: u16,
    /// Condiciones sobre lo que hizo el jugador, con los bits de `Stat`.
    pub had: u128,
    pub did: u128,
    pub did_not: u128,
    /// Lo hizo en unas posiciones y contra quien abrió desde otras (las estadísticas
    /// derivadas de los HUD): tiene que cumplir todas.
    pub spots: Vec<Spot>,
    /// Solo las manos de este conjunto (por ejemplo, aquellas en que un rival hizo
    /// algo: ver `hands_where`).
    pub hands: Option<Arc<HandSet>>,
}

/// Una condición de `Filter::spots`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    /// Bit de la `Stat` que tiene que haber hecho.
    pub stat: u128,
    /// Máscaras de la posición del jugador y de la de quien abrió (`position::NONE`:
    /// nadie).
    pub positions: u16,
    pub openers: u16,
}

impl Spot {
    #[inline]
    fn row(&self, r: &Rows, i: usize) -> bool {
        r.acts(i) & self.stat != 0
            && self.positions >> r.position[i] & 1 == 1
            && self.openers >> r.opener[i].min(15) & 1 == 1
    }
}

/// Conjunto de manos, por su número en `Db::hands`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HandSet {
    bits: Vec<u64>,
    len: usize,
}

impl HandSet {
    #[inline]
    pub fn contains(&self, hand: u32) -> bool {
        self.bits.get(hand as usize / 64).is_some_and(|w| w >> (hand % 64) & 1 == 1)
    }

    /// Cuántas manos tiene.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Default for Filter {
    /// Todas las manos de cash.
    fn default() -> Self {
        Filter {
            players: None,
            from: 0,
            to: u32::MAX,
            kind_on: 0,
            kind_off: KIND_TOURNEY,
            site: None,
            positions: u16::MAX,
            table_sizes: u16::MAX,
            openers: u16::MAX,
            limits: Vec::new(),
            had: 0,
            did: 0,
            did_not: 0,
            spots: Vec::new(),
            hands: None,
        }
    }
}

impl Filter {
    pub fn player(p: u32) -> Filter {
        Filter { players: Some(vec![p]), ..Default::default() }
    }

    #[inline]
    fn row(&self, r: &Rows, i: usize) -> bool {
        self.positions >> r.position[i] & 1 == 1
            && self.openers >> r.opener[i].min(15) & 1 == 1
            && r.opps_lo[i] & self.had as u64 == self.had as u64
            && r.acts_lo[i] & self.did as u64 == self.did as u64
            && r.acts_lo[i] & self.did_not as u64 == 0
            && ((self.had | self.did | self.did_not) >> 64 == 0 || self.row_high(r, i))
            && r.kind[i] & self.kind_on == self.kind_on
            && r.kind[i] & self.kind_off == 0
            && r.time[i] >= self.from
            && r.time[i] <= self.to
            && self.table_sizes >> r.players[i].min(15) & 1 == 1
            && (self.limits.is_empty() || self.limits.contains(&r.bb[i]))
    }

    /// Las condiciones sobre la mitad alta de las máscaras (pocas veces se piden).
    #[inline(never)]
    fn row_high(&self, r: &Rows, i: usize) -> bool {
        let (had, did, not) =
            ((self.had >> 64) as u64, (self.did >> 64) as u64, (self.did_not >> 64) as u64);
        r.opps_hi[i] & had == had && r.acts_hi[i] & did == did && r.acts_hi[i] & not == 0
    }

    /// Lo que casi nunca se pide: jugadas en una posición y manos de un conjunto.
    #[inline]
    fn extra(&self, r: &Rows, i: usize) -> bool {
        self.spots.iter().all(|s| s.row(r, i))
            && self.hands.as_ref().is_none_or(|h| h.contains(r.hand[i]))
    }

    /// Llama a `each` con cada fila de `span` que pasa el filtro. `extra` se mira solo si
    /// hace falta, decidido una vez por tramo: comprobarlo en cada fila hacía un 10 % más
    /// lentas todas las consultas.
    #[inline]
    fn each(&self, r: &Rows, span: Range<usize>, mut each: impl FnMut(usize)) {
        if self.spots.is_empty() && self.hands.is_none() {
            span.filter(|&i| self.row(r, i)).for_each(&mut each);
        } else {
            span.filter(|&i| self.row(r, i) && self.extra(r, i)).for_each(each);
        }
    }

    fn player_ok(&self, db: &Db, p: u32) -> bool {
        self.site.is_none_or(|s| s == db.players[p as usize].site)
            && self.players.as_ref().is_none_or(|l| l.contains(&p))
    }
}

/// Suma de un grupo de filas.
#[derive(Clone, Debug, PartialEq)]
pub struct Agg {
    pub hands: u32,
    pub net: i64,
    /// Ganancia en milésimas de ciega grande, para poder mezclar límites.
    pub milli_bb: i64,
    /// Lo mismo con los all-in repartidos por equity.
    pub ev: i64,
    pub ev_milli_bb: i64,
    pub opps: [u32; STATS],
    pub acts: [u32; STATS],
    pub bets: [u32; 3],
    pub calls: [u32; 3],
    pub folds: u32,
}

impl Default for Agg {
    fn default() -> Self {
        Agg {
            hands: 0,
            net: 0,
            milli_bb: 0,
            ev: 0,
            ev_milli_bb: 0,
            opps: [0; STATS],
            acts: [0; STATS],
            bets: [0; 3],
            calls: [0; 3],
            folds: 0,
        }
    }
}

impl Agg {
    #[inline]
    fn add(&mut self, r: &Rows, i: usize) {
        self.hands += 1;
        self.net += r.net[i] as i64;
        self.milli_bb += r.milli_bb[i] as i64;
        self.ev += r.ev[i] as i64;
        self.ev_milli_bb += r.ev_milli_bb[i] as i64;
        count_bits(&mut self.opps, r.opps_lo[i], 0);
        count_bits(&mut self.acts, r.acts_lo[i], 0);
        if r.kind[i] & KIND_HIGH_STATS != 0 {
            count_bits(&mut self.opps, r.opps_hi[i], 64);
            count_bits(&mut self.acts, r.acts_hi[i], 64);
        }
        let a = r.aggr[i];
        if a != 0 {
            for s in 0..3 {
                self.bets[s] += a >> AGGR_BETS[s] & 15;
                self.calls[s] += a >> AGGR_CALLS[s] & 15;
            }
            self.folds += a >> AGGR_FOLD & 15;
        }
    }

    pub fn merge(&mut self, o: &Agg) {
        fn sum(a: &mut [u32], b: &[u32]) {
            a.iter_mut().zip(b).for_each(|(a, b)| *a += b);
        }
        self.hands += o.hands;
        self.net += o.net;
        self.milli_bb += o.milli_bb;
        self.ev += o.ev;
        self.ev_milli_bb += o.ev_milli_bb;
        sum(&mut self.opps, &o.opps);
        sum(&mut self.acts, &o.acts);
        sum(&mut self.bets, &o.bets);
        sum(&mut self.calls, &o.calls);
        self.folds += o.folds;
    }

    /// Porcentaje, o `None` si nunca tuvo la oportunidad.
    pub fn pct(&self, s: Stat) -> Option<f64> {
        let o = self.opps[s as usize];
        (o > 0).then(|| 100.0 * self.acts[s as usize] as f64 / o as f64)
    }

    pub fn bb100(&self) -> f64 {
        if self.hands == 0 { 0.0 } else { self.milli_bb as f64 / 10.0 / self.hands as f64 }
    }

    /// Factor de agresión postflop: (apuestas + subidas) / igualadas.
    pub fn af(&self) -> Option<f64> {
        let calls: u32 = self.calls.iter().sum();
        (calls > 0).then(|| self.bets.iter().sum::<u32>() as f64 / calls as f64)
    }
}

/// Suma uno a cada estadística con su bit encendido en `bits`, que empiezan en `base`.
/// De 64 en 64: con números de 128 bits costaba casi el doble.
#[inline]
fn count_bits(to: &mut [u32; STATS], mut bits: u64, base: usize) {
    while bits != 0 {
        if let Some(c) = to.get_mut(base + bits.trailing_zeros() as usize) {
            *c += 1;
        }
        bits &= bits - 1;
    }
}

/// Filas que suma un hilo de una vez. Con menos, repartir cuesta más que sumar.
const CHUNK: usize = 8192;

/// Suma las filas que pasan el filtro en `groups` grupos; `key` da el de cada fila.
/// Pensado para pocos grupos; para agrupar por jugador está `by_player`.
pub fn aggregate(
    db: &Db,
    f: &Filter,
    groups: usize,
    key: impl Fn(&Rows, usize) -> usize + Sync,
) -> Vec<Agg> {
    let players: Vec<u32> = match &f.players {
        Some(l) => l.iter().copied().filter(|&p| f.player_ok(db, p)).collect(),
        None => (0..db.players.len() as u32).filter(|&p| f.player_ok(db, p)).collect(),
    };
    // Tramos seguidos de memoria, juntando los de jugadores consecutivos.
    let mut spans: Vec<Range<usize>> = Vec::new();
    for r in players.into_iter().flat_map(|p| db.rows_of(p)).filter(|r| !r.is_empty()) {
        match spans.last_mut() {
            Some(s) if s.end == r.start => s.end = r.end,
            _ => spans.push(r),
        }
    }
    let empty = || vec![Agg::default(); groups];
    let sum = |mut acc: Vec<Agg>, span: Range<usize>| {
        f.each(&db.rows, span, |i| acc[key(&db.rows, i)].add(&db.rows, i));
        acc
    };
    if spans.iter().map(|s| s.len()).sum::<usize>() <= CHUNK {
        return spans.into_iter().fold(empty(), sum);
    }
    let chunks: Vec<Range<usize>> = spans.into_iter().flat_map(split).collect();
    chunks.into_par_iter().fold(empty, sum).reduce(empty, |mut a, b| {
        a.iter_mut().zip(&b).filter(|(_, y)| y.hands > 0).for_each(|(x, y)| x.merge(y));
        a
    })
}

fn split(r: Range<usize>) -> impl Iterator<Item = Range<usize>> {
    r.clone().step_by(CHUNK).map(move |a| a..(a + CHUNK).min(r.end))
}

pub fn total(db: &Db, f: &Filter) -> Agg {
    aggregate(db, f, 1, |_, _| 0).pop().unwrap_or_default()
}

pub fn by_position(db: &Db, f: &Filter) -> Vec<Agg> {
    aggregate(db, f, position::COUNT, |r, i| r.position[i] as usize)
}

/// Grupos de `by_spot`: uno por cada posición del jugador y de quien abrió (o nadie).
pub const SPOTS: usize = position::COUNT * (position::COUNT + 1);

/// Índice en `by_spot` de una posición y la de quien abrió.
pub fn spot(position: u8, opener: u8) -> usize {
    position as usize * (position::COUNT + 1) + (opener as usize).min(position::COUNT)
}

/// Un total por posición del jugador y de quien abrió: de ahí salen las estadísticas
/// de los HUD por posición («3-bet del botón contra el CO») con una sola pasada.
pub fn by_spot(db: &Db, f: &Filter) -> Vec<Agg> {
    aggregate(db, f, SPOTS, |r, i| spot(r.position[i], r.opener[i]))
}

/// Un total por mes, de más antiguo a más reciente, sin los meses vacíos.
pub fn by_month(db: &Db, f: &Filter) -> Vec<((u32, u32), Agg)> {
    let first = db.hands.par_iter().map(|h| h.time).min().unwrap_or(0);
    let last = db.hands.par_iter().map(|h| h.time).max().unwrap_or(0);
    let number = |t: u32| {
        let (y, m) = year_month(t);
        (y * 12 + m - 1) as usize
    };
    let base = number(first);
    aggregate(db, f, number(last) - base + 1, |r, i| number(r.time[i]) - base)
        .into_iter()
        .enumerate()
        .filter(|(_, a)| a.hands > 0)
        .map(|(i, a)| ((((base + i) / 12) as u32, ((base + i) % 12) as u32 + 1), a))
        .collect()
}

/// Un total por límite, con su ciega grande, de menor a mayor.
pub fn by_limit(db: &Db, f: &Filter) -> Vec<(u32, Agg)> {
    let limits = limits(db, f.kind_on, f.kind_off);
    let last = limits.len();
    // El grupo de más recoge lo que el filtro no deja pasar; siempre queda vacío.
    aggregate(db, f, last + 1, |r, i| limits.binary_search(&r.bb[i]).unwrap_or(last))
        .into_iter()
        .zip(limits)
        .filter(|(a, _)| a.hands > 0)
        .map(|(a, bb)| (bb, a))
        .collect()
}

/// Ciegas grandes que aparecen en la base de datos, de menor a mayor.
pub fn limits(db: &Db, kind_on: u8, kind_off: u8) -> Vec<u32> {
    let mut all: Vec<u32> = Vec::new();
    for h in db.hands.iter().filter(|h| h.kind & kind_on == kind_on && h.kind & kind_off == 0) {
        if !all.contains(&h.bb) {
            all.push(h.bb);
        }
    }
    all.sort_unstable();
    all
}

pub fn by_table_size(db: &Db, f: &Filter) -> Vec<Agg> {
    aggregate(db, f, 16, |r, i| r.players[i].min(15) as usize)
}

/// Un total por mano inicial (`cards::hole_class`); el grupo 169 son las no vistas.
pub fn by_hole(db: &Db, f: &Filter) -> Vec<Agg> {
    aggregate(db, f, 170, |r, i| hole_class(r.hole[i][0], r.hole[i][1]).unwrap_or(169) as usize)
}

/// Las filas que pasan el filtro, de la más antigua a la más reciente.
pub fn select(db: &Db, f: &Filter) -> Vec<u32> {
    let all = (0..db.players.len() as u32).collect();
    let mut players = f.players.clone().unwrap_or(all);
    players.sort_unstable();
    players.dedup();
    players.retain(|&p| f.player_ok(db, p));
    // Las de un jugador ya van por fecha si su tramo reciente es posterior al principal.
    let sorted = players.len() == 1 && db.in_order(players[0]);
    // Pocos jugadores (las cuentas del usuario, un rival): cada tramo ya va por fecha y
    // basta con entremezclarlos, sin ordenarlo todo otra vez (594.000 filas en dos
    // cuentas: de 8 ms a menos de 2). Los dos tramos de un jugador que ya van seguidos
    // cuentan como uno; cada tramo se lee en trozos repartidos entre los núcleos.
    if !sorted && players.len() <= MERGE_PLAYERS {
        let mut runs: Vec<Vec<Range<usize>>> = Vec::new();
        for &p in &players {
            let [main, recent] = db.rows_of(p);
            if db.in_order(p) {
                runs.push(vec![main, recent]);
            } else {
                runs.push(vec![main]);
                runs.push(vec![recent]);
            }
        }
        let pieces: Vec<(usize, Range<usize>)> = runs
            .iter()
            .enumerate()
            .flat_map(|(k, spans)| spans.iter().cloned().flat_map(split).map(move |r| (k, r)))
            .collect();
        let parts: Vec<Vec<u32>> = pieces
            .par_iter()
            .map(|(_, r)| {
                let mut rows = Vec::with_capacity(r.len());
                f.each(&db.rows, r.clone(), |i| rows.push(i as u32));
                rows
            })
            .collect();
        let mut by_run: Vec<Vec<&[u32]>> = vec![Vec::new(); runs.len()];
        for ((k, _), part) in pieces.iter().zip(&parts) {
            if !part.is_empty() {
                by_run[*k].push(part);
            }
        }
        return merge_runs(&by_run, &db.rows.time);
    }
    let mut rows: Vec<u32> = players
        .into_par_iter()
        .flat_map_iter(|p| {
            let mut rows = Vec::with_capacity(db.count_of(p));
            for span in db.rows_of(p) {
                f.each(&db.rows, span, |i| rows.push(i as u32));
            }
            rows
        })
        .collect();
    if !sorted {
        // Las de cada tramo ya van por fecha: solo hay que entremezclarlas.
        rows.par_sort_by_key(|&i| db.rows.time[i as usize]);
    }
    rows
}

/// Hasta cuántos jugadores se entremezclan sus tramos en vez de ordenar todas las filas.
const MERGE_PLAYERS: usize = 32;

/// Junta listas de filas que ya van por fecha (cada una en trozos seguidos) en una sola
/// por fecha. Con la misma fecha, primero las de la lista anterior: lo mismo que ordenar
/// sin cambiar el orden de las iguales. De la lista que va primero se copia de golpe todo
/// lo que va antes que la siguiente de las demás: si casi todas las filas son de una
/// cuenta, es casi copiar.
fn merge_runs(runs: &[Vec<&[u32]>], time: &[u32]) -> Vec<u32> {
    let total = runs.iter().flatten().map(|p| p.len()).sum();
    let mut out = Vec::with_capacity(total);
    // Por dónde va cada lista: trozo y posición en él.
    let mut at: Vec<(usize, usize)> = vec![(0, 0); runs.len()];
    let head = |k: usize, at: &[(usize, usize)]| {
        let (part, pos) = at[k];
        runs[k].get(part).map(|p| time[p[pos] as usize])
    };
    loop {
        // La lista que va primero y, de las demás, la siguiente.
        let mut first: Option<(u32, usize)> = None;
        let mut second: Option<(u32, usize)> = None;
        for k in 0..runs.len() {
            let Some(t) = head(k, &at) else { continue };
            if first.is_none_or(|f| (t, k) < f) {
                second = first;
                first = Some((t, k));
            } else if second.is_none_or(|s| (t, k) < s) {
                second = Some((t, k));
            }
        }
        let Some((_, k)) = first else { break };
        let (part, pos) = at[k];
        let rest = &runs[k][part][pos..];
        let n = match second {
            None => rest.len(),
            Some((t2, k2)) => rest.partition_point(|&i| (time[i as usize], k) < (t2, k2)).max(1),
        };
        out.extend_from_slice(&rest[..n]);
        at[k] = if pos + n == runs[k][part].len() { (part + 1, 0) } else { (part, pos + n) };
    }
    out
}

/// Las manos en que alguna fila pasa el filtro, sin contar las de los jugadores de
/// `skip`. Sirve para filtrar por lo que hizo un rival: el filtro es el del rival y
/// `skip`, el propio jugador.
pub fn hands_where(db: &Db, f: &Filter, skip: &[u32]) -> HandSet {
    let all = || (0..db.players.len() as u32).collect();
    let mut players: Vec<u32> = f.players.clone().unwrap_or_else(all);
    players
        .retain(|&p| (p as usize) < db.players.len() && f.player_ok(db, p) && !skip.contains(&p));
    players.sort_unstable();
    players.dedup();
    let spans: Vec<Range<usize>> = players
        .into_iter()
        .flat_map(|p| db.rows_of(p))
        .filter(|r| !r.is_empty())
        .flat_map(split)
        .collect();
    let found: Vec<u32> = spans
        .into_par_iter()
        .flat_map_iter(|span| {
            let mut hands = Vec::new();
            f.each(&db.rows, span, |i| hands.push(db.rows.hand[i]));
            hands
        })
        .collect();
    let mut set = HandSet { bits: vec![0; db.hands.len().div_ceil(64)], len: 0 };
    for h in found {
        if let Some(w) = set.bits.get_mut(h as usize / 64) {
            let bit = 1 << (h % 64);
            set.len += (*w & bit == 0) as usize;
            *w |= bit;
        }
    }
    set
}

/// Ganancia acumulada a lo largo de unas filas, en céntimos y milésimas de ciega.
#[derive(Clone, Debug, Default)]
pub struct Curve {
    /// Cuántas manos van en cada punto, y la fecha de la última.
    pub hands: Vec<u32>,
    pub time: Vec<u32>,
    pub net: Vec<i64>,
    pub net_showdown: Vec<i64>,
    pub bb: Vec<i64>,
    pub bb_showdown: Vec<i64>,
    /// Ganancia con los all-in repartidos por equity.
    pub ev: Vec<i64>,
    pub bb_ev: Vec<i64>,
}

/// El bit de «fue al showdown», que está en la mitad baja de las máscaras.
const WTSD: u64 = {
    assert!((Stat::Wtsd as u8) < 64);
    Stat::Wtsd.bit() as u64
};

/// La curva con un máximo de `points` puntos repartidos por igual, más el origen.
pub fn curve(db: &Db, rows: &[u32], points: usize) -> Curve {
    let r = &db.rows;
    let mut c = Curve::default();
    let mut sum = [0i64; 6];
    let mut push = |n: usize, time: u32, sum: &[i64; 6]| {
        c.hands.push(n as u32);
        c.time.push(time);
        c.net.push(sum[0]);
        c.net_showdown.push(sum[1]);
        c.bb.push(sum[2]);
        c.bb_showdown.push(sum[3]);
        c.ev.push(sum[4]);
        c.bb_ev.push(sum[5]);
    };
    let Some(&first) = rows.first() else { return c };
    push(0, r.time[first as usize], &sum);
    let points = points.clamp(1, rows.len());
    // Lo de cada tramo entre dos puntos, en todos los núcleos; luego se va sumando.
    let steps: Vec<[i64; 6]> = (1..=points)
        .into_par_iter()
        .map(|p| {
            let (from, to) = (rows.len() * (p - 1) / points, rows.len() * p / points);
            let mut s = [0i64; 6];
            for &i in &rows[from..to] {
                let i = i as usize;
                let (net, bb) = (r.net[i] as i64, r.milli_bb[i] as i64);
                let showdown = (r.acts_lo[i] & WTSD != 0) as i64;
                s[0] += net;
                s[1] += net * showdown;
                s[2] += bb;
                s[3] += bb * showdown;
                s[4] += r.ev[i] as i64;
                s[5] += r.ev_milli_bb[i] as i64;
            }
            s
        })
        .collect();
    for (p, step) in (1..=points).zip(steps) {
        let to = rows.len() * p / points;
        for k in 0..6 {
            sum[k] += step[k];
        }
        push(to, r.time[rows[to - 1] as usize], &sum);
    }
    c
}

/// Un total por jugador, con el id como índice. Cada hilo se lleva jugadores
/// enteros, así que no hay tablas parciales que juntar.
pub fn by_player(db: &Db, f: &Filter) -> Vec<Agg> {
    let sum = |span: Range<usize>| {
        let mut a = Agg::default();
        f.each(&db.rows, span, |i| a.add(&db.rows, i));
        a
    };
    (0..db.players.len() as u32)
        .into_par_iter()
        .with_max_len(16)
        .map(|p| {
            let [main, recent] = db.rows_of(p);
            if !f.player_ok(db, p) {
                Agg::default()
            } else if main.len() + recent.len() <= CHUNK {
                let mut a = sum(main);
                a.merge(&sum(recent));
                a
            } else {
                let parts: Vec<_> = split(main).chain(split(recent)).collect();
                parts.into_par_iter().map(sum).reduce(Agg::default, |mut a, b| {
                    a.merge(&b);
                    a
                })
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::merge_runs;

    /// Entremezclar listas por fecha da lo mismo que ordenar sin cambiar el orden de las
    /// iguales, también con las listas en trozos y con trozos vacíos.
    #[test]
    fn merge_like_a_stable_sort() {
        let time = [5, 1, 9, 3, 3, 7, 1, 9, 2, 3, 0];
        let a: &[u32] = &[1, 3, 0, 5, 2]; // fechas 1, 3, 5, 7, 9
        let b: &[u32] = &[6, 8, 4, 7]; // fechas 1, 2, 3, 9
        let c: &[u32] = &[10, 9]; // fechas 0, 3
        let mut sorted: Vec<u32> = a.iter().chain(b).chain(c).copied().collect();
        sorted.sort_by_key(|&i| time[i as usize]);
        let runs = vec![vec![&a[..2], &a[2..]], vec![b], vec![], vec![&c[..1], &c[1..]]];
        assert_eq!(merge_runs(&runs, &time), sorted);
        assert_eq!(merge_runs(&[vec![b]], &time), b);
        assert!(merge_runs(&[], &time).is_empty());
    }
}
