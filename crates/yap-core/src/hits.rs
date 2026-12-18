//! Qué liga cada mano con la mesa, como en Flopzilla: una jugada hecha (la mejor, una
//! sola por mano) y los proyectos que tenga (varios a la vez).
//!
//! Solo cuenta lo que ponen las cartas del jugador: con la mesa doblada, AQ no tiene
//! «dobles parejas», sino lo que tenga con sus cartas (as alto). Con 5 cartas en la
//! mesa no hay proyectos.

use crate::eval::{self, Mask};

/// Jugadas hechas, de mejor a peor. El número es el de `Hit::made`.
pub const MADE: [(&str, &str); 15] = [
    ("Escalera de color", "Escalera de color con alguna de sus cartas"),
    ("Póker", "Cuatro iguales con alguna de sus cartas"),
    ("Full", "Full con alguna de sus cartas"),
    ("Color", "Color con alguna de sus cartas"),
    ("Escalera", "Escalera con alguna de sus cartas"),
    ("Set", "Pareja en mano y una tercera en la mesa"),
    ("Trío", "Una de sus cartas y una pareja de la mesa"),
    ("Dobles parejas", "Sus dos cartas emparejan dos de la mesa"),
    ("Pareja por encima", "Pareja en mano más alta que toda la mesa (overpair)"),
    ("Pareja alta", "Empareja la carta más alta de la mesa (top pair)"),
    (
        "Pareja en mano por debajo",
        "Pareja en mano por debajo de la carta alta de la mesa y por encima de la segunda",
    ),
    ("Pareja media", "Empareja la segunda carta de la mesa"),
    ("Pareja baja", "Empareja una carta más baja, o pareja en mano por debajo de la segunda"),
    ("As alto", "Nada, pero con un as"),
    ("Nada", "Ni pareja ni as"),
];

/// Proyectos: el bit `1 << i` de `Hit::draws`.
pub const DRAWS: [(&str, &str); 7] = [
    ("Proyecto de color", "Cuatro cartas del mismo palo, con alguna suya"),
    ("Proyecto de color al as", "Proyecto de color con la carta más alta que queda de ese palo"),
    ("Escalera abierta", "Dos o más números le dan escalera (8 outs o más)"),
    ("Escalera por dentro", "Un solo número le da escalera (4 outs)"),
    ("Color y escalera", "Proyecto de color y de escalera a la vez"),
    ("Color por detrás", "Solo en el flop: tres del mismo palo, con alguna suya"),
    ("Dos cartas por encima", "Sin pareja, y sus dos cartas más altas que la mesa"),
];

pub const FLUSH_DRAW: u8 = 1 << 0;
pub const NUT_FLUSH_DRAW: u8 = 1 << 1;
pub const OPEN_ENDED: u8 = 1 << 2;
pub const GUTSHOT: u8 = 1 << 3;
pub const COMBO_DRAW: u8 = 1 << 4;
pub const BACKDOOR_FLUSH: u8 = 1 << 5;
pub const OVERCARDS: u8 = 1 << 6;

/// Lo que liga una mano: índice en `MADE` y bits de `DRAWS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub made: u8,
    pub draws: u8,
}

// Categorías de `eval` (los 6 bits altos del valor).
const STRAIGHT: u32 = 4;
const FLUSH: u32 = 5;
const FULL_HOUSE: u32 = 6;
const QUADS: u32 = 7;
const STRAIGHT_FLUSH: u32 = 8;

const ACE: u8 = 12;

/// Carta más alta de la mejor escalera de unos rangos (máscara de 13 bits), más uno; 0
/// si no hay. El as también vale como uno.
fn straight_top(ranks: u32) -> u32 {
    let x = ranks << 1 | (ranks >> 12 & 1);
    let y = x & x >> 1 & x >> 2 & x >> 3 & x >> 4;
    if y == 0 { 0 } else { 32 - y.leading_zeros() }
}

fn ranks_of(m: Mask) -> u32 {
    (m | m >> 16 | m >> 32 | m >> 48) as u32 & 0x1fff
}

fn suit_of(m: Mask, s: u8) -> u32 {
    (m >> (s as u32 * 16)) as u32 & 0x1fff
}

/// Qué liga `hole` con `board` (3 a 5 cartas, sin repetir ninguna).
pub fn classify(hole: [u8; 2], board: &[u8]) -> Hit {
    let (bm, hm) = (eval::mask(board), eval::mask(&hole));
    let all = bm | hm;
    let (v, bv) = (eval::eval(all), eval::eval(bm));
    let (cat, bcat) = (v >> 26, bv >> 26);

    // Rangos de la mesa: cuántas veces sale cada uno y los distintos, de mayor a menor.
    let mut count = [0u8; 13];
    for &c in board {
        count[c as usize / 4] += 1;
    }
    let distinct: Vec<u8> = (0..13u8).rev().filter(|&r| count[r as usize] > 0).collect();
    let (top, second) = (distinct[0], distinct.get(1).copied());
    let (a, b) = ((hole[0] / 4).max(hole[1] / 4), (hole[0] / 4).min(hole[1] / 4));

    // Lo de escalera para arriba, si sus cartas lo mejoran: la mesa sola no cuenta.
    let improves =
        cat > bcat || (v > bv && matches!(cat, STRAIGHT | FLUSH | FULL_HOUSE | STRAIGHT_FLUSH));
    let made = if cat >= STRAIGHT && improves {
        match cat {
            STRAIGHT_FLUSH => 0,
            QUADS => 1,
            FULL_HOUSE => 2,
            FLUSH => 3,
            _ => 4,
        }
    } else if a == b {
        match count[a as usize] {
            1.. => 5,
            0 if a > top => 8,
            0 if second.is_none_or(|s| a > s) => 10,
            _ => 12,
        }
    } else {
        let (ca, cb) = (count[a as usize], count[b as usize]);
        if ca >= 2 || cb >= 2 {
            6
        } else if ca == 1 && cb == 1 {
            7
        } else if ca == 1 || cb == 1 {
            let p = if ca == 1 { a } else { b };
            if p == top {
                9
            } else if Some(p) == second {
                11
            } else {
                12
            }
        } else if a == ACE {
            13
        } else {
            14
        }
    };

    let mut draws = 0;
    if board.len() < 5 {
        if made > 3 {
            // Color: cuatro de un palo con alguna suya; al as si tiene la más alta que queda.
            for s in 0..4 {
                let (bs, hs) = (suit_of(bm, s), suit_of(hm, s));
                let n = (bs | hs).count_ones();
                if hs != 0 && n == 4 {
                    draws |= FLUSH_DRAW;
                    let best = (0..13).rev().find(|&r| bs >> r & 1 == 0).unwrap_or(0);
                    if hs >> best & 1 != 0 {
                        draws |= NUT_FLUSH_DRAW;
                    }
                } else if hs != 0 && n == 3 && board.len() == 3 {
                    draws |= BACKDOOR_FLUSH;
                }
            }
            if draws & FLUSH_DRAW != 0 {
                draws &= !BACKDOOR_FLUSH;
            }
        }
        if made > 4 {
            // Escalera: números que se la darían, mejor que la que haría la mesa sola.
            let (r, br) = (ranks_of(all), ranks_of(bm));
            let outs =
                (0..13).filter(|&x| straight_top(r | 1 << x) > straight_top(br | 1 << x)).count();
            draws |= match outs {
                0 => 0,
                1 => GUTSHOT,
                _ => OPEN_ENDED,
            };
        }
        if draws & FLUSH_DRAW != 0 && draws & (OPEN_ENDED | GUTSHOT) != 0 {
            draws |= COMBO_DRAW;
        }
    }
    if made >= 13 && b > top {
        draws |= OVERCARDS;
    }
    Hit { made, draws }
}

/// Lo que liga cada una de las 1.326 manos (por `equity::combo_index`), o `None` si
/// choca con la mesa o con las cartas muertas.
pub fn table(board: &[u8], dead: &[u8]) -> Vec<Option<Hit>> {
    let used = eval::mask(board) | eval::mask(dead);
    (0..crate::equity::COMBOS)
        .map(|i| {
            let hole = crate::equity::combo_cards(i);
            (eval::mask(&hole) & used == 0).then(|| classify(hole, board))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::equity::parse_cards;

    fn hit(hole: &str, board: &str) -> (&'static str, Vec<&'static str>) {
        let h = parse_cards(hole).unwrap();
        let r = classify([h[0], h[1]], &parse_cards(board).unwrap());
        let draws =
            (0..DRAWS.len()).filter(|i| r.draws >> i & 1 != 0).map(|i| DRAWS[i].0).collect();
        (MADE[r.made as usize].0, draws)
    }

    #[test]
    fn jugadas_hechas() {
        assert_eq!(hit("AsKd", "Kh7c2d").0, "Pareja alta");
        assert_eq!(hit("7s6s", "Kh7c2d").0, "Pareja media");
        assert_eq!(hit("2s3s", "Kh7c2d").0, "Pareja baja");
        assert_eq!(hit("AhAd", "Kh7c2d").0, "Pareja por encima");
        assert_eq!(hit("QhQd", "Kh7c2d").0, "Pareja en mano por debajo");
        assert_eq!(hit("5h5d", "Kh7c2d").0, "Pareja baja");
        assert_eq!(hit("7h7d", "Kh7c2d").0, "Set");
        assert_eq!(hit("Ks7s", "Kh7c2d").0, "Dobles parejas");
        assert_eq!(hit("KsQd", "KhKc2d").0, "Trío");
        assert_eq!(hit("AsQd", "KhKc2d").0, "As alto");
        assert_eq!(hit("JsTd", "KhKc2d").0, "Nada");
        assert_eq!(hit("8s9s", "5h6c7d").0, "Escalera");
        assert_eq!(hit("AsJs", "Ks7s2s").0, "Color");
        assert_eq!(hit("2h2d", "2s7c7d").0, "Full");
        assert_eq!(hit("7h7s", "2s7c7d").0, "Póker");
        assert_eq!(hit("8s9s", "5s6s7s").0, "Escalera de color");
        // La escalera es de la mesa: AK no tiene nada que no tengan todos.
        assert_eq!(hit("AhKd", "5h6c7d8s9c").0, "As alto");
        // Pero con una más alta, sí.
        assert_eq!(hit("Th2d", "5h6c7d8s9c").0, "Escalera");
    }

    #[test]
    fn proyectos() {
        assert_eq!(hit("AsJs", "Ks7s2d").1, ["Proyecto de color", "Proyecto de color al as"]);
        assert_eq!(hit("QsJs", "Ks7s2d").1, ["Proyecto de color"]);
        assert_eq!(hit("9h8d", "Ts7c2d").1, ["Escalera abierta"]);
        assert_eq!(hit("9h6d", "Ts7c2d").1, ["Escalera por dentro"]);
        assert_eq!(
            hit("9s8s", "Ts7s2d").1,
            ["Proyecto de color", "Escalera abierta", "Color y escalera"]
        );
        assert_eq!(hit("AhQh", "7h5c2d").1, ["Color por detrás", "Dos cartas por encima"]);
        // En el turn ya no hay color por detrás, y en el river no hay proyectos.
        assert_eq!(hit("AhQh", "7h5c2d9s").1, ["Dos cartas por encima"]);
        assert!(hit("9h8d", "Ts7c2d3s4h").1.is_empty());
        // Escalera de la rueda: A2 con 3 4 en la mesa.
        assert_eq!(hit("Ah2d", "3s4cKd").1, ["Escalera por dentro"]);
    }

    #[test]
    fn manos_que_chocan() {
        let t = table(&parse_cards("AsKd7c").unwrap(), &parse_cards("2h").unwrap());
        assert_eq!(t.len(), 1326);
        // Ni las que llevan carta de la mesa ni las que llevan la muerta.
        assert_eq!(t.iter().filter(|h| h.is_none()).count(), 1326 - 1128);
    }
}
