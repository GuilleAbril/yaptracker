//! PokerStars (y PokerStars dentro de Betfair): mesas, Zoom y torneos. Con el programa en
//! inglés. El formato está en `docs/formatos-salas.md`.
//!
//! - `raises X to Y`: lo añadido es Y menos lo que ya tenía puesto en la calle.
//! - Las acciones llevan dos puntos tras el nick (`Ana: folds`) y los cobros no (`Ana
//!   collected €1 from pot`).
//! - La apuesta no igualada tiene su línea, que no hace falta: se calcula, y la comisión
//!   del resumen comprueba la cuenta.

use super::{Lines, amount, between, bracket, date, last_bracket, number, parens_seat, stakes};
use crate::cards;
use crate::hand::{Act, Hand, HandError, Site, Street};
use memchr::memmem;

/// Lo que sigue a `Hand #` si la línea es la cabecera de una mano: `PokerStars Hand #`,
/// `PokerStars Zoom Hand #`, `PokerStars Game #` (antiguas), `Betfair Hand #`…
pub(super) fn header(line: &[u8]) -> Option<&[u8]> {
    let rest = line.strip_prefix(b"PokerStars ").or_else(|| line.strip_prefix(b"Betfair "))?;
    let at = memchr::memchr(b'#', rest).filter(|&i| i < 24)?;
    (rest[..at].ends_with(b"Hand ") || rest[..at].ends_with(b"Game ")).then(|| &rest[at + 1..])
}

pub(super) fn parse<'a>(title: &'a [u8], mut lines: Lines<'a>) -> Result<Hand<'a>, HandError> {
    let rest = header(title).ok_or(HandError::BadHeader)?;
    let mut h = Hand::new(Site::PokerStars, number(rest).ok_or(HandError::BadHeader)?);
    let game = memmem::find(rest, b"Hold'em No Limit").ok_or(HandError::Unsupported)?;
    // «Split Hold'em» reparte dos mesas y «6+ Hold'em» lleva otra baraja.
    if rest[..game].ends_with(b"Split ") || rest[..game].ends_with(b"6+ ") {
        return Err(HandError::Unsupported);
    }
    h.snap = memmem::find(title, b"Zoom").is_some();
    h.tourney = memmem::find(&rest[..game], b"Tournament #").is_some();
    let unit = if h.tourney { 100 } else { 1 };
    let money = |s: &[u8]| amount(s).map(|v| v / unit).ok_or(HandError::BadHeader);
    let (sb, bb) = stakes(&rest[game..]).ok_or(HandError::BadHeader)?;
    (h.sb, h.bb) = (sb / unit, bb / unit);
    h.time = date(&rest[game..]).ok_or(HandError::BadHeader)?;

    let table = lines.next().ok_or(HandError::Incomplete)?;
    table_line(&mut h, table);

    let mut rake = None;
    let mut summary = false;
    for line in lines {
        if line.starts_with(b"*** ") {
            summary |= line.starts_with(b"*** SUMMARY");
            street(&mut h, line);
        } else if summary {
            if line.starts_with(b"Total pot") {
                let at = memmem::rfind(line, b"Rake ").ok_or(HandError::Incomplete)?;
                rake = Some(money(&line[at..])?);
            } else {
                // Quien vende su parte y luego gana no tiene línea de cobro.
                if memmem::find(line, b"(pot not awarded").is_some()
                    && let Some(i) = summary_seat(&h, line).map(|(i, _)| i)
                    && h.seats[i].won == 0
                {
                    for at in memmem::find_iter(line, b" won (") {
                        h.seats[i].won += money(&line[at..])?;
                    }
                }
                summary_line(&mut h, line);
            }
        } else if h.actions.is_empty() && line.starts_with(b"Seat ") {
            // `Seat 1: Ana (€10 in chips)`; en un torneo, `(1500 in chips, €1 bounty)`.
            if let Some((no, name, stack)) = parens_seat(line) {
                h.add_seat(no, name, stack / unit)?;
            }
        } else if let Some(rest) = line.strip_prefix(b"Dealt to ") {
            if let Some((i, rest)) = h.actor_before(rest, b" [")
                && h.hero.is_none()
            {
                h.show(i, rest);
                h.hero = Some(i as u8);
            }
        } else if let Some((i, rest)) = h.actor_before(line, b": ") {
            action(&mut h, i, rest, money)?;
        } else if let Some((i, rest)) = h.actor_before(line, b" collected ") {
            h.seats[i].won += money(rest)?;
        } else if let Some((i, rest)) = h.actor_before(line, b" cashed out the hand for ") {
            h.seats[i].cashed = Some(money(rest)?);
        } else if line.starts_with(b"Hand cancelled") {
            return Err(HandError::Aborted);
        } else if super::stranger(line, b": ") {
            return Err(HandError::UnknownPlayer);
        }
    }
    h.finish_with_rake(rake.ok_or(HandError::Incomplete)?)?;
    Ok(h)
}

/// `Table 'Ejemplo IV' 6-max Seat #3 is the button` (Winamax, con dos puntos tras
/// `Table`). El nombre puede llevar apóstrofos.
pub(super) fn table_line<'a>(h: &mut Hand<'a>, line: &'a [u8]) {
    if let Some((name, rest)) = between(line, b'\'') {
        h.table = name;
        if let Some(m) = memmem::find(rest, b"-max") {
            h.max_seats = number(&rest[..m]).unwrap_or(0) as u8;
        }
        if let Some(b) = memmem::find(rest, b"Seat ") {
            h.button = number(&rest[b..]).unwrap_or(0) as u8;
        }
    }
}

/// Una línea con asteriscos: reparto de cartas o calle. Con dos repartos se guarda la
/// primera mesa, como en 888.
pub(super) fn street(h: &mut Hand, line: &[u8]) {
    let rest = line.strip_prefix(b"*** ").unwrap_or(line);
    if rest.starts_with(b"SECOND ") || rest.starts_with(b"THIRD ") {
        h.runouts = 2;
        return;
    }
    let rest = rest.strip_prefix(b"FIRST ").unwrap_or(rest);
    let (street, at) = match rest {
        _ if rest.starts_with(b"HOLE CARDS") || rest.starts_with(b"PRE-FLOP") => return h.deal(),
        _ if rest.starts_with(b"FLOP") => (Street::Flop, 0..3),
        _ if rest.starts_with(b"TURN") => (Street::Turn, 3..4),
        _ if rest.starts_with(b"RIVER") => (Street::River, 4..5),
        _ => return,
    };
    h.next_street(street);
    cards::parse_cards(cards::ENGLISH, last_bracket(rest).unwrap_or(b""), &mut h.board[at]);
}

/// `Seat 3: Ana (button) …` del resumen: quién es y lo que sigue a su nick.
fn summary_seat<'l>(h: &Hand, line: &'l [u8]) -> Option<(usize, &'l [u8])> {
    let rest = line.strip_prefix(b"Seat ")?;
    let colon = memmem::find(rest, b": ")?;
    let no = number(&rest[..colon])?;
    let i = h.seats.iter().position(|s| s.no as u64 == no)?;
    Some((i, rest[colon + 2..].strip_prefix(h.seats[i].name)?))
}

/// Del resumen hacen falta las cartas del que no enseña (`mucked [9s Ah]`) y las de la
/// mesa, que a veces faltan en su calle (`*** TURN *** [Kc 7d 2s] []`).
pub(super) fn summary_line(h: &mut Hand, line: &[u8]) {
    if let Some((i, rest)) = summary_seat(h, line) {
        if h.seats[i].cards[0] == cards::NONE
            && (memmem::find(rest, b" mucked [").is_some()
                || memmem::find(rest, b" showed [").is_some())
        {
            h.show(i, bracket(rest).unwrap_or(b""));
        }
    } else if line.starts_with(b"Board") || line.starts_with(b"FIRST Board") {
        let mut all = [cards::NONE; 5];
        cards::parse_cards(cards::ENGLISH, bracket(line).unwrap_or(b""), &mut all);
        for (c, b) in all.into_iter().zip(&mut h.board) {
            if *b == cards::NONE {
                *b = c;
            }
        }
    }
}

fn action(
    h: &mut Hand,
    i: usize,
    rest: &[u8],
    money: impl Fn(&[u8]) -> Result<i64, HandError>,
) -> Result<(), HandError> {
    let has = |act| h.actions.iter().any(|a| a.act == act);
    if rest.starts_with(b"folds") {
        // Puede enseñar las cartas al retirarse.
        h.act(i, Act::Fold, 0, 0);
        h.show(i, bracket(rest).unwrap_or(b""));
    } else if rest.starts_with(b"checks") {
        h.act(i, Act::Check, 0, 0);
    } else if let Some(v) = rest.strip_prefix(b"calls ") {
        h.act(i, Act::Call, money(v)?, 0);
    } else if let Some(v) = rest.strip_prefix(b"bets ") {
        h.act(i, Act::Bet, money(v)?, 0);
    } else if rest.starts_with(b"raises ") {
        let to = memmem::find(rest, b" to ").ok_or(HandError::BadHeader)?;
        let add = money(&rest[to..])? - h.street_put(i);
        h.act(i, Act::Raise, add, 0);
    } else if let Some(v) = rest.strip_prefix(b"posts small blind ") {
        let v = money(v)?;
        if has(Act::PostSb) {
            h.act(i, Act::PostDead, v, v); // vuelve y solo debía la pequeña
        } else {
            h.act(i, Act::PostSb, v, 0);
        }
    } else if let Some(v) = rest.strip_prefix(b"posts big blind ") {
        h.act(i, Act::PostBb, money(v)?, 0);
    } else if let Some(v) = rest.strip_prefix(b"posts the ante ") {
        let v = money(v)?;
        h.act(i, Act::Ante, v, v);
    } else if let Some(v) = rest.strip_prefix(b"posts small & big blinds ") {
        let v = money(v)?;
        h.act(i, Act::PostDead, v, (v - h.bb).max(0));
    } else if let Some(v) = rest.strip_prefix(b"posts straddle ") {
        h.act(i, Act::PostDead, money(v)?, 0);
    } else if rest.starts_with(b"shows ") {
        h.show(i, bracket(rest).unwrap_or(b""));
    }
    Ok(())
}
