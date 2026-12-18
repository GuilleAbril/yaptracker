//! EV all-in: lo que habría ganado cada jugador si, cuando se acabaron las
//! decisiones con cartas por salir, los botes se hubieran repartido según su equity.
//!
//! El momento es la primera acción tras la cual ya nadie puede decidir nada: todos
//! los que siguen en la mano están all-in salvo, como mucho, uno que ya ha puesto lo
//! mismo o más que cualquiera de ellos. Si eso ocurre antes del river y se conocen
//! las cartas de todos los que siguen, se reparte cada bote (con los laterales) por
//! la equity exacta. La comisión se descuenta de los botes disputados en la misma
//! proporción que se cobró.

use crate::eval::{self, Showdown};
use crate::hand::{Hand, Street};
use crate::preflop;

/// Resultado esperado de una mano con all-in.
#[derive(Clone, Debug, PartialEq)]
pub struct AllIn {
    /// Calle en la que se acabaron las decisiones.
    pub street: Street,
    /// Ganancia esperada de cada asiento (como `Seat::net`, en la misma unidad).
    pub net: Vec<i64>,
    /// Equity de cada asiento en el bote principal, de 0 a 1; 0 si no optaba.
    pub equity: Vec<f64>,
}

/// Cartas de la mesa ya vistas en cada calle.
const SEEN: [usize; 4] = [0, 3, 4, 5];

/// Si la mano tiene all-in con cartas por salir. Barato: no reparte nada.
pub fn wanted(h: &Hand) -> bool {
    closed_at(h).is_some_and(|s| s < Street::River)
}

pub fn all_in(h: &Hand) -> Option<AllIn> {
    let street = closed_at(h)?;
    if street == Street::River {
        return None;
    }
    let n = h.seats.len();
    let live: Vec<usize> = (0..n).filter(|&i| h.seats[i].active && !h.seats[i].folded).collect();
    let holes: Vec<[u8; 2]> = live.iter().map(|&i| h.seats[i].cards).collect();
    if live.len() < 2 || holes.iter().flatten().any(|&c| c >= 52) {
        return None;
    }
    let board = &h.board[..SEEN[street as usize]];
    if board.iter().any(|&c| c >= 52) {
        return None;
    }
    // Las cartas que enseñó quien ya se retiró sí pueden salir: se reparte como si no
    // se conocieran, igual que PT4 y que la tabla preflop.
    let dead = 0;

    // Lo muerto (parte muerta de una ciega, antes) no es apuesta de nadie: va al
    // bote principal.
    let mut dead_money = vec![0i64; n];
    for a in &h.actions {
        dead_money[a.seat as usize] += a.dead;
    }
    let total: Vec<i64> = h.seats.iter().map(|s| s.put - s.returned).collect();
    let put: Vec<i64> = (0..n).map(|i| total[i] - dead_money[i]).collect();
    let mut levels: Vec<i64> = live.iter().map(|&i| put[i]).collect();
    levels.sort_unstable();
    levels.dedup();
    let (mut pots, mut amounts, mut prev) = (Vec::new(), Vec::new(), 0);
    for (k, &level) in levels.iter().enumerate() {
        let top = k + 1 == levels.len();
        let amount: i64 = put
            .iter()
            .map(|&p| if top { p.max(prev) - prev } else { p.clamp(prev, level) - prev })
            .sum();
        let who = live
            .iter()
            .enumerate()
            .filter(|&(_, &i)| put[i] >= level)
            .fold(0u16, |m, (j, _)| m | 1 << j);
        pots.push(who);
        // Lo que pone la sala, también al principal.
        amounts.push(amount + if k == 0 { dead_money.iter().sum::<i64>() + h.bonus } else { 0 });
        prev = level;
    }

    // La comisión sale de lo disputado; lo que solo puede ganar uno vuelve entero.
    let disputed: i64 =
        pots.iter().zip(&amounts).filter(|(w, _)| w.count_ones() > 1).map(|(_, a)| a).sum();
    let won: i64 = h.seats.iter().map(|s| s.won).sum();
    let alone = amounts.iter().sum::<i64>() - disputed;
    let keep =
        if disputed > 0 { ((won - alone) as f64 / disputed as f64).clamp(0.0, 1.0) } else { 1.0 };

    let shares = match (street, &holes[..]) {
        // Dos manos antes del flop: de la tabla.
        (Street::Preflop, &[a, b]) if let Some(e) = preflop::equity(a, b) => pots
            .iter()
            .map(|&who| {
                let mut s = [0.0; 10];
                match who {
                    0b11 => (s[0], s[1]) = (e, 1.0 - e),
                    _ => s[who.trailing_zeros() as usize] = 1.0,
                }
                s
            })
            .collect(),
        _ => eval::shares(&Showdown { holes: &holes, board, dead, pots: &pots }),
    };
    let mut net: Vec<i64> = h.seats.iter().map(|s| s.net()).collect();
    let mut equity = vec![0.0; n];
    for (j, &i) in live.iter().enumerate() {
        let mut expected = 0.0;
        for ((share, &who), &amount) in shares.iter().zip(&pots).zip(&amounts) {
            let factor = if who.count_ones() > 1 { keep } else { 1.0 };
            expected += share[j] * amount as f64 * factor;
        }
        net[i] = expected.round() as i64 - total[i];
        equity[i] = shares[0][j];
    }
    Some(AllIn { street, net, equity })
}

/// Calle de la acción tras la que ya nadie podía decidir, o `None` si no la hubo.
fn closed_at(h: &Hand) -> Option<Street> {
    let n = h.seats.len();
    let mut put = [0i64; 10]; // todo lo puesto
    let mut live_put = [0i64; 10]; // sin la parte muerta de las ciegas
    let mut folded = [false; 10];
    for i in 0..n {
        folded[i] = !h.seats[i].active;
    }
    for (k, a) in h.actions.iter().enumerate() {
        let s = a.seat as usize;
        put[s] += a.amount;
        live_put[s] += a.amount - a.dead;
        folded[s] |= a.act == crate::hand::Act::Fold;
        if a.act.is_post() {
            continue;
        }
        let live = (0..n).filter(|&i| !folded[i]);
        let open: Vec<usize> = live.clone().filter(|&i| put[i] < h.seats[i].stack).collect();
        let most = live.clone().map(|i| live_put[i]).max().unwrap_or(0);
        let done = live.count() >= 2
            && match open[..] {
                [] => true,
                [one] => live_put[one] >= most,
                _ => false,
            };
        if done {
            // Si después alguien vuelve a actuar es que no estaba acabado.
            return h.actions[k + 1..].iter().all(|b| b.act.is_post()).then_some(a.street);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    // Mano inventada con el formato de 888: all-in preflop de dos; la ciega pequeña
    // se retira y su dinero queda en el bote.
    const PREFLOP: &str = "\
***** 888.es Hand History for Game 1000 *****
0,05 €/0,10 € Blinds No Limit Holdem - *** 01 02 2026 10:00:00
Table Prueba 6 Max (Real Money)
Seat 1 is the button
Total number of players : 3
Seat 1: Ana ( 10 € )
Seat 2: Berta ( 10 € )
Seat 3: Carla ( 8 € )
Berta posts small blind [0,05 €]
Carla posts big blind [0,10 €]
** Dealing down cards **
Dealt to Ana [ Ah, As ]
Ana raises [10 €]
Berta folds
Carla calls [7,90 €]
** Dealing flop ** [ 2c, 7d, 9h ]
** Dealing turn ** [ Kc ]
** Dealing river ** [ Kd ]
** Summary **
Ana shows [ Ah, As ]
Carla shows [ Ks, Kh ]
Carla collected [ 15,30 € ]
";

    #[test]
    fn all_in_preflop() {
        let h = parse::parse(PREFLOP.as_bytes()).expect("mano válida");
        let a = all_in(&h).expect("hay all-in");
        assert_eq!(a.street, Street::Preflop);
        // Ana pierde 8 € de verdad; con un 82,64 % esperaba ganar.
        assert_eq!(h.seats[0].net(), -800);
        let pot: f64 = 1530.0; // 8 + 8 + 0,05 de Berta, menos 0,75 de comisión
        let ana = (0.8264 * pot - 800.0).round() as i64;
        assert!((a.net[0] - ana).abs() <= 2, "{} frente a {ana}", a.net[0]);
        assert_eq!(a.net[1], -5);
        // Lo esperado suma lo mismo que lo real.
        let real: i64 = h.seats.iter().map(|s| s.net()).sum();
        assert!((a.net.iter().sum::<i64>() - real).abs() <= 1);
    }
}
