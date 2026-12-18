//! partypoker: mesas de cash y SPINS.
//!
//! - Los importes de `raises` e `is all-In` son lo que se añade, no el total.
//! - Si todos se retiran, `wins` incluye la apuesta que nadie igualó.
//! - Los asientos pueden venir ocultos (`Player3`); ver `Hand::reveal`.
//! - Puede haber mensajes de chat y de conexión mezclados con las acciones.

use super::{Lines, amount, bracket, ints, number, seat_line, timestamp};
use crate::cards;
use crate::hand::{Act, Hand, HandError, Site, Street};
use memchr::memmem;

const MONTHS: [&[u8]; 12] = [
    b"January",
    b"February",
    b"March",
    b"April",
    b"May",
    b"June",
    b"July",
    b"August",
    b"September",
    b"October",
    b"November",
    b"December",
];
/// Verbos con los que reconocer una acción de alguien con el nombre oculto.
const VERBS: [&[u8]; 9] = [
    b" folds",
    b" checks",
    b" calls [",
    b" bets [",
    b" raises [",
    b" is all-In ",
    b" wins ",
    b" shows [",
    b" doesn't show [",
];

pub(super) fn parse(game_no: u64, mut lines: Lines<'_>) -> Result<Hand<'_>, HandError> {
    let suits = cards::ENGLISH;
    let mut h = Hand::new(Site::Party, game_no);
    let head = lines.next().ok_or(HandError::Incomplete)?;
    if memmem::find(head, b"NL Texas Hold'em").is_none() {
        return Err(HandError::Unsupported);
    }
    h.time = date(head).ok_or(HandError::BadHeader)?;
    // Los torneos gratuitos no llevan «Buy-in», pero todos llevan su número.
    h.tourney = memmem::find(head, b"Trny:").is_some() || memmem::find(head, b"Buy-in").is_some();
    let unit = if h.tourney { 100 } else { 1 };
    let money = |s: &[u8]| amount(s).map(|v| v / unit).ok_or(HandError::BadHeader);
    if !h.tourney {
        let slash = memchr::memchr(b'/', head).ok_or(HandError::BadHeader)?;
        (h.sb, h.bb) = (money(&head[..slash])?, money(&head[slash..])?);
    }

    for line in lines {
        if line.starts_with(b"** ") {
            let b = bracket(line).unwrap_or(b"");
            if line.starts_with(b"** Dealing down") {
                h.deal();
            } else if line.starts_with(b"** Dealing Flop") {
                h.next_street(Street::Flop);
                cards::parse_cards(suits, b, &mut h.board[..3]);
            } else if line.starts_with(b"** Dealing Turn") {
                h.next_street(Street::Turn);
                cards::parse_cards(suits, b, &mut h.board[3..4]);
            } else if line.starts_with(b"** Dealing River") {
                h.next_street(Street::River);
                cards::parse_cards(suits, b, &mut h.board[4..]);
            }
            continue;
        }
        if h.actions.is_empty() {
            if let Some((no, name, stack)) = seat_line(line) {
                h.add_seat(no, name, stack / unit)?;
                continue;
            }
            if line.starts_with(b"Seat ") {
                h.button = number(line).unwrap_or(0) as u8;
                continue;
            }
            if let Some(t) = line.strip_prefix(b"Table ") {
                h.table = t.strip_suffix(b" (Real Money)").unwrap_or(t);
                continue;
            }
            if line.starts_with(b"Total number") {
                h.max_seats = ints::<2>(line).map_or(0, |v| v[1] as u8);
                continue;
            }
            if line.starts_with(b"Blinds(") || line.starts_with(b"Blinds-Antes(") {
                let slash = memchr::memchr(b'/', line).ok_or(HandError::BadHeader)?;
                (h.sb, h.bb) = (money(&line[..slash])?, money(&line[slash..])?);
                continue;
            }
        }
        if let Some(rest) = line.strip_prefix(b"Dealt to ") {
            if let Some((i, rest)) = h.actor(rest) {
                cards::parse_cards(suits, rest, &mut h.seats[i].cards);
                h.hero = Some(i as u8);
            }
            continue;
        }
        let (i, rest) = match h.actor(line) {
            Some(x) => x,
            None => {
                let Some(cut) = VERBS.iter().filter_map(|v| memmem::find(line, v)).min() else {
                    continue; // chat, avisos de tiempo, desconexiones…
                };
                if memchr::memchr(b':', &line[..cut]).is_some() {
                    continue; // chat que contiene un verbo
                }
                let i = h.reveal(&line[..cut]).ok_or(HandError::UnknownPlayer)?;
                (i, &line[cut + 1..])
            }
        };
        let add = || money(bracket(rest).ok_or(HandError::BadHeader)?);
        if rest == b"folds" {
            h.act(i, Act::Fold, 0, 0);
        } else if rest == b"checks" {
            h.act(i, Act::Check, 0, 0);
        } else if rest.starts_with(b"calls [") {
            h.act(i, Act::Call, add()?, 0);
        } else if rest.starts_with(b"bets [") {
            h.act(i, Act::Bet, add()?, 0);
        } else if rest.starts_with(b"raises [") {
            h.act(i, Act::Raise, add()?, 0);
        } else if rest.starts_with(b"is all-In ") {
            h.act_all_in(i, add()?);
        } else if rest.starts_with(b"posts small blind [") {
            h.act(i, Act::PostSb, add()?, 0);
        } else if rest.starts_with(b"posts big blind [") {
            h.act(i, Act::PostBb, add()?, 0);
        } else if rest.starts_with(b"posts big blind + dead [") {
            let v = add()?;
            h.act(i, Act::PostDead, v, (v - h.bb).max(0));
        } else if rest.starts_with(b"posts ante") {
            let v = add()?;
            h.act(i, Act::Ante, v, v);
        } else if rest.starts_with(b"wins ") {
            h.seats[i].won += money(rest)?;
        } else if rest.starts_with(b"shows [") || rest.starts_with(b"doesn't show [") {
            cards::parse_cards(suits, bracket(rest).unwrap_or(b""), &mut h.seats[i].cards);
        }
    }
    h.finish(true)?;
    Ok(h)
}

/// `… - Sunday, February 01, 12:00:00 CET 2026`
fn date(head: &[u8]) -> Option<u32> {
    let s = &head[memmem::rfind(head, b" - ")?..];
    let mo = MONTHS.iter().position(|m| memmem::find(s, m).is_some())? as i64 + 1;
    let [d, hh, mi, ss, y] = ints::<5>(s)?;
    timestamp(y, mo, d, hh, mi, ss)
}
