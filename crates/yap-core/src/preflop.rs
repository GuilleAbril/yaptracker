//! Equity exacta de todos los enfrentamientos preflop de dos manos.
//!
//! Recorrer las 1.712.304 mesas posibles cuesta decenas de milisegundos, y en una
//! base grande hay miles de all-in preflop. Pero el resultado solo depende de las
//! cuatro cartas, y no cambia si se intercambian los palos entre sí. Así quedan
//! unas decenas de miles de enfrentamientos distintos: se calculan una vez
//! (`yap preflop-table`) y la tabla va dentro del programa.
//!
//! `preflop.bin`: pares `(clave, valor)` de `u32` en little-endian, ordenados por
//! clave. El valor son medios puntos de la primera mano: 2 por mesa ganada y 1 por
//! empate, sobre `2 * BOARDS`. Es exacto.

use crate::eval::{self, Mask, bit};
use rayon::prelude::*;

static TABLE: &[u8] = include_bytes!("preflop.bin");

/// Mesas posibles con cuatro cartas fuera: C(48, 5).
pub const BOARDS: u32 = 1_712_304;

/// Las 24 formas de reordenar los palos.
const PERMS: [[u8; 4]; 24] = {
    let mut out = [[0u8; 4]; 24];
    let mut n = 0;
    let mut a = 0;
    while a < 4 {
        let mut b = 0;
        while b < 4 {
            let mut c = 0;
            while c < 4 {
                if a != b && a != c && b != c {
                    out[n] = [a, b, c, 6 - a - b - c];
                    n += 1;
                }
                c += 1;
            }
            b += 1;
        }
        a += 1;
    }
    out
};

/// Clave común a todos los enfrentamientos equivalentes, y si en ella las manos van
/// al revés que en la pregunta.
pub fn key(a: [u8; 2], b: [u8; 2]) -> (u32, bool) {
    let pack = |x: [u8; 2], y: [u8; 2]| {
        let (x0, x1) = (x[0].max(x[1]), x[0].min(x[1]));
        let (y0, y1) = (y[0].max(y[1]), y[0].min(y[1]));
        (x0 as u32) << 18 | (x1 as u32) << 12 | (y0 as u32) << 6 | y1 as u32
    };
    let mut best = (u32::MAX, false);
    for p in &PERMS {
        let m = |c: u8| (c & !3) | p[(c & 3) as usize];
        let (x, y) = ([m(a[0]), m(a[1])], [m(b[0]), m(b[1])]);
        best = best.min((pack(x, y), false)).min((pack(y, x), true));
    }
    best
}

fn entry(i: usize) -> (u32, u32) {
    let w = |at: usize| u32::from_le_bytes(TABLE[at..at + 4].try_into().unwrap_or_default());
    (w(i * 8), w(i * 8 + 4))
}

/// Equity de `a` contra `b` antes del flop (los empates cuentan la mitad), o `None`
/// si la tabla no la tiene.
pub fn equity(a: [u8; 2], b: [u8; 2]) -> Option<f64> {
    let (k, swapped) = key(a, b);
    let n = TABLE.len() / 8;
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let mid = (lo + hi) / 2;
        let (kk, v) = entry(mid);
        if kk == k {
            let e = v as f64 / (2.0 * BOARDS as f64);
            return Some(if swapped { 1.0 - e } else { e });
        }
        if kk < k { lo = mid + 1 } else { hi = mid }
    }
    None
}

/// Todas las claves distintas, ordenadas.
pub fn all_keys() -> Vec<u32> {
    let holes: Vec<[u8; 2]> = (0..52u8).flat_map(|x| (0..x).map(move |y| [x, y])).collect();
    let mut keys: Vec<u32> = holes
        .par_iter()
        .flat_map_iter(|&a| {
            holes
                .iter()
                .filter(move |b| !b.contains(&a[0]) && !b.contains(&a[1]))
                .map(move |&b| key(a, b).0)
        })
        .collect();
    keys.par_sort_unstable();
    keys.dedup();
    keys
}

/// Medios puntos de la primera mano de una clave, recorriendo todas las mesas.
pub fn compute(k: u32) -> u32 {
    let c = |shift: u32| (k >> shift & 63) as u8;
    let (a, b) = (bit(c(18)) | bit(c(12)), bit(c(6)) | bit(c(0)));
    let deck: Vec<Mask> = (0..52u8).map(bit).filter(|&x| (a | b) & x == 0).collect();
    let mut points = 0u32;
    let n = deck.len();
    for i in 0..n {
        let m1 = deck[i];
        for j in i + 1..n {
            let m2 = m1 | deck[j];
            for k in j + 1..n {
                let m3 = m2 | deck[k];
                for l in k + 1..n {
                    let m4 = m3 | deck[l];
                    for &x in &deck[l + 1..] {
                        let board = m4 | x;
                        let (va, vb) = (eval::eval(board | a), eval::eval(board | b));
                        points += 2 * (va > vb) as u32 + (va == vb) as u32;
                    }
                }
            }
        }
    }
    points
}

/// La tabla entera, lista para guardar en `preflop.bin`. `progress` recibe cuántas
/// claves van hechas.
pub fn build(progress: impl Fn(usize, usize) + Sync) -> Vec<u8> {
    let keys = all_keys();
    let done = std::sync::atomic::AtomicUsize::new(0);
    let values: Vec<u32> = keys
        .par_iter()
        .map(|&k| {
            let v = compute(k);
            let d = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            if d.is_multiple_of(500) {
                progress(d, keys.len());
            }
            v
        })
        .collect();
    keys.iter()
        .zip(values)
        .flat_map(|(k, v)| k.to_le_bytes().into_iter().chain(v.to_le_bytes()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::{ENGLISH, parse_cards};
    use crate::eval::{Showdown, shares};

    fn two(s: &str) -> [u8; 2] {
        let mut o = [0u8; 2];
        parse_cards(ENGLISH, s.as_bytes(), &mut o);
        o
    }

    #[test]
    fn misma_clave_si_solo_cambian_los_palos() {
        let (k1, s1) = key(two("As Ah"), two("Ks Kh"));
        let (k2, s2) = key(two("Ad Ac"), two("Kd Kc"));
        assert_eq!((k1, s1), (k2, s2));
        let (k3, s3) = key(two("Ks Kh"), two("As Ah"));
        assert_eq!(k3, k1);
        assert_ne!(s3, s1);
        assert_ne!(key(two("As Ah"), two("Kd Kc")).0, k1);
    }

    #[test]
    fn la_tabla_coincide_con_recorrer_las_mesas() {
        if TABLE.is_empty() {
            return; // aún sin generar
        }
        assert_eq!(TABLE.len() / 8, all_keys().len(), "la tabla no tiene todas las claves");
        for (a, b) in
            [("As Ah", "Ks Kh"), ("7c 2d", "Ah Kh"), ("Td 9d", "Jc Js"), ("5s 4s", "5h 4h")]
        {
            let (a, b) = (two(a), two(b));
            let direct =
                shares(&Showdown { holes: &[a, b], board: &[], dead: 0, pots: &[3] })[0][0];
            let table = equity(a, b).expect("en la tabla");
            assert!((direct - table).abs() < 1e-12, "{direct} {table}");
            assert!((equity(b, a).unwrap() - (1.0 - table)).abs() < 1e-12);
        }
    }
}
