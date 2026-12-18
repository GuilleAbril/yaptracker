//! Evaluador de manos de 7 cartas y reparto exacto de botes por equity.
//!
//! Las cartas se juntan en un `u64` con un tramo de 16 bits por palo: el bit
//! `palo * 16 + rango`. Así cada palo sale con un desplazamiento y los rangos de
//! todos con un OR. El valor de una mano es un `u32`: mayor es mejor, igual es empate.

use crate::cards;

pub type Mask = u64;

const RANKS: u32 = 0x1fff;

#[inline]
pub const fn bit(card: u8) -> Mask {
    1 << ((card & 3) as u32 * 16 + (card >> 2) as u32)
}

/// Las cartas válidas de una lista, juntas. Las desconocidas no cuentan.
pub fn mask(list: &[u8]) -> Mask {
    list.iter().filter(|&&c| c != cards::NONE && c < 52).fold(0, |m, &c| m | bit(c))
}

// Categorías, de peor a mejor.
const HIGH: u32 = 0;
const PAIR: u32 = 1;
const TWO_PAIR: u32 = 2;
const TRIPS: u32 = 3;
const STRAIGHT: u32 = 4;
const FLUSH: u32 = 5;
const FULL_HOUSE: u32 = 6;
const QUADS: u32 = 7;
const STRAIGHT_FLUSH: u32 = 8;

/// Categoría, rangos principales y rangos de desempate, como máscaras de 13 bits.
/// Dentro de una misma categoría cada máscara tiene siempre los mismos bits
/// encendidos, así que compararlas como números compara las cartas de mayor a menor.
#[inline]
fn value(category: u32, major: u32, minor: u32) -> u32 {
    category << 26 | major << 13 | minor
}

#[inline]
fn top1(m: u32) -> u32 {
    if m == 0 { 0 } else { 1 << (31 - m.leading_zeros()) }
}

/// Los `k` rangos más altos de una máscara.
const fn top_slow(mut m: u32, k: u32) -> u32 {
    while m.count_ones() > k {
        m &= m - 1;
    }
    m
}

/// Rango más alto de la mejor escalera, como bit, o 0. El as también vale como uno.
const fn straight_slow(r: u32) -> u32 {
    let x = r << 1 | (r >> 12 & 1);
    let y = x & x >> 1 & x >> 2 & x >> 3 & x >> 4;
    if y == 0 { 0 } else { 1 << (31 - y.leading_zeros() + 3) }
}

/// Las dos funciones anteriores, ya calculadas para las 8.192 máscaras de rangos:
/// mirar una tabla es más rápido que el bucle y que los saltos. `k` 0 es la escalera.
const fn table(k: u32) -> [u16; 8192] {
    let mut t = [0u16; 8192];
    let mut i = 0;
    while i < 8192 {
        t[i] = if k == 0 { straight_slow(i as u32) } else { top_slow(i as u32, k) } as u16;
        i += 1;
    }
    t
}

static STRAIGHTS: [u16; 8192] = table(0);
static TOP5: [u16; 8192] = table(5);
static TOP3: [u16; 8192] = table(3);
static TOP2: [u16; 8192] = table(2);

#[inline]
fn straight(r: u32) -> u32 {
    STRAIGHTS[r as usize & 8191] as u32
}

#[inline]
fn top(m: u32, k: u32) -> u32 {
    let t = match k {
        5 => &TOP5,
        3 => &TOP3,
        2 => &TOP2,
        _ => return top1(m),
    };
    t[m as usize & 8191] as u32
}

/// Valor de la mejor mano de cinco entre las cartas dadas (de 5 a 7).
#[inline]
pub fn eval(m: Mask) -> u32 {
    let s = [
        m as u32 & RANKS,
        (m >> 16) as u32 & RANKS,
        (m >> 32) as u32 & RANKS,
        (m >> 48) as u32 & RANKS,
    ];
    // Con siete cartas, si hay color no puede haber póker ni full.
    for x in s {
        if x.count_ones() >= 5 {
            let st = straight(x);
            return if st != 0 { value(STRAIGHT_FLUSH, st, 0) } else { value(FLUSH, top(x, 5), 0) };
        }
    }
    plain(Levels::of(m))
}

/// Rangos de unas cartas por cuántas veces aparecen: `[0]` al menos una, `[1]` al menos
/// dos, `[2]` al menos tres, `[3]` las cuatro. Es todo lo que importa si no hay color.
#[derive(Clone, Copy, Default)]
struct Levels([u32; 4]);

impl Levels {
    #[inline]
    fn of(m: Mask) -> Levels {
        let s = [
            m as u32 & RANKS,
            (m >> 16) as u32 & RANKS,
            (m >> 32) as u32 & RANKS,
            (m >> 48) as u32 & RANKS,
        ];
        Levels([
            s[0] | s[1] | s[2] | s[3],
            (s[0] & s[1]) | (s[2] & s[3]) | ((s[0] | s[1]) & (s[2] | s[3])),
            (s[0] & s[1] & (s[2] | s[3])) | (s[2] & s[3] & (s[0] | s[1])),
            s[0] & s[1] & s[2] & s[3],
        ])
    }

    /// Las de `self` más dos como mucho (`h` sin rangos repetidos tres veces): los
    /// recuentos se suman.
    #[inline]
    fn plus_two(self, h: Levels) -> Levels {
        let ([b1, b2, b3, b4], [h1, h2, ..]) = (self.0, h.0);
        Levels([
            b1 | h1,
            b2 | (b1 & h1) | h2,
            b3 | (b2 & h1) | (b1 & h2),
            b4 | (b3 & h1) | (b2 & h2),
        ])
    }

    /// Añade `m` cartas del rango `r` a uno que no tenía ninguna.
    #[inline]
    fn with(mut self, r: u32, m: usize) -> Levels {
        for l in &mut self.0[..m] {
            *l |= 1 << r;
        }
        self
    }
}

/// Valor de la mejor mano sin color.
#[inline]
fn plain(l: Levels) -> u32 {
    let [ranks, two, three, four] = l.0;
    if four != 0 {
        return value(QUADS, four, top1(ranks & !four));
    }
    let trips = top1(three);
    if trips != 0 {
        let pair = top1(two & !trips);
        if pair != 0 {
            return value(FULL_HOUSE, trips, pair);
        }
    }
    let st = straight(ranks);
    if st != 0 {
        return value(STRAIGHT, st, 0);
    }
    if trips != 0 {
        return value(TRIPS, trips, top(ranks & !trips, 2));
    }
    match two.count_ones() {
        0 => value(HIGH, top(ranks, 5), 0),
        1 => value(PAIR, two, top(ranks & !two, 3)),
        _ => {
            let pairs = top(two, 2);
            value(TWO_PAIR, pairs, top1(ranks & !pairs))
        }
    }
}

/// Lo que hay que repartir: unas manos y unos botes con quién opta a cada uno.
pub struct Showdown<'a> {
    /// Dos cartas por jugador.
    pub holes: &'a [[u8; 2]],
    /// Las cartas de la mesa ya vistas (0, 3 o 4).
    pub board: &'a [u8],
    /// Otras cartas que se sabe que no pueden salir.
    pub dead: Mask,
    /// Por bote, los jugadores que optan a él (bit `i` = `holes[i]`).
    pub pots: &'a [u16],
}

/// Cuántas veces de 2520 se reparte un bote entero: 2520 se divide entre 1..=10, así
/// que los empates se cuentan sin decimales.
const WHOLE: u64 = 2520;

/// Parte esperada de cada bote para cada jugador (de 0 a 1), recorriendo todas las
/// mesas posibles. `out[bote][jugador]`.
pub fn shares(sd: &Showdown) -> Vec<[f64; 10]> {
    let n = sd.holes.len();
    assert!(n <= 10 && sd.pots.len() <= 10 && sd.board.len() <= 5);
    let mut hole = [0; 10];
    for (m, h) in hole.iter_mut().zip(sd.holes) {
        *m = mask(h);
    }
    let tally = Tally { hole, n, pots: sd.pots };
    let board = mask(sd.board);
    let used = hole.iter().fold(board | sd.dead, |a, &b| a | b);
    let deck: Vec<Mask> = (0..52u8).map(bit).filter(|&b| used & b == 0).collect();
    let need = 5 - sd.board.len();

    let total = if need == 5 {
        preflop_by_ranks(&tally, &deck, used)
    } else {
        let mut acc = Acc::default();
        each_board(&deck, need, board, &mut |b| tally.count(b, &mut acc));
        acc
    };
    let boards = total.boards.max(1) as f64 * WHOLE as f64;
    let won = &total.won[..sd.pots.len()];
    won.iter().map(|w| std::array::from_fn(|i| w[i] as f64 / boards)).collect()
}

/// Antes del flop, sin recorrer una a una las 1,37 millones de mesas (o más).
///
/// Si ningún jugador puede ligar color, el resultado de una mesa depende solo de sus
/// rangos. Así que se cuenta cada combinación de rangos una vez (6.175 como mucho), con
/// el número de mesas que la tienen como peso. Luego se corrigen, una a una, las mesas
/// en las que alguien liga color: a esas se les quita lo que se contó por sus rangos y
/// se les pone lo que dan de verdad. Para ligar color hace falta que el palo esté al
/// menos `5 - (cartas de ese palo en la mano)` veces en la mesa: son pocas mesas.
/// El resultado es el mismo, al número, que recorriéndolas todas.
fn preflop_by_ranks(tally: &Tally, deck: &[Mask], used: Mask) -> Acc {
    let holes = &tally.hole[..tally.n];
    let hole_levels: Vec<Levels> = holes.iter().map(|&h| Levels::of(h)).collect();
    // Cartas libres de cada rango.
    let free: [u32; 13] =
        std::array::from_fn(|r| (0..4).filter(|s| used >> (s * 16 + r) & 1 == 0).count() as u32);

    let mut acc = Acc::default();
    let mut v = [0u32; 10];
    by_ranks(&free, 0, 5, Levels::default(), 1, &mut |board, weight| {
        for (x, h) in v.iter_mut().zip(&hole_levels) {
            *x = plain(board.plus_two(*h));
        }
        tally.add(&v, weight, &mut acc);
    });

    for suit in 0..4 {
        let in_suit = |m: Mask| (m >> (suit * 16)) as u32 & RANKS;
        let most = holes.iter().map(|&h| in_suit(h).count_ones()).max().unwrap_or(0);
        let (same, other): (Vec<Mask>, Vec<Mask>) = deck.iter().partition(|&&c| in_suit(c) != 0);
        for k in (5 - most as usize).max(3)..=5 {
            each_board(&same, k, 0, &mut |a| {
                each_board(&other, 5 - k, a, &mut |b| {
                    if !holes.iter().any(|&h| in_suit(b | h).count_ones() >= 5) {
                        return;
                    }
                    let mut rank_only = [0u32; 10];
                    for i in 0..tally.n {
                        v[i] = eval(b | holes[i]);
                        rank_only[i] = plain(Levels::of(b | holes[i]));
                    }
                    tally.add(&rank_only, -1, &mut acc);
                    tally.add(&v, 1, &mut acc);
                });
            });
        }
    }
    acc
}

/// Llama a `f` con cada combinación de `left` rangos desde `r` (cada uno como mucho
/// tantas veces como cartas libres tiene) y el número de mesas que la dan.
fn by_ranks(
    free: &[u32; 13],
    r: usize,
    left: usize,
    l: Levels,
    weight: i64,
    f: &mut impl FnMut(Levels, i64),
) {
    if left == 0 {
        return f(l, weight);
    }
    if r == 13 {
        return;
    }
    for m in 0..=left.min(free[r] as usize) {
        let ways = binomial(free[r] as i64, m as i64);
        let next = if m == 0 { l } else { l.with(r as u32, m) };
        by_ranks(free, r + 1, left - m, next, weight * ways, f);
    }
}

fn binomial(n: i64, k: i64) -> i64 {
    (0..k).fold(1, |acc, i| acc * (n - i) / (i + 1))
}

/// Llama a `f` con cada mesa que sale de añadir `need` cartas de `deck` a `base`.
/// Bucles escritos a mano: con recursión, el recorrido costaba más que evaluar.
#[inline]
fn each_board(deck: &[Mask], need: usize, base: Mask, f: &mut impl FnMut(Mask)) {
    let n = deck.len();
    match need {
        0 => f(base),
        1 => deck.iter().for_each(|&a| f(base | a)),
        2 => {
            for i in 0..n {
                let a = base | deck[i];
                deck[i + 1..].iter().for_each(|&b| f(a | b));
            }
        }
        3 => {
            for i in 0..n {
                let a = base | deck[i];
                for j in i + 1..n {
                    let b = a | deck[j];
                    deck[j + 1..].iter().for_each(|&c| f(b | c));
                }
            }
        }
        4 => {
            for i in 0..n {
                let a = base | deck[i];
                for j in i + 1..n {
                    let b = a | deck[j];
                    for k in j + 1..n {
                        let c = b | deck[k];
                        deck[k + 1..].iter().for_each(|&d| f(c | d));
                    }
                }
            }
        }
        _ => {
            for i in 0..n {
                each_board(&deck[i + 1..], need - 1, base | deck[i], f);
            }
        }
    }
}

struct Tally<'a> {
    hole: [Mask; 10],
    n: usize,
    pots: &'a [u16],
}

/// Mesas contadas y, por bote y jugador, cuántas veces de `WHOLE` lo gana. Con signo:
/// el recuento por rangos resta.
#[derive(Default)]
struct Acc {
    boards: i64,
    won: [[i64; 10]; 10],
}

impl Tally<'_> {
    #[inline]
    fn count(&self, board: Mask, acc: &mut Acc) {
        let mut v = [0u32; 10];
        for i in 0..self.n {
            v[i] = eval(board | self.hole[i]);
        }
        self.add(&v, 1, acc);
    }

    /// Reparte los botes según los valores `v`, contando la mesa `weight` veces.
    #[inline]
    fn add(&self, v: &[u32; 10], weight: i64, acc: &mut Acc) {
        acc.boards += weight;
        for (won, &pot) in acc.won.iter_mut().zip(self.pots) {
            let (mut best, mut who, mut m) = (0, 0u16, pot);
            while m != 0 {
                let i = m.trailing_zeros() as usize;
                m &= m - 1;
                if v[i] > best {
                    (best, who) = (v[i], 1 << i);
                } else if v[i] == best {
                    who |= 1 << i;
                }
            }
            let part = weight * (WHOLE / who.count_ones().max(1) as u64) as i64;
            while who != 0 {
                won[who.trailing_zeros() as usize] += part;
                who &= who - 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::{ENGLISH, parse_cards};

    fn cs(s: &str) -> Vec<u8> {
        let mut out = [0u8; 7];
        let n = parse_cards(ENGLISH, s.as_bytes(), &mut out);
        out[..n].to_vec()
    }

    fn ev(s: &str) -> u32 {
        eval(mask(&cs(s)))
    }

    #[test]
    fn orden_de_las_manos() {
        let order = [
            "2c 3d 4h 5s 7c 9d Jh", // carta alta
            "2c 2d 4h 5s 7c 9d Jh", // pareja
            "2c 2d 4h 4s 7c 9d Jh", // dobles
            "2c 2d 2h 5s 7c 9d Jh", // trío
            "Ac 2d 3h 4s 5c 9d Jh", // escalera al 5
            "2c 3d 4h 5s 6c 9d Jh", // escalera al 6
            "Tc Jd Qh Ks Ac 2d 2h", // escalera al as
            "2c 4c 6c 8c Tc Kd Kh", // color
            "2c 2d 2h 5s 5c 9d Jh", // full
            "2c 2d 2h 2s 7c 9d Jh", // póker
            "Ac 2c 3c 4c 5c 9d Jh", // escalera de color al 5
            "Tc Jc Qc Kc Ac 2d 2h", // real
        ];
        for w in order.windows(2) {
            assert!(ev(w[0]) < ev(w[1]), "{} debería perder con {}", w[0], w[1]);
        }
    }

    #[test]
    fn desempates() {
        // Kicker, segunda pareja, la mejor de tres parejas, trío doble, full.
        assert!(ev("Ac Ad Kh 9s 7c 4d 2h") > ev("Ac Ad Qh Js Tc 4d 2h"));
        assert!(ev("Kc Kd 9h 9s 2c 3d 4h") > ev("Kc Kd 8h 8s Ac Qd Jh"));
        assert_eq!(ev("Kc Kd 9h 9s 5c 5d 2h"), ev("Kc Kd 9h 9s 2c 2d 5h"));
        assert_eq!(ev("7c 7d 7h 3s 3c 3d 2h"), ev("7c 7d 7h 3s 3c 2d 2h"));
        assert!(ev("7c 7d 7h 3s 3c 8d 8h") > ev("7c 7d 7h 3s 3c 3d 2h"));
        // El sexto y séptimo no cuentan.
        assert_eq!(ev("Ac Kd Qh Js 9c 3d 2h"), ev("Ac Kd Qh Js 9c 4d 3h"));
        // Color: las cinco más altas del palo.
        assert_eq!(ev("Ac Kc 9c 7c 5c 3c 2d"), ev("Ac Kc 9c 7c 5c 2c 2d"));
        // Escalera de color por debajo de otra escalera más alta.
        assert!(ev("5c 6c 7c 8c 9c Td Jh") > ev("Ac Kd Qh Js Tc 2d 3h"));
    }

    fn equity(a: &str, b: &str, board: &str) -> f64 {
        let holes = [cs(a).try_into().unwrap(), cs(b).try_into().unwrap()];
        let board = cs(board);
        let sd = Showdown { holes: &holes, board: &board, dead: 0, pots: &[0b11] };
        shares(&sd)[0][0]
    }

    #[test]
    fn equity_conocida() {
        // AA contra KK de los mismos palos: el 82,64 % de siempre.
        assert!((equity("As Ah", "Ks Kh", "") - 0.8264).abs() < 0.0001);
        // En el turn: 8 outs de 44 para la escalera.
        let e = equity("9c 8c", "Ad Ah", "7d 6s 2h Kc");
        assert!((e - 8.0 / 44.0).abs() < 1e-9, "{e}");
        // Mismas cartas: siempre empate.
        assert!((equity("As Kd", "Ac Kh", "Qs Jd 2c") - 0.5).abs() < 0.03);
    }

    /// Evaluador lento y evidente: las 21 manos de cinco, clasificadas a mano.
    fn naive(c: &[u8]) -> (u8, Vec<u8>) {
        let mut best = (0, vec![]);
        for skip_a in 0..7 {
            for skip_b in skip_a + 1..7 {
                let five: Vec<u8> =
                    (0..7).filter(|&i| i != skip_a && i != skip_b).map(|i| c[i]).collect();
                best = best.max(five_value(&five));
            }
        }
        best
    }

    fn five_value(c: &[u8]) -> (u8, Vec<u8>) {
        let mut ranks: Vec<u8> = c.iter().map(|x| x / 4).collect();
        ranks.sort_unstable_by(|a, b| b.cmp(a));
        let flush = c.iter().all(|x| x % 4 == c[0] % 4);
        let mut distinct = ranks.clone();
        distinct.dedup();
        let straight = if distinct.len() == 5 && ranks[0] - ranks[4] == 4 {
            Some(ranks[0])
        } else if distinct == [12, 3, 2, 1, 0] {
            Some(3)
        } else {
            None
        };
        // Por número de repeticiones y luego por rango.
        let mut groups: Vec<(u8, u8)> = distinct
            .iter()
            .map(|&r| (ranks.iter().filter(|&&x| x == r).count() as u8, r))
            .collect();
        groups.sort_unstable_by(|a, b| b.cmp(a));
        let order: Vec<u8> = groups.iter().map(|g| g.1).collect();
        let shape: Vec<u8> = groups.iter().map(|g| g.0).collect();
        match (straight, flush, &shape[..]) {
            (Some(t), true, _) => (8, vec![t]),
            (_, _, [4, 1]) => (7, order),
            (_, _, [3, 2]) => (6, order),
            (_, true, _) => (5, ranks),
            (Some(t), _, _) => (4, vec![t]),
            (_, _, [3, 1, 1]) => (3, order),
            (_, _, [2, 2, 1]) => (2, order),
            (_, _, [2, 1, 1, 1]) => (1, order),
            _ => (0, ranks),
        }
    }

    #[test]
    fn igual_que_un_evaluador_evidente() {
        // Pseudoaleatorio con semilla fija: siempre las mismas manos.
        let mut seed = 0x9e3779b97f4a7c15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut deal = || {
            let mut used = 0u64;
            let mut c = Vec::new();
            while c.len() < 7 {
                let x = (next() % 52) as u8;
                if used >> x & 1 == 0 {
                    used |= 1 << x;
                    c.push(x);
                }
            }
            c
        };
        for _ in 0..30_000 {
            let (a, b) = (deal(), deal());
            let fast = eval(mask(&a)).cmp(&eval(mask(&b)));
            assert_eq!(fast, naive(&a).cmp(&naive(&b)), "{a:?} contra {b:?}");
        }
    }

    /// El recorrido de siempre, mesa a mesa: la referencia.
    fn every_board(sd: &Showdown) -> Acc {
        let mut hole = [0; 10];
        for (m, h) in hole.iter_mut().zip(sd.holes) {
            *m = mask(h);
        }
        let tally = Tally { hole, n: sd.holes.len(), pots: sd.pots };
        let used = hole.iter().fold(sd.dead, |a, &b| a | b);
        let deck: Vec<Mask> = (0..52u8).map(bit).filter(|&b| used & b == 0).collect();
        let mut acc = Acc::default();
        each_board(&deck, 5, 0, &mut |b| tally.count(b, &mut acc));
        acc
    }

    fn by_ranks_of(sd: &Showdown) -> Acc {
        let mut hole = [0; 10];
        for (m, h) in hole.iter_mut().zip(sd.holes) {
            *m = mask(h);
        }
        let tally = Tally { hole, n: sd.holes.len(), pots: sd.pots };
        let used = hole.iter().fold(sd.dead, |a, &b| a | b);
        let deck: Vec<Mask> = (0..52u8).map(bit).filter(|&b| used & b == 0).collect();
        preflop_by_ranks(&tally, &deck, used)
    }

    #[test]
    fn preflop_por_rangos_igual_que_mesa_a_mesa() {
        let mut seed = 0x2545f4914f6cdd1du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        // Manos a propósito: parejas, mismo palo, cartas repetidas de rango, y al azar.
        let fixed: [&[&str]; 4] = [
            &["As Ah", "Ks Kh", "Qs Qh"],
            &["Ah Kh", "Qh Jh", "Th 9h", "8h 7h"],
            &["Ac Ad", "Ah Kd", "Kc Ks"],
            &["2c 2d", "2h 3c", "3d 3h", "4s 4c"],
        ];
        let mut cases: Vec<(Vec<[u8; 2]>, Mask)> = fixed
            .iter()
            .map(|c| (c.iter().map(|h| cs(h).try_into().unwrap()).collect(), 0))
            .collect();
        for i in 0..12 {
            let players = 2 + i % 5;
            let mut used = 0u64;
            let mut take = || loop {
                let c = (next() % 52) as u8;
                if used & bit(c) == 0 {
                    used |= bit(c);
                    return c;
                }
            };
            let holes: Vec<[u8; 2]> = (0..players).map(|_| [take(), take()]).collect();
            let dead = if i % 3 == 0 { bit(take()) | bit(take()) } else { 0 };
            cases.push((holes, dead));
        }
        for (holes, dead) in &cases {
            let all = (1u16 << holes.len()) - 1;
            let pots = [all, all & !1, 0b11];
            let sd = Showdown { holes, board: &[], dead: *dead, pots: &pots[..holes.len().min(3)] };
            let (a, b) = (every_board(&sd), by_ranks_of(&sd));
            assert_eq!(a.boards, b.boards, "{holes:?}");
            assert_eq!(a.won, b.won, "{holes:?}");
        }
    }

    #[test]
    fn botes_laterales() {
        // El corto solo opta al principal.
        let holes = [
            cs("As Ah").try_into().unwrap(),
            cs("Ks Kh").try_into().unwrap(),
            cs("Qs Qh").try_into().unwrap(),
        ];
        let board = cs("2c 7d 9h");
        let sd = Showdown { holes: &holes, board: &board, dead: 0, pots: &[0b111, 0b110] };
        let s = shares(&sd);
        assert!(s[0].iter().sum::<f64>() > 0.999 && s[1].iter().sum::<f64>() > 0.999);
        assert_eq!(s[1][0], 0.0);
        assert!(s[1][1] > s[0][1]);
    }
}

#[cfg(test)]
mod medir_eval {
    use super::*;
    /// `cargo test --release -p yap-core --lib -- ns_por_mano --ignored --nocapture`
    #[test]
    #[ignore]
    fn ns_por_mano() {
        let mut seed = 12345u64;
        let hands: Vec<Mask> = (0..1_000_000)
            .map(|_| {
                let mut m: Mask = 0;
                while m.count_ones() < 7 {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    m |= bit((seed % 52) as u8);
                }
                m
            })
            .collect();
        let t = std::time::Instant::now();
        let mut acc = 0u64;
        for _ in 0..10 {
            for &m in &hands {
                acc = acc.wrapping_add(eval(std::hint::black_box(m)) as u64);
            }
        }
        println!("{:.1} ns por mano ({acc})", t.elapsed().as_nanos() as f64 / 1e7);
    }

    /// `cargo test --release -p yap-core --lib -- ms_preflop --ignored --nocapture`
    #[test]
    #[ignore]
    fn ms_preflop() {
        use crate::cards::{ENGLISH, parse_cards};
        let cs = |s: &str| {
            let mut out = [0u8; 2];
            parse_cards(ENGLISH, s.as_bytes(), &mut out);
            out
        };
        for hands in [
            &["As Kd", "Qh Qc", "Jh Ts"][..],
            &["As Ks", "Qh Qc", "Jh Ts", "9d 9c"],
            &["Ah Kd", "7c 2d", "Th 9h", "5s 5d", "Ac Qc", "Jd Js"],
        ] {
            let holes: Vec<[u8; 2]> = hands.iter().map(|h| cs(h)).collect();
            let all = (1u16 << holes.len()) - 1;
            let sd = Showdown { holes: &holes, board: &[], dead: 0, pots: &[all] };
            let t = std::time::Instant::now();
            let reps = 20;
            for _ in 0..reps {
                std::hint::black_box(shares(&sd));
            }
            println!(
                "{} jugadores: {:.2} ms",
                holes.len(),
                t.elapsed().as_secs_f64() * 1e3 / reps as f64
            );
        }
    }
}
