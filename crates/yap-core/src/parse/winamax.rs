//! Winamax: mesas, rápidas (Go Fast, Escape, Hold-up) y torneos (Expresso entre ellos).
//! El formato está en `docs/formatos-salas.md`.
//!
//! - Sin dos puntos tras el nick, y la hora en UTC: se pasa a la de aquí.
//! - No hay línea para la apuesta que nadie igualó: va dentro de lo cobrado.
//! - Una ciega pequeña `out of position` es dinero muerto, pero el «to» de la subida de
//!   ese jugador antes del flop la cuenta.
//! - En la lista de asientos salen también los ausentes; no llegan a actuar.

use super::{Lines, amount, date, number, parens_seat, stakes, stars};
use crate::hand::{Act, Hand, HandError, Site, Street};
use memchr::memmem;

/// Si la línea es la cabecera de una mano (y no la de un resumen de torneo).
pub(super) fn header(line: &[u8]) -> bool {
    line.starts_with(b"Winamax Poker - ") && memmem::find(line, ID).is_some()
}

const ID: &[u8] = b" - HandId: #";

pub(super) fn parse<'a>(title: &'a [u8], mut lines: Lines<'a>) -> Result<Hand<'a>, HandError> {
    // El nombre del torneo va antes y puede decir cualquier cosa: se mira desde el final.
    let at = memmem::rfind(title, ID).ok_or(HandError::BadHeader)?;
    let (kind, rest) = (&title[b"Winamax Poker - ".len()..at], &title[at + ID.len()..]);
    let mut h = Hand::new(Site::Winamax, game_no(rest).ok_or(HandError::BadHeader)?);
    let game = memmem::find(rest, b" - Holdem no limit (").ok_or(HandError::Unsupported)?;
    let rest = &rest[game + 3..];
    h.tourney = kind.starts_with(b"Tournament");
    h.snap = !h.tourney && !kind.starts_with(b"CashGame");
    let unit = if h.tourney { 100 } else { 1 };
    let money = |s: &[u8]| amount(s).map(|v| v / unit).ok_or(HandError::BadHeader);
    let (sb, bb) = stakes(rest).ok_or(HandError::BadHeader)?;
    (h.sb, h.bb) = (sb / unit, bb / unit);
    h.time = date(rest).ok_or(HandError::BadHeader)?;
    if rest.ends_with(b"UTC") {
        h.time = super::spain(h.time);
    }

    let table = lines.next().ok_or(HandError::Incomplete)?;
    stars::table_line(&mut h, table);

    let mut rake = None;
    let mut summary = false;
    // Lo que cada uno ha puesto de ciega pequeña muerta.
    let mut dead_sb = [0i64; 10];
    for line in lines {
        if line.starts_with(b"*** ") {
            summary |= line.starts_with(b"*** SUMMARY");
            stars::street(&mut h, line);
            continue;
        }
        if summary {
            if line.starts_with(b"Total pot") {
                rake = Some(match memmem::rfind(line, b"Rake ") {
                    Some(at) => money(&line[at..])?,
                    None => 0, // `No rake`
                });
            } else {
                stars::summary_line(&mut h, line);
            }
            continue;
        }
        if h.actions.is_empty() && line.starts_with(b"Seat ") {
            if let Some((no, name, stack)) = parens_seat(line) {
                h.add_seat(no, name, stack / unit)?;
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix(b"Dealt to ") {
            if let Some((i, rest)) = h.actor_before(rest, b" [") {
                h.show(i, rest);
                h.hero = Some(i as u8);
            }
            continue;
        }
        let Some((i, rest)) = h.actor(line) else {
            // `Escape to Pot: total 0.10€`: lo pone la sala.
            if let Some(at) = memmem::find(line, b" to Pot: total ") {
                h.bonus += money(&line[at..])?;
            } else if super::stranger(line, b" ") {
                return Err(HandError::UnknownPlayer);
            }
            continue;
        };
        if rest.starts_with(b"folds") {
            h.act(i, Act::Fold, 0, 0);
        } else if rest.starts_with(b"checks") {
            h.act(i, Act::Check, 0, 0);
        } else if let Some(v) = rest.strip_prefix(b"calls ") {
            h.act(i, Act::Call, money(v)?, 0);
        } else if let Some(v) = rest.strip_prefix(b"bets ") {
            h.act(i, Act::Bet, money(v)?, 0);
        } else if rest.starts_with(b"raises ") {
            let to = memmem::find(rest, b" to ").ok_or(HandError::BadHeader)?;
            let dead = if h.street == Street::Preflop { dead_sb[i] } else { 0 };
            let add = money(&rest[to..])? - dead - h.street_put(i);
            h.act(i, Act::Raise, add, 0);
        } else if let Some(v) = rest.strip_prefix(b"posts ante ") {
            let v = money(v)?;
            h.act(i, Act::Ante, v, v);
        } else if let Some(v) = rest.strip_prefix(b"posts small blind ") {
            let v = money(v)?;
            if rest.ends_with(b"out of position") {
                // Si vuelve debiendo las dos, a veces las escribe juntas aquí.
                let dead = if v > h.bb { v - h.bb } else { v };
                dead_sb[i] = dead;
                h.act(i, Act::PostDead, v, dead);
            } else {
                h.act(i, Act::PostSb, v, 0);
            }
        } else if let Some(v) = rest.strip_prefix(b"posts big blind ") {
            let v = money(v)?;
            if !rest.ends_with(b"out of position") {
                h.act(i, Act::PostBb, v, 0);
            } else if v > 0 {
                h.act(i, Act::PostDead, v, 0);
            }
        } else if let Some(v) = rest.strip_prefix(b"collected ") {
            h.seats[i].won += money(v)?;
        } else if rest.starts_with(b"shows ") {
            h.show(i, super::bracket(rest).unwrap_or(b""));
        }
    }
    h.finish_with_rake(rake.ok_or(HandError::Incomplete)?)?;
    for s in &mut h.seats {
        // Nicks ocultos: `Incognito 1` no es el mismo en otra mesa.
        s.anon =
            s.name.strip_prefix(b"Incognito ").is_some_and(|n| n.iter().all(u8::is_ascii_digit));
    }
    Ok(h)
}

/// El número de mano de Winamax son tres (mesa o torneo, mano y hora) y no caben en uno:
/// se mezclan (splitmix64) en uno que siempre sale igual.
fn game_no(id: &[u8]) -> Option<u64> {
    let end = memmem::find(id, b" - ")?;
    let mut h = 0u64;
    let mut parts = id[..end].split(|c| *c == b'-');
    for _ in 0..3 {
        let n = number(parts.next()?)?;
        h = (h ^ n).wrapping_add(0x9E37_79B9_7F4A_7C15);
        h = (h ^ h >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h = (h ^ h >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        h ^= h >> 31;
    }
    Some(h)
}
