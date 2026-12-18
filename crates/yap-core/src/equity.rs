//! Calculadora de equity: manos o rangos contra manos o rangos, con o sin mesa.
//!
//! Un rango da a cada una de las 1.326 manos un peso de 0 a 1 (como en Flopzilla: «la
//! mitad de las veces lleva AKo»). Exacto siempre que se pueda hacer deprisa:
//! - Manos concretas: todas las mesas posibles (`eval::shares`).
//! - Dos rangos antes del flop: la tabla exacta de enfrentamientos (`preflop`).
//! - Dos rangos con flop o turn: por cada mesa posible, cada mano de cada rango se evalúa
//!   una vez y se suman los pesos de las que gana con una búsqueda en lo ordenado,
//!   quitando las que comparten carta (`heads_up`).
//! - Varios rangos con pocas combinaciones: cada combinación de manos, exacta.
//!
//! Si no, se reparten manos y mesas al azar durante un tiempo fijo, en todos los
//! núcleos, y se da el margen de error (95 %).

use crate::eval::{self, Mask, Showdown, bit, mask};
use crate::preflop;
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const RANKS: &[u8; 13] = b"23456789TJQKA";
const SUITS: &[u8; 4] = b"cdhs";

/// Manos distintas de dos cartas.
pub const COMBOS: usize = 1326;

/// Número de una mano, de 0 a 1325: con a > b, a·(a−1)/2 + b.
pub fn combo_index(c: [u8; 2]) -> usize {
    let (a, b) = (c[0].max(c[1]) as usize, c[0].min(c[1]) as usize);
    a * (a - 1) / 2 + b
}

/// Las cartas de la mano número `i` (la mayor primero).
pub fn combo_cards(i: usize) -> [u8; 2] {
    let mut a = 1;
    while (a + 1) * a / 2 <= i {
        a += 1;
    }
    [a as u8, (i - a * (a - 1) / 2) as u8]
}

/// Un rango: el peso (0 a 1) de cada mano, por `combo_index`.
#[derive(Clone, Debug, PartialEq)]
pub struct Range {
    pub weights: Vec<f32>,
}

impl Range {
    pub fn none() -> Self {
        Range { weights: vec![0.0; COMBOS] }
    }

    pub fn any() -> Self {
        Range { weights: vec![1.0; COMBOS] }
    }

    /// Las manos con peso.
    pub fn hands(&self) -> impl Iterator<Item = ([u8; 2], f64)> + '_ {
        self.weights
            .iter()
            .enumerate()
            .filter(|(_, w)| **w > 0.0)
            .map(|(i, &w)| (combo_cards(i), w as f64))
    }

    /// Cuántas manos tiene (con peso).
    pub fn count(&self) -> usize {
        self.weights.iter().filter(|w| **w > 0.0).count()
    }
}

fn combo(a: u8, b: u8) -> [u8; 2] {
    [a.max(b), a.min(b)]
}

fn rank(c: u8) -> Option<u8> {
    RANKS.iter().position(|&r| r == c.to_ascii_uppercase()).map(|r| r as u8)
}

fn suit(c: u8) -> Option<u8> {
    SUITS.iter().position(|&s| s == c.to_ascii_lowercase()).map(|s| s as u8)
}

fn card_text(c: u8) -> String {
    format!("{}{}", RANKS[(c / 4) as usize] as char, SUITS[(c % 4) as usize] as char)
}

/// Cartas escritas de cualquier manera: «Ah 7c 2d», «ah7c2d», «10h».
pub fn parse_cards(text: &str) -> Result<Vec<u8>, String> {
    let t = text.replace("10", "T");
    let b: Vec<u8> = t.bytes().filter(|c| !matches!(c, b' ' | b',' | b'-' | b'[' | b']')).collect();
    if !b.len().is_multiple_of(2) {
        return Err(format!("No entiendo las cartas «{}»", text.trim()));
    }
    let mut out = Vec::new();
    for p in b.chunks(2) {
        match (rank(p[0]), suit(p[1])) {
            (Some(r), Some(s)) => out.push(r * 4 + s),
            _ => return Err(format!("No entiendo la carta «{}»", String::from_utf8_lossy(p))),
        }
    }
    Ok(out)
}

/// Las manos de una clase de la rejilla 13x13 (`cards::hole_class`).
pub fn class_combos(class: u8) -> Vec<[u8; 2]> {
    let (row, col) = (class / 13, class % 13);
    let (hi, lo) = (12 - row.min(col), 12 - row.max(col));
    let mut out = Vec::new();
    for s in 0..4 {
        for t in 0..4 {
            let (a, b) = (hi * 4 + s, lo * 4 + t);
            let keep = match row.cmp(&col) {
                std::cmp::Ordering::Equal => s < t,
                std::cmp::Ordering::Less => s == t,
                std::cmp::Ordering::Greater => s != t,
            };
            if keep {
                out.push(combo(a, b));
            }
        }
    }
    out
}

/// Clase de la rejilla para dos rangos (0 = dos … 12 = as) y si es suited.
fn class_of(hi: u8, lo: u8, suited: bool) -> u8 {
    let (h, l) = (12 - hi, 12 - lo);
    if hi == lo || suited { h * 13 + l } else { l * 13 + h }
}

/// Un peso escrito: «0.5», «50%» o «50».
fn weight(text: &str) -> Option<f32> {
    let t = text.trim().replace(',', ".");
    let v: f32 = match t.strip_suffix('%') {
        Some(p) => p.parse::<f32>().ok()? / 100.0,
        None => {
            let v: f32 = t.parse().ok()?;
            if v > 1.0 { v / 100.0 } else { v }
        }
    };
    (0.0..=1.0).contains(&v).then_some(v)
}

/// Lee un rango: «QQ+, AKs, A5s-A2s, KTo+, T9s-65s, 76, AsKd, 15%». Con peso: «AKo:0.5»,
/// «AKo:50%» o, como Flopzilla y Equilab, «[50]AKo, KQs[/50]». Si una mano sale dos
/// veces, manda la última. Vacío: cualquier mano.
pub fn parse_range(text: &str) -> Result<Range, String> {
    let tokens: Vec<&str> =
        text.split([',', ' ', ';', '\n', '\t']).filter(|t| !t.is_empty()).collect();
    if tokens.is_empty() {
        return Ok(Range::any());
    }
    let mut out = Range::none();
    let mut bracket: Option<f32> = None;
    for raw in tokens {
        let bad = || format!("No entiendo «{raw}»");
        let mut t = raw;
        if let Some(rest) = t.strip_prefix('[') {
            let (w, rest) = rest.split_once(']').ok_or_else(bad)?;
            bracket = Some(weight(w).ok_or_else(bad)?);
            t = rest;
        }
        let mut w = bracket.unwrap_or(1.0);
        let mut close = false;
        if let Some(at) = t.find("[/") {
            if !t.ends_with(']') {
                return Err(bad());
            }
            t = &t[..at];
            close = true;
        }
        if let Some((hand, x)) = t.rsplit_once(':') {
            w = weight(x).ok_or_else(bad)?;
            t = hand;
        }
        if !t.is_empty() {
            for c in token_combos(t).ok_or_else(bad)? {
                out.weights[combo_index(c)] = w;
            }
        }
        if close {
            bracket = None;
        }
    }
    Ok(out)
}

/// Las manos de una palabra del rango, sin el peso.
fn token_combos(t: &str) -> Option<Vec<[u8; 2]>> {
    let lower = t.to_ascii_lowercase();
    let classes: Vec<u8> = if matches!(lower.as_str(), "*" | "random" | "any" | "cualquiera") {
        (0..169).collect()
    } else if let Some(p) = lower.strip_suffix('%') {
        top(p.replace(',', ".").parse().ok()?)
    } else {
        let b = t.as_bytes();
        // Una mano concreta: «AsKd».
        if b.len() == 4
            && let (Some(r1), Some(s1), Some(r2), Some(s2)) =
                (rank(b[0]), suit(b[1]), rank(b[2]), suit(b[3]))
        {
            let (x, y) = (r1 * 4 + s1, r2 * 4 + s2);
            return (x != y).then(|| vec![combo(x, y)]);
        }
        class_token(t)?
    };
    Some(classes.into_iter().flat_map(class_combos).collect())
}

/// Una clase o un tramo de clases: «AKs», «QQ+», «A5s-A2s», «T9s-65s».
fn class_token(token: &str) -> Option<Vec<u8>> {
    let (a, b) = match token.split_once('-') {
        Some((a, b)) => (a, Some(b)),
        None => (token, None),
    };
    let plus = a.ends_with('+');
    let a = a.trim_end_matches('+');
    let one = |t: &str| -> Option<(u8, u8, Option<bool>)> {
        let b = t.as_bytes();
        let (r1, r2) = (rank(*b.first()?)?, rank(*b.get(1)?)?);
        let kind = match b.get(2).map(u8::to_ascii_lowercase) {
            None => None,
            Some(b's') => Some(true),
            Some(b'o') => Some(false),
            _ => return None,
        };
        if b.len() > 3 || (r1 == r2 && kind.is_some()) {
            return None;
        }
        Some((r1.max(r2), r1.min(r2), kind))
    };
    let (hi, lo, kind) = one(a)?;
    let kinds: &[bool] = match kind {
        Some(true) => &[true],
        Some(false) => &[false],
        None => &[true, false],
    };
    let mut pairs: Vec<(u8, u8)> = Vec::new();
    match b {
        None if !plus => pairs.push((hi, lo)),
        // QQ+: hasta los ases. ATs+: el mismo as con kickers hasta el que va justo debajo.
        None if hi == lo => pairs.extend((hi..13).map(|r| (r, r))),
        None => pairs.extend((lo..hi).map(|k| (hi, k))),
        Some(b) => {
            let (hi2, lo2, kind2) = one(b)?;
            if kind2 != kind || plus {
                return None;
            }
            if hi == lo && hi2 == lo2 {
                pairs.extend((hi.min(hi2)..=hi.max(hi2)).map(|r| (r, r)));
            } else if hi == hi2 && hi != lo && hi2 != lo2 {
                pairs.extend((lo.min(lo2)..=lo.max(lo2)).map(|k| (hi, k)));
            } else if hi - lo == hi2 - lo2 && hi != lo {
                let gap = hi - lo;
                pairs.extend((lo.min(lo2)..=lo.max(lo2)).map(|l| (l + gap, l)));
            } else {
                return None;
            }
        }
    }
    let mut out = Vec::new();
    for (h, l) in pairs {
        if h == l {
            out.push(class_of(h, l, false));
        } else {
            out.extend(kinds.iter().map(|&s| class_of(h, l, s)));
        }
    }
    Some(out)
}

/// Las clases de la rejilla de mejor a peor: por equity contra una mano cualquiera.
pub fn ranking() -> &'static [u8; 169] {
    static R: OnceLock<[u8; 169]> = OnceLock::new();
    R.get_or_init(|| {
        let all: Vec<[u8; 2]> = (0..52u8).flat_map(|x| (0..x).map(move |y| [x, y])).collect();
        let strength: Vec<f64> = (0..169u8)
            .into_par_iter()
            .map(|c| {
                let me = class_combos(c)[0];
                let (sum, n) = all
                    .iter()
                    .filter(|o| !o.iter().any(|x| me.contains(x)))
                    .filter_map(|&o| preflop::equity(me, o))
                    .fold((0.0, 0), |(s, n), e| (s + e, n + 1));
                sum / n.max(1) as f64
            })
            .collect();
        let mut order: [u8; 169] = std::array::from_fn(|i| i as u8);
        order.sort_by(|&a, &b| {
            strength[b as usize].total_cmp(&strength[a as usize]).then(a.cmp(&b))
        });
        order
    })
}

/// Las mejores clases hasta llegar al `pct` % de las 1.326 manos.
fn top(pct: f64) -> Vec<u8> {
    let want = (pct.clamp(0.0, 100.0) / 100.0 * COMBOS as f64).round() as usize;
    let mut out = Vec::new();
    let mut have = 0;
    for &c in ranking() {
        if have >= want {
            break;
        }
        have += class_combos(c).len();
        out.push(c);
    }
    out
}

/// Un rango escrito de la forma más corta. Las clases enteras con el mismo peso se
/// agrupan («QQ+, AKs, [peso] JJ-99:0.5»); las que tienen solo algunas manos, o pesos
/// distintos, van mano a mano («AhKh»). Ninguna mano: vacío.
pub fn range_text(weights: &[f32]) -> String {
    if weights.len() != COMBOS {
        return String::new();
    }
    let pct: Vec<u8> = weights.iter().map(|w| (w.clamp(0.0, 1.0) * 100.0).round() as u8).collect();
    let mut full: BTreeMap<std::cmp::Reverse<u8>, [bool; 169]> = BTreeMap::new();
    let mut loose: Vec<([u8; 2], u8)> = Vec::new();
    for class in 0..169u8 {
        let cs = class_combos(class);
        let ws: Vec<u8> = cs.iter().map(|&c| pct[combo_index(c)]).collect();
        if ws.iter().all(|&w| w == ws[0]) {
            if ws[0] > 0 {
                full.entry(std::cmp::Reverse(ws[0])).or_insert([false; 169])[class as usize] = true;
            }
        } else {
            loose.extend(cs.into_iter().zip(ws).filter(|(_, w)| *w > 0));
        }
    }
    let suffix = |w: u8| {
        if w == 100 { String::new() } else { format!(":{}", w as f32 / 100.0) }
    };
    let mut parts: Vec<String> = Vec::new();
    for (std::cmp::Reverse(w), on) in &full {
        parts.extend(compress(on).into_iter().map(|t| t + &suffix(*w)));
    }
    loose.sort_by_key(|&(c, w)| (std::cmp::Reverse(w), std::cmp::Reverse(c)));
    parts.extend(loose.into_iter().map(|(c, w)| card_text(c[0]) + &card_text(c[1]) + &suffix(w)));
    parts.join(", ")
}

/// Las clases marcadas, en tramos: «QQ+», «A5s-A2s», «KTo+»… Todas: «100%».
fn compress(on: &[bool; 169]) -> Vec<String> {
    if on.iter().all(|&x| x) {
        return vec!["100%".into()];
    }
    let r = |i: u8| RANKS[i as usize] as char;
    let mut parts: Vec<String> = Vec::new();
    // Parejas: tramos seguidos de mayor a menor.
    let pairs: Vec<bool> = (0..13u8).map(|x| on[class_of(x, x, false) as usize]).collect();
    for (from, to) in runs(&pairs) {
        parts.push(if to == 12 && from < 12 {
            format!("{0}{0}+", r(from))
        } else if from == to {
            format!("{0}{0}", r(from))
        } else {
            format!("{0}{0}-{1}{1}", r(to), r(from))
        });
    }
    for hi in (1..13u8).rev() {
        let s: Vec<bool> = (0..hi).map(|k| on[class_of(hi, k, true) as usize]).collect();
        let o: Vec<bool> = (0..hi).map(|k| on[class_of(hi, k, false) as usize]).collect();
        let both: Vec<bool> = s.iter().zip(&o).map(|(a, b)| *a && *b).collect();
        let only =
            |x: &[bool]| -> Vec<bool> { x.iter().zip(&both).map(|(a, b)| *a && !b).collect() };
        for (set, suffix) in [(both.clone(), ""), (only(&s), "s"), (only(&o), "o")] {
            for (from, to) in runs(&set) {
                parts.push(if to == hi - 1 && from < to {
                    format!("{}{}{suffix}+", r(hi), r(from))
                } else if from == to {
                    format!("{}{}{suffix}", r(hi), r(from))
                } else {
                    format!("{0}{1}{suffix}-{0}{2}{suffix}", r(hi), r(to), r(from))
                });
            }
        }
    }
    parts
}

/// Tramos seguidos de `true`, de mayor a menor: (desde, hasta) con desde <= hasta.
fn runs(x: &[bool]) -> Vec<(u8, u8)> {
    let mut out = Vec::new();
    let mut i = x.len();
    while i > 0 {
        i -= 1;
        if x[i] {
            let to = i;
            while i > 0 && x[i - 1] {
                i -= 1;
            }
            out.push((i as u8, to as u8));
        }
    }
    out
}

/// Resultado de la calculadora.
#[derive(Clone, Debug, PartialEq)]
pub struct Calc {
    /// Equity de cada jugador, de 0 a 1 (los empates, repartidos).
    pub equity: Vec<f64>,
    /// Manos posibles de cada uno, contando su peso y quitadas las que chocan con la mesa
    /// y las muertas.
    pub combos: Vec<f64>,
    pub exact: bool,
    /// Repartos al azar, si no es exacto.
    pub samples: u64,
    /// Margen de error (95 %) del peor jugador, si no es exacto.
    pub margin: f64,
    /// Cada mano de cada jugador contra los demás (ver `ComboEq`).
    pub detail: Vec<Vec<ComboEq>>,
}

/// Una mano de un jugador contra los demás rangos.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComboEq {
    /// `combo_index`.
    pub combo: u16,
    /// Su peso en el rango.
    pub weight: f32,
    /// De 0 a 1.
    pub equity: f32,
    /// Lo que gana sola y lo que empata, de 0 a 1; negativo si no se sabe (la tabla
    /// preflop y las combinaciones exactas solo dan la equity).
    pub win: f32,
    pub tie: f32,
    /// Lo que pesa al hacer la media de varias manos (su peso por lo que hay del rival
    /// sin chocar con ella): así la media de una casilla de la rejilla es exacta.
    pub mass: f32,
}

/// Las manos de un jugador con su peso.
type Hands = Vec<([u8; 2], f64)>;

/// Lo que se acumula de cada mano: equity, ganadas, empatadas (las tres por lo que pesa
/// el rival) y lo que pesa el rival.
type Acc = [f64; 4];

/// De lo acumulado a `ComboEq`. `own`: la masa ya lleva el peso de la mano.
fn detail_of(hands: &Hands, acc: &[Acc], split: bool, own: bool) -> Vec<ComboEq> {
    hands
        .iter()
        .zip(acc)
        .filter(|(_, a)| a[3] > 0.0)
        .map(|(&(c, w), a)| ComboEq {
            combo: combo_index(c) as u16,
            weight: w as f32,
            equity: (a[0] / a[3]) as f32,
            win: if split { (a[1] / a[3]) as f32 } else { -1.0 },
            tie: if split { (a[2] / a[3]) as f32 } else { -1.0 },
            mass: if own { a[3] } else { a[3] * w } as f32,
        })
        .collect()
}

fn add(a: &mut [Acc], b: &[Acc]) {
    for (x, y) in a.iter_mut().zip(b) {
        for k in 0..4 {
            x[k] += y[k];
        }
    }
}

/// Calcula la equity de cada jugador y de cada una de sus manos. `budget`: cuánto puede
/// durar si hay que repartir al azar.
pub fn calculate(
    ranges: &[Range],
    board: &[u8],
    dead: &[u8],
    budget: Duration,
) -> Result<Calc, String> {
    let n = ranges.len();
    if !(2..=10).contains(&n) {
        return Err("Hacen falta de 2 a 10 jugadores".into());
    }
    if !matches!(board.len(), 0 | 3 | 4 | 5) {
        return Err("La mesa tiene que tener 0, 3, 4 o 5 cartas".into());
    }
    let mut used: Mask = 0;
    for &c in board.iter().chain(dead) {
        if used & bit(c) != 0 {
            return Err(format!("La carta {} está dos veces", crate::cards::name(c)));
        }
        used |= bit(c);
    }
    let ranges: Vec<Hands> =
        ranges.iter().map(|r| r.hands().filter(|(c, _)| used & mask(c) == 0).collect()).collect();
    let combos: Vec<f64> = ranges.iter().map(|r| r.iter().map(|x| x.1).sum()).collect();
    if let Some(i) = ranges.iter().position(Vec::is_empty) {
        return Err(format!("El jugador {} no tiene ninguna mano posible", i + 1));
    }
    let done = |equity: Vec<f64>, detail: Vec<Vec<ComboEq>>| Calc {
        equity,
        combos: combos.clone(),
        exact: true,
        samples: 0,
        margin: 0.0,
        detail,
    };
    let dead_mask = mask(dead);
    let need = 5 - board.len();

    // Manos concretas.
    if ranges.iter().all(|r| r.len() == 1) {
        let holes: Vec<[u8; 2]> = ranges.iter().map(|r| r[0].0).collect();
        let mut seen = used;
        for h in &holes {
            if seen & mask(h) != 0 {
                return Err("Dos jugadores tienen la misma carta".into());
            }
            seen |= mask(h);
        }
        let all = (1u16 << n) - 1;
        let s = eval::shares(&Showdown { holes: &holes, board, dead: dead_mask, pots: &[all] });
        let detail = (0..n)
            .map(|i| detail_of(&ranges[i], &[[s[0][i], 0.0, 0.0, 1.0]], false, false))
            .collect();
        return Ok(done(s[0][..n].to_vec(), detail));
    }
    if n == 2 {
        if board.is_empty() && dead.is_empty() {
            let (a, da, db) = preflop_heads_up(&ranges[0], &ranges[1])?;
            let detail = vec![
                detail_of(&ranges[0], &da, false, false),
                detail_of(&ranges[1], &db, false, false),
            ];
            return Ok(done(vec![a, 1.0 - a], detail));
        }
        if need <= 2 {
            let (a, da, db) = heads_up(&ranges[0], &ranges[1], board, dead_mask)?;
            let detail = vec![
                detail_of(&ranges[0], &da, true, false),
                detail_of(&ranges[1], &db, true, false),
            ];
            return Ok(done(vec![a, 1.0 - a], detail));
        }
    }
    // Pocas combinaciones: cada una exacta.
    let boards = binomial(52 - board.len() - dead.len() - 2 * n, need);
    let per_tuple = if need == 5 { 200_000.0 } else { boards as f64 } * n as f64;
    let tuples: f64 = ranges.iter().map(|r| r.len() as f64).product();
    if tuples * per_tuple <= 3e8 {
        let list = tuples_of(&ranges, used);
        let all = (1u16 << n) - 1;
        // Dónde está cada mano en el rango de cada jugador.
        let index: Vec<Vec<u16>> = ranges
            .iter()
            .map(|r| {
                let mut at = vec![0u16; COMBOS];
                for (k, (c, _)) in r.iter().enumerate() {
                    at[combo_index(*c)] = k as u16;
                }
                at
            })
            .collect();
        let empty = || ranges.iter().map(|r| vec![[0.0; 4]; r.len()]).collect::<Vec<Vec<Acc>>>();
        let (sum, weight, per) = list
            .par_iter()
            .fold(
                || ([0.0; 10], 0.0, empty()),
                |(mut sum, weight, mut per), (holes, w)| {
                    let s = eval::shares(&Showdown { holes, board, dead: dead_mask, pots: &[all] });
                    for i in 0..n {
                        sum[i] += s[0][i] * w;
                        let a = &mut per[i][index[i][combo_index(holes[i])] as usize];
                        a[0] += s[0][i] * w;
                        a[3] += w;
                    }
                    (sum, weight + w, per)
                },
            )
            .reduce(
                || ([0.0; 10], 0.0, empty()),
                |mut a, b| {
                    a.0.iter_mut().zip(b.0).for_each(|(x, y)| *x += y);
                    a.2.iter_mut().zip(&b.2).for_each(|(x, y)| add(x, y));
                    (a.0, a.1 + b.1, a.2)
                },
            );
        if weight == 0.0 {
            return Err("Las manos de los jugadores chocan entre sí".into());
        }
        let detail = (0..n).map(|i| detail_of(&ranges[i], &per[i], false, true)).collect();
        return Ok(done(sum[..n].iter().map(|x| x / weight).collect(), detail));
    }
    monte_carlo(&ranges, board, used, budget, combos)
}

/// Una carta que puede salir en la calle siguiente y la equity de cada jugador con ella
/// en la mesa (de 0 a 1), o `None` si con ella algún jugador se queda sin manos.
#[derive(Clone, Debug, PartialEq)]
pub struct NextCard {
    pub card: u8,
    pub equity: Option<Vec<f64>>,
}

/// Lo que pasa con cada carta que puede salir en la calle siguiente (del flop al turn o
/// del turn al river), como la pestaña de Flopzilla: la equity de cada jugador con ella.
/// Las cartas se reparten entre los núcleos; si alguna hay que hacerla al azar, cada una
/// tiene `budget`.
pub fn next_card(
    ranges: &[Range],
    board: &[u8],
    dead: &[u8],
    budget: Duration,
) -> Result<Vec<NextCard>, String> {
    if !matches!(board.len(), 3 | 4) {
        return Err("Hace falta el flop o el turn".into());
    }
    let used = mask(board) | mask(dead);
    let cards: Vec<u8> = (0..52).filter(|&c| used & bit(c) == 0).collect();
    Ok(cards
        .par_iter()
        .map(|&card| {
            let mut next = board.to_vec();
            next.push(card);
            let equity = calculate(ranges, &next, dead, budget).ok().map(|c| c.equity);
            NextCard { card, equity }
        })
        .collect())
}

fn binomial(n: usize, k: usize) -> u64 {
    (0..k as u64).fold(1, |acc, i| acc * (n as u64 - i) / (i + 1))
}

/// Todas las combinaciones de manos que no comparten cartas, con el producto de pesos.
fn tuples_of(ranges: &[Hands], used: Mask) -> Vec<(Vec<[u8; 2]>, f64)> {
    fn go(
        ranges: &[Hands],
        used: Mask,
        w: f64,
        now: &mut Vec<[u8; 2]>,
        out: &mut Vec<(Vec<[u8; 2]>, f64)>,
    ) {
        let Some((first, rest)) = ranges.split_first() else {
            out.push((now.clone(), w));
            return;
        };
        for &(c, cw) in first {
            if used & mask(&c) == 0 {
                now.push(c);
                go(rest, used | mask(&c), w * cw, now, out);
                now.pop();
            }
        }
    }
    let mut out = Vec::new();
    go(ranges, used, 1.0, &mut Vec::new(), &mut out);
    out
}

/// Dos rangos antes del flop, sin cartas muertas: con la tabla, pareja a pareja. Da la
/// equity de `a` y lo de cada mano de los dos.
fn preflop_heads_up(a: &Hands, b: &Hands) -> Result<(f64, Vec<Acc>, Vec<Acc>), String> {
    // Cada mano contra el otro rango: suma de equity por peso, y peso.
    let side = |x: &Hands, y: &Hands, flip: bool| -> Vec<Acc> {
        x.par_iter()
            .map(|&(p, _)| {
                let mut s = [0.0; 4];
                for &(q, wq) in y {
                    if mask(&p) & mask(&q) == 0 {
                        let e = if flip {
                            1.0 - preflop::equity(q, p).unwrap_or(0.5)
                        } else {
                            preflop::equity(p, q).unwrap_or(0.5)
                        };
                        s[0] += wq * e;
                        s[3] += wq;
                    }
                }
                s
            })
            .collect()
    };
    let da = side(a, b, false);
    // Rangos iguales: lo de una mano de `b` contra `a` es lo de esa mano de `a` contra `b`.
    let db = if a == b { da.clone() } else { side(b, a, true) };
    let (sum, n) =
        a.iter().zip(&da).fold((0.0, 0.0), |(s, n), (&(_, w), d)| (s + w * d[0], n + w * d[3]));
    if n == 0.0 {
        return Err("Las manos de los jugadores chocan entre sí".into());
    }
    Ok((sum / n, da, db))
}

/// Valores de mano ordenados, con la suma de pesos hasta cada uno.
#[derive(Clone, Default)]
struct Sorted {
    values: Vec<u32>,
    /// `sums[i]`: peso de los `i` primeros.
    sums: Vec<f64>,
}

impl Sorted {
    fn clear(&mut self) {
        self.values.clear();
        self.sums.clear();
        self.sums.push(0.0);
    }

    /// Añade al final (hay que añadir de menor a mayor).
    fn push(&mut self, v: u32, w: f64) {
        self.values.push(v);
        let last = *self.sums.last().unwrap_or(&0.0);
        self.sums.push(last + w);
    }

    /// Peso de los menores que `x`, de los iguales y de todos.
    fn split(&self, x: u32) -> (f64, f64, f64) {
        let less = self.values.partition_point(|&v| v < x);
        let upto = less + self.values[less..].partition_point(|&v| v <= x);
        let all = *self.sums.last().unwrap_or(&0.0);
        (self.sums[less], self.sums[upto] - self.sums[less], all)
    }
}

/// Un rango ya evaluado en una mesa: todas sus manos ordenadas y, aparte, las que llevan
/// cada carta.
struct Side {
    all: Sorted,
    /// Cada mano posible por orden de valor: valor y su número en el rango.
    order: Vec<(u32, u32)>,
    by_card: Vec<Sorted>,
}

/// Mano que choca con la mesa.
const BLOCKED: u32 = u32::MAX;

impl Side {
    fn new() -> Side {
        Side { all: Sorted::default(), order: Vec::new(), by_card: vec![Sorted::default(); 52] }
    }

    /// Ordena una vez; las listas de cada carta salen ya ordenadas de la general.
    fn fill(&mut self, hands: &Hands, values: &[u32]) {
        self.order.clear();
        self.order.extend(
            values.iter().enumerate().filter(|&(_, &v)| v != BLOCKED).map(|(k, &v)| (v, k as u32)),
        );
        self.order.sort_unstable();
        self.all.clear();
        self.by_card.iter_mut().for_each(Sorted::clear);
        for &(v, k) in &self.order {
            let (y, w) = hands[k as usize];
            self.all.push(v, w);
            self.by_card[y[0] as usize].push(v, w);
            self.by_card[y[1] as usize].push(v, w);
        }
    }

    /// Lo de cada mano de este rango contra el otro, sumado en `out`: equity, ganadas y
    /// empatadas (por el peso del rival) y peso del rival, sin las manos del rival que
    /// tienen alguna de sus cartas. Se recorren las manos por orden de valor, así lo que
    /// queda por debajo en el rival se encuentra avanzando, sin buscar. `same`: peso de
    /// cada mano en el rango del rival (está en las listas de sus dos cartas: se quita
    /// dos veces y se devuelve una).
    fn against(&self, hands: &Hands, other: &Side, same: &[f64], out: &mut [Acc]) {
        let ov = &other.all.values;
        let os = &other.all.sums;
        let total = *os.last().unwrap_or(&0.0);
        let (mut less, mut upto) = (0, 0);
        for &(v, k) in &self.order {
            while less < ov.len() && ov[less] < v {
                less += 1;
            }
            upto = upto.max(less);
            while upto < ov.len() && ov[upto] <= v {
                upto += 1;
            }
            let x = hands[k as usize].0;
            let (l0, t0, n0) = other.by_card[x[0] as usize].split(v);
            let (l1, t1, n1) = other.by_card[x[1] as usize].split(v);
            let s = same[combo_index(x)];
            let beats = os[less] - l0 - l1;
            let ties = os[upto] - os[less] - t0 - t1 + s;
            let valid = total - n0 - n1 + s;
            let o = &mut out[k as usize];
            o[0] += beats + ties / 2.0;
            o[1] += beats;
            o[2] += ties;
            o[3] += valid;
        }
    }
}

/// Dos rangos con flop o turn. Por cada mesa completa, las manos de cada rango se
/// evalúan una vez y se ordenan por valor; lo que gana cada mano de un rango se suma
/// recorriendo lo ordenado del otro y quitando las que tienen alguna de sus cartas (cada
/// carta tiene su lista ordenada). Da la equity de `a` y lo de cada mano de los dos.
fn heads_up(
    a: &Hands,
    b: &Hands,
    board: &[u8],
    dead: Mask,
) -> Result<(f64, Vec<Acc>, Vec<Acc>), String> {
    let base = mask(board);
    let used = base | dead;
    let deck: Vec<u8> = (0..52u8).filter(|&c| used & bit(c) == 0).collect();
    let need = 5 - board.len();
    let mut runouts: Vec<Mask> = Vec::new();
    match need {
        0 => runouts.push(base),
        1 => runouts.extend(deck.iter().map(|&c| base | bit(c))),
        _ => {
            for i in 0..deck.len() {
                for j in i + 1..deck.len() {
                    runouts.push(base | bit(deck[i]) | bit(deck[j]));
                }
            }
        }
    }
    // Peso de cada mano en cada rango, para cuando los dos tienen la misma.
    let weights = |r: &Hands| {
        let mut w = vec![0.0f64; COMBOS];
        for &(c, x) in r {
            w[combo_index(c)] = x;
        }
        w
    };
    let (in_a, in_b) = (weights(a), weights(b));
    // Si los dos rangos tienen las mismas manos, los valores de `b` son los de `a`.
    let same_hands = a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.0 == y.0);
    // Y si también tienen los mismos pesos, lo de `b` es lo de `a`.
    let twins = a == b;
    struct Work {
        sa: Side,
        sb: Side,
        va: Vec<u32>,
        vb: Vec<u32>,
        da: Vec<Acc>,
        db: Vec<Acc>,
    }
    let work = || Work {
        sa: Side::new(),
        sb: Side::new(),
        va: vec![0; a.len()],
        vb: vec![0; b.len()],
        da: vec![[0.0; 4]; a.len()],
        db: vec![[0.0; 4]; b.len()],
    };
    let value = |full: Mask, x: &[u8; 2]| {
        if full & mask(x) != 0 { BLOCKED } else { eval::eval(full | mask(x)) }
    };
    let (da, db) = runouts
        .par_iter()
        .fold(work, |mut w, &full| {
            for (v, (x, _)) in w.va.iter_mut().zip(a) {
                *v = value(full, x);
            }
            if same_hands {
                w.vb.copy_from_slice(&w.va);
            } else {
                for (v, (y, _)) in w.vb.iter_mut().zip(b) {
                    *v = value(full, y);
                }
            }
            w.sa.fill(a, &w.va);
            if twins {
                w.sa.against(a, &w.sa, &in_b, &mut w.da);
                return w;
            }
            w.sb.fill(b, &w.vb);
            w.sa.against(a, &w.sb, &in_b, &mut w.da);
            w.sb.against(b, &w.sa, &in_a, &mut w.db);
            w
        })
        .map(|w| (w.da, w.db))
        .reduce(
            || (vec![[0.0; 4]; a.len()], vec![[0.0; 4]; b.len()]),
            |mut x, y| {
                add(&mut x.0, &y.0);
                add(&mut x.1, &y.1);
                x
            },
        );
    let db = if twins { da.clone() } else { db };
    let (won, total) =
        a.iter().zip(&da).fold((0.0, 0.0), |(s, t), (&(_, w), d)| (s + w * d[0], t + w * d[3]));
    if total <= 1e-9 {
        return Err("Las manos de los jugadores chocan entre sí".into());
    }
    Ok((won / total, da, db))
}

/// Repartos al azar durante `budget`, en todos los núcleos. Cada jugador saca una mano
/// según su peso; si choca con otra, el reparto se tira y se empieza de nuevo (así cada
/// combinación sale tanto como el producto de sus pesos).
fn monte_carlo(
    ranges: &[Hands],
    board: &[u8],
    used: Mask,
    budget: Duration,
    combos: Vec<f64>,
) -> Result<Calc, String> {
    let n = ranges.len();
    let base = mask(board);
    let need = 5 - board.len();
    let end = Instant::now() + budget;
    // Pesos acumulados de cada rango, para sacar una mano con una búsqueda.
    let cumulative: Vec<Vec<f64>> = ranges
        .iter()
        .map(|r| {
            r.iter()
                .scan(0.0, |acc, x| {
                    *acc += x.1;
                    Some(*acc)
                })
                .collect()
        })
        .collect();
    let empty = || ranges.iter().map(|r| vec![[0.0; 4]; r.len()]).collect::<Vec<Vec<Acc>>>();
    let threads = rayon::current_num_threads().max(1);
    let (sum, sq, count, per) = (0..threads)
        .into_par_iter()
        .map(|t| {
            let mut seed =
                0x9e37_79b9_7f4a_7c15u64 ^ (t as u64 + 1).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let mut next = move || {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed
            };
            let (mut sum, mut sq, mut count) = ([0.0f64; 10], [0.0f64; 10], 0u64);
            let mut per = empty();
            let mut fails = 0u32;
            'batches: while Instant::now() < end {
                for _ in 0..4096 {
                    let mut taken = used;
                    let mut holes = [0 as Mask; 10];
                    let mut picked = [0usize; 10];
                    let mut ok = true;
                    for (i, (r, cum)) in ranges.iter().zip(&cumulative).enumerate() {
                        let k = if r.len() == 1 {
                            0
                        } else {
                            let u = (next() >> 11) as f64 / (1u64 << 53) as f64;
                            let x = u * cum[cum.len() - 1];
                            cum.partition_point(|&c| c <= x).min(r.len() - 1)
                        };
                        let m = mask(&r[k].0);
                        if taken & m != 0 {
                            ok = false;
                            break;
                        }
                        taken |= m;
                        holes[i] = m;
                        picked[i] = k;
                    }
                    if !ok {
                        fails += 1;
                        if fails > 1_000_000 && count == 0 {
                            break 'batches;
                        }
                        continue;
                    }
                    let mut full = base;
                    for _ in 0..need {
                        loop {
                            let c = bit((next() % 52) as u8);
                            if taken & c == 0 {
                                taken |= c;
                                full |= c;
                                break;
                            }
                        }
                    }
                    let mut v = [0u32; 10];
                    let mut best = 0;
                    for i in 0..n {
                        v[i] = eval::eval(full | holes[i]);
                        best = best.max(v[i]);
                    }
                    let winners = v[..n].iter().filter(|&&x| x == best).count() as f64;
                    for i in 0..n {
                        let s = if v[i] == best { 1.0 / winners } else { 0.0 };
                        sum[i] += s;
                        sq[i] += s * s;
                        let a = &mut per[i][picked[i]];
                        a[0] += s;
                        if v[i] == best {
                            a[if winners > 1.0 { 2 } else { 1 }] += 1.0;
                        }
                        a[3] += 1.0;
                    }
                    count += 1;
                }
            }
            (sum, sq, count, per)
        })
        .reduce(
            || ([0.0; 10], [0.0; 10], 0, empty()),
            |mut a, b| {
                for i in 0..10 {
                    a.0[i] += b.0[i];
                    a.1[i] += b.1[i];
                }
                a.3.iter_mut().zip(&b.3).for_each(|(x, y)| add(x, y));
                (a.0, a.1, a.2 + b.2, a.3)
            },
        );
    if count == 0 {
        return Err("Las manos de los jugadores chocan entre sí".into());
    }
    let c = count as f64;
    let equity: Vec<f64> = sum[..n].iter().map(|s| s / c).collect();
    let margin = (0..n)
        .map(|i| 1.96 * ((sq[i] / c - equity[i] * equity[i]).max(0.0) / c).sqrt())
        .fold(0.0, f64::max);
    let detail = (0..n).map(|i| detail_of(&ranges[i], &per[i], true, true)).collect();
    Ok(Calc { equity, combos, exact: false, samples: count, margin, detail })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(t: &str) -> Range {
        parse_range(t).unwrap()
    }

    fn calc(players: &[&str], board: &str) -> Calc {
        let ranges: Vec<Range> = players.iter().map(|p| r(p)).collect();
        calculate(&ranges, &parse_cards(board).unwrap(), &[], Duration::from_millis(300)).unwrap()
    }

    /// Con manos concretas, la media de lo que da cada carta que puede salir es la equity
    /// en el flop; las cartas que llevan los jugadores no valen.
    #[test]
    fn next_card_averages_to_flop() {
        let ranges = [r("AsKd"), r("QhQc")];
        let board = parse_cards("Qs 7d 2c").unwrap();
        let flop = calc(&["AsKd", "QhQc"], "Qs 7d 2c").equity[0];
        let next = next_card(&ranges, &board, &[], Duration::from_millis(300)).unwrap();
        assert_eq!(next.len(), 49);
        let valid: Vec<f64> = next.iter().filter_map(|n| n.equity.as_ref().map(|e| e[0])).collect();
        assert_eq!(valid.len(), 45);
        let mean = valid.iter().sum::<f64>() / valid.len() as f64;
        assert!((mean - flop).abs() < 1e-9, "{mean} {flop}");
        // Una K le da dobles parejas a AK… que siguen perdiendo contra el trío.
        let ks = next.iter().find(|n| n.card == parse_cards("Kh").unwrap()[0]).unwrap();
        assert!(ks.equity.as_ref().unwrap()[0] < 0.05);
    }

    #[test]
    fn numero_de_cada_mano() {
        for i in 0..COMBOS {
            let c = combo_cards(i);
            assert!(c[0] > c[1] && c[0] < 52, "{i} {c:?}");
            assert_eq!(combo_index(c), i);
            assert_eq!(combo_index([c[1], c[0]]), i);
        }
    }

    #[test]
    fn rangos_escritos() {
        assert_eq!(r("").count(), 1326);
        assert_eq!(r("100%").count(), 1326);
        assert_eq!(r("QQ+").count(), 18);
        assert_eq!(r("AKs").count(), 4);
        assert_eq!(r("AKo").count(), 12);
        assert_eq!(r("AK").count(), 16);
        assert_eq!(r("KA").count(), 16);
        assert_eq!(r("ATs+").count(), 16);
        assert_eq!(r("A5s-A2s").count(), 16);
        assert_eq!(r("T9s-65s").count(), 20);
        assert_eq!(r("99-66").count(), 24);
        assert_eq!(r("AsKd").count(), 1);
        assert_eq!(r("asKD, AsKd").count(), 1);
        assert_eq!(r("QQ+, AKs, AKo").count(), 34);
        assert_eq!(r("AK-QJ").count(), 48);
        // El 10 % de las manos son unas 133.
        let ten = r("10%").count();
        assert!((120..=145).contains(&ten), "{ten}");
        assert!(r("1%").weights[combo_index([51, 50])] > 0.0, "los ases van primero");
        for bad in ["AKx", "QQs", "AK-Q9", "AKs-QJo", "XX", "AsAs", "50%%", "AK:200", "AK:x"] {
            assert!(parse_range(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn rangos_con_peso() {
        let w = |t: &str, c: [u8; 2]| r(t).weights[combo_index(c)];
        let (ak, aa) = ([51, 46], [51, 50]); // AsKh, AsAh
        assert_eq!(w("AKo:0.5", ak), 0.5);
        assert_eq!(w("AKo:50%", ak), 0.5);
        assert_eq!(w("AKo:50", ak), 0.5);
        assert_eq!(w("[25]AA, AKo[/25], KK", ak), 0.25);
        assert_eq!(w("[25]AA, AKo[/25], KK", aa), 0.25);
        assert_eq!(w("[25]AA, AKo[/25], KK", [47, 46]), 1.0);
        // La última manda: «AK» entero y luego sin AsKd.
        assert_eq!(r("AK, AsKd:0").count(), 15);
    }

    #[test]
    fn rangos_de_vuelta_a_texto() {
        for t in [
            "QQ+, AKs",
            "99-66",
            "AQ+",
            "ATs+, KQo",
            "A5s-A2s",
            "T9s, 98s, 87s",
            "100%",
            "",
            "QQ+, AKs:0.5, JJ:0.25",
            "AK, AsKd:0",
            "AhKh, 22:0.75, AsQs:0.5",
        ] {
            let range = if t.is_empty() { Range::none() } else { r(t) };
            let back = range_text(&range.weights);
            let again = if back.is_empty() { Range::none() } else { r(&back) };
            assert_eq!(again, range, "{t} -> {back}");
        }
        assert_eq!(range_text(&r("QQ+, AKs").weights), "QQ+, AKs");
        assert_eq!(range_text(&r("QQ+, AKs:0.5").weights), "QQ+, AKs:0.5");
        assert_eq!(range_text(&Range::none().weights), "");
    }

    #[test]
    fn cartas_de_cualquier_manera() {
        assert_eq!(parse_cards("Ah 7c 2d").unwrap(), parse_cards("ah7C2D").unwrap());
        assert_eq!(parse_cards("10h").unwrap(), parse_cards("Th").unwrap());
        assert!(parse_cards("Ahx").is_err());
    }

    #[test]
    fn equity_conocida() {
        let c = calc(&["AsAh", "KsKh"], "");
        assert!(c.exact && (c.equity[0] - 0.8264).abs() < 0.0001, "{c:?}");
        // Rango contra rango antes del flop: exacto con la tabla. AA contra KK, de media.
        let c = calc(&["AA", "KK"], "");
        assert!(c.exact && (c.equity[0] - 0.8195).abs() < 0.002, "{c:?}");
        // AKs contra QQ: unos 46 %.
        let c = calc(&["AKs", "QQ"], "");
        assert!((c.equity[0] - 0.46).abs() < 0.01, "{c:?}");
        // Con peso: AA a medias y KK entero contra AKs es la media ponderada.
        let (aa, kk) = (calc(&["AA", "AKs"], "").equity[0], calc(&["KK", "AKs"], "").equity[0]);
        let mix = calc(&["AA:0.5, KK", "AKs"], "");
        assert!(mix.equity[0] > kk && mix.equity[0] < aa, "{mix:?}");
        assert!((mix.combos[0] - 9.0).abs() < 1e-9, "{mix:?}");
    }

    /// El cálculo de dos rangos con mesa, contra el recorrido pareja a pareja, con pesos.
    #[test]
    fn dos_rangos_con_flop_igual_que_pareja_a_pareja() {
        let board = parse_cards("Ah 7c 2d").unwrap();
        for (ta, tb) in
            [("AK, 77, 22, KQs", "AQ+, 98s, 76s"), ("AK:0.3, 77, 22:0.5, KQs", "AQ+:0.7, AKs, 98s")]
        {
            let used = mask(&board);
            let fa: Hands = r(ta).hands().filter(|(c, _)| used & mask(c) == 0).collect();
            let fb: Hands = r(tb).hands().filter(|(c, _)| used & mask(c) == 0).collect();
            let (fast, da, db) = heads_up(&fa, &fb, &board, 0).unwrap();
            assert_eq!((da.len(), db.len()), (fa.len(), fb.len()));
            let (mut sum, mut n) = (0.0, 0.0);
            for &(x, wx) in &fa {
                for &(y, wy) in &fb {
                    if mask(&x) & mask(&y) == 0 {
                        let s = eval::shares(&Showdown {
                            holes: &[x, y],
                            board: &board,
                            dead: 0,
                            pots: &[3],
                        });
                        sum += wx * wy * s[0][0];
                        n += wx * wy;
                    }
                }
            }
            assert!((fast - sum / n).abs() < 1e-9, "{ta} / {tb}: {fast} {}", sum / n);
        }
    }

    #[test]
    fn desglose_de_cada_mano() {
        // Cada camino: tabla preflop, flop exacto, combinaciones exactas, al azar.
        for (texts, board) in [
            (&["AK, 77, 22", "QQ+, 98s"][..], ""),
            (&["AK:0.3, 77, 22:0.5, KQs", "AQ+:0.7, AKs, 98s"][..], "Ah 7c 2d"),
            (&["", ""][..], "Ah 7c 2d Ks"),
            (&["AA, KK", "QQ", "AKs"][..], ""),
            (&["QQ+", "AK", "TT-88"][..], "Ts 6h 2c"),
        ] {
            let c = calc(texts, board);
            assert_eq!(c.detail.len(), texts.len());
            for (i, d) in c.detail.iter().enumerate() {
                // La media de las manos, por lo que pesa cada una, es la equity del jugador.
                let mass: f64 = d.iter().map(|x| x.mass as f64).sum();
                let mean = d.iter().map(|x| x.equity as f64 * x.mass as f64).sum::<f64>() / mass;
                let tol = if c.exact { 1e-4 } else { 0.01 };
                assert!((mean - c.equity[i]).abs() < tol, "{texts:?} {i}: {mean} {}", c.equity[i]);
                for x in d {
                    assert!((0.0..=1.0).contains(&x.equity));
                    if x.win >= 0.0 {
                        assert!((x.win + x.tie / 2.0 - x.equity).abs() < 1e-4, "{x:?}");
                    }
                }
            }
        }
        // Una mano del desglose, igual que calcularla sola contra el otro rango.
        let c = calc(&["AK, 77", "AQ+, 98s"], "Ah 7c 2d");
        let one = calc(&["7s7h", "AQ+, 98s"], "Ah 7c 2d");
        let x = c.detail[0]
            .iter()
            .find(|x| {
                x.combo as usize
                    == combo_index(parse_cards("7s7h").unwrap()[..2].try_into().unwrap())
            })
            .unwrap();
        assert!((x.equity as f64 - one.equity[0]).abs() < 1e-5, "{x:?} {:?}", one.equity);
    }

    #[test]
    fn al_azar_cerca_de_lo_exacto() {
        // Tres rangos amplios: al azar, con margen.
        let c = calc(&["", "", ""], "");
        assert!(!c.exact && c.samples > 100_000, "{c:?}");
        for e in &c.equity {
            assert!((e - 1.0 / 3.0).abs() < 0.01, "{c:?}");
        }
        assert!(c.margin < 0.01);
        // Con pesos: al azar contra lo exacto (combinación a combinación).
        let ranges = [r("QQ+:0.5, AK"), r("JJ-99, AQs:0.25"), r("KK+, 77:0.5")];
        let used = 0;
        let hands: Vec<Hands> = ranges.iter().map(|x| x.hands().collect()).collect();
        let (mut sum, mut weight) = ([0.0; 3], 0.0);
        let board = parse_cards("Ts 6h 2c").unwrap();
        for (holes, w) in tuples_of(&hands, used | mask(&board)) {
            let s = eval::shares(&Showdown { holes: &holes, board: &board, dead: 0, pots: &[7] });
            for i in 0..3 {
                sum[i] += s[0][i] * w;
            }
            weight += w;
        }
        let mc = monte_carlo(
            &hands
                .iter()
                .map(|h| h.iter().copied().filter(|(c, _)| mask(c) & mask(&board) == 0).collect())
                .collect::<Vec<Hands>>(),
            &board,
            mask(&board),
            Duration::from_millis(400),
            vec![0.0; 3],
        )
        .unwrap();
        for i in 0..3 {
            assert!(
                (mc.equity[i] - sum[i] / weight).abs() < 0.003,
                "{i}: {mc:?} {}",
                sum[i] / weight
            );
        }
    }

    #[test]
    fn errores() {
        let rs = [r("AsKd"), r("AsQd")];
        assert!(calculate(&rs, &[], &[], Duration::ZERO).is_err());
        let rs = [r("AA"), r("KK")];
        let board = parse_cards("As Ah Ad Ac").unwrap();
        assert!(calculate(&rs, &board, &[], Duration::ZERO).is_err());
        assert!(calculate(&rs, &board[..2], &[], Duration::ZERO).is_err());
        assert!(calculate(&[r("AA:0"), r("KK")], &[], &[], Duration::ZERO).is_err());
    }
}

#[cfg(test)]
mod medir {
    use super::*;

    /// `cargo test --release -p yap-core --lib -- medir_calculadora --ignored --nocapture`
    #[test]
    #[ignore]
    fn medir_calculadora() {
        let cases: [(&[&str], &str); 9] = [
            (&["AsKd", "QhQc"], ""),
            (&["AsKd", "QhQc", "JdTd"], ""),
            (&["", ""], ""),
            (&["15%", "QQ+, AKs"], ""),
            (&["", ""], "Ah 7c 2d"),
            (&["", "100%:0.5"], "Ah 7c 2d"),
            (&["", ""], "Ah 7c 2d Ks"),
            (&["QQ+", "AK", "TT-88"], ""),
            (&["", "", "", ""], "Ah 7c 2d"),
        ];
        let _ = ranking();
        for (players, board) in cases {
            let ranges: Vec<Range> = players.iter().map(|p| parse_range(p).unwrap()).collect();
            let t = Instant::now();
            let c =
                calculate(&ranges, &parse_cards(board).unwrap(), &[], Duration::from_millis(300))
                    .unwrap();
            println!(
                "{:>6.1} ms  {players:?} {board:?}  exacto {}  {:?}",
                t.elapsed().as_secs_f64() * 1e3,
                c.exact,
                c.equity.iter().map(|e| (e * 1000.0).round() / 10.0).collect::<Vec<_>>()
            );
        }
    }

    /// `cargo test --release -p yap-core --lib -- medir_siguiente_carta --ignored --nocapture`
    #[test]
    #[ignore]
    fn medir_siguiente_carta() {
        for (players, board) in [
            (["15%", "QQ+, AKs"], "Ah 7c 2d"),
            (["30%", "20%"], "Ah 7c 2d"),
            (["30%", "20%"], "Ah 7c 2d 9s"),
        ] {
            let ranges: Vec<Range> = players.iter().map(|p| parse_range(p).unwrap()).collect();
            let board = parse_cards(board).unwrap();
            let t = Instant::now();
            let n = next_card(&ranges, &board, &[], Duration::from_millis(40)).unwrap();
            println!("{players:?} {}: {} cartas en {:?}", board.len(), n.len(), t.elapsed());
        }
    }
}
