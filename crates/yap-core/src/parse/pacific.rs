//! 888poker (red Pacific): mesas normales, Snap y BLAST.
//!
//! - Los importes de `raises` son lo que se añade, no el total.
//! - La apuesta no igualada no aparece ni se incluye en lo cobrado.
//! - Con el cliente en español cambian los palos de las cartas y `First runout`
//!   (`Primero runout`); las acciones siguen en inglés.
//! - `posts dead blind [0,05 € + 0,10 €]`: la ciega pequeña es dinero muerto.

use super::{Lines, amount, bracket, ints, seat_line, timestamp};
use crate::cards;
use crate::hand::{Act, Hand, HandError, Site, Street};
use memchr::memmem;

/// Lo que precede a `X collected`; las dos últimas, con el cliente en español.
const RUNOUTS: [&[u8]; 4] =
    [b"First runout ", b"Second runout ", b"Primero runout ", b"Segundo runout "];

pub(super) fn parse<'a>(
    game_no: u64,
    title: &[u8],
    mut lines: Lines<'a>,
) -> Result<Hand<'a>, HandError> {
    let spanish = RUNOUTS[2..].iter().any(|m| memmem::find(lines.0, m).is_some());
    let suits = if spanish { cards::SPANISH } else { cards::ENGLISH };
    let mut h = Hand::new(Site::Pacific, game_no);
    h.snap = memmem::find(title, b"Snap").is_some();

    let stakes = lines.next().ok_or(HandError::Incomplete)?;
    let cut = memmem::find(stakes, b" Blinds ").ok_or(HandError::BadHeader)?;
    if memmem::find(stakes, b"No Limit Holdem").is_none() {
        return Err(HandError::Unsupported);
    }
    let slash = memchr::memchr(b'/', &stakes[..cut]).ok_or(HandError::BadHeader)?;
    let date = memmem::find(stakes, b"***").ok_or(HandError::BadHeader)?;
    let [d, mo, y, hh, mi, ss] = ints::<6>(&stakes[date..]).ok_or(HandError::BadHeader)?;
    h.time = timestamp(y, mo, d, hh, mi, ss).ok_or(HandError::BadHeader)?;

    let table = lines.next().ok_or(HandError::Incomplete)?;
    h.tourney = table.starts_with(b"Tournament");
    let unit = if h.tourney { 100 } else { 1 };
    let money = |s: &[u8]| amount(s).map(|v| v / unit).ok_or(HandError::BadHeader);
    h.sb = money(&stakes[..slash])?;
    h.bb = money(&stakes[slash..cut])?;
    if let Some(m) = memmem::rfind(table, b" Max") {
        let a = table[..m].iter().rposition(|c| *c == b' ').map_or(0, |i| i + 1);
        h.max_seats = super::number(&table[a..m]).unwrap_or(0) as u8;
        h.table = table[..a].trim_ascii();
        h.table = h.table.strip_prefix(b"Table ").unwrap_or(h.table);
    }

    let mut ended = false;
    for line in lines {
        if line.starts_with(b"** ") {
            match line {
                _ if line.starts_with(b"** Summary") => ended = true,
                _ if line.starts_with(b"** Dealing down") => h.deal(),
                _ if line.starts_with(b"** Second runout") => h.runouts = 2,
                _ if line.starts_with(b"** Segundo runout") => h.runouts = 2,
                _ if h.runouts > 1 => {}
                _ if line.starts_with(b"** Dealing flop") => {
                    h.next_street(Street::Flop);
                    cards::parse_cards(suits, bracket(line).unwrap_or(b""), &mut h.board[..3]);
                }
                _ if line.starts_with(b"** Dealing turn") => {
                    h.next_street(Street::Turn);
                    cards::parse_cards(suits, bracket(line).unwrap_or(b""), &mut h.board[3..4]);
                }
                _ if line.starts_with(b"** Dealing river") => {
                    h.next_street(Street::River);
                    cards::parse_cards(suits, bracket(line).unwrap_or(b""), &mut h.board[4..]);
                }
                _ => {}
            }
            continue;
        }
        if h.actions.is_empty() {
            if let Some((no, name, stack)) = seat_line(line) {
                h.add_seat(no, name, stack / unit)?;
                continue;
            }
            if line.starts_with(b"Seat ") {
                h.button = super::number(line).unwrap_or(0) as u8;
                continue;
            }
            if line.starts_with(b"Total number") {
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
        let line = RUNOUTS.iter().find_map(|p| line.strip_prefix(*p)).unwrap_or(line);
        let Some((i, rest)) = h.actor(line) else {
            // El resumen de un torneo va pegado detrás de su última mano.
            if ended { continue } else { return Err(HandError::UnknownPlayer) }
        };
        let add = || money(bracket(rest).ok_or(HandError::BadHeader)?);
        if rest == b"folds" {
            h.act(i, Act::Fold, 0, 0);
        } else if rest == b"checks" {
            h.act(i, Act::Check, 0, 0);
        } else if rest.starts_with(b"calls ") {
            h.act(i, Act::Call, add()?, 0);
        } else if rest.starts_with(b"bets ") {
            h.act(i, Act::Bet, add()?, 0);
        } else if rest.starts_with(b"raises ") {
            h.act(i, Act::Raise, add()?, 0);
        } else if rest.starts_with(b"posts small blind") {
            h.act(i, Act::PostSb, add()?, 0);
        } else if rest.starts_with(b"posts big blind") {
            h.act(i, Act::PostBb, add()?, 0);
        } else if rest.starts_with(b"posts ante") {
            let v = add()?;
            h.act(i, Act::Ante, v, v);
        } else if rest.starts_with(b"posts dead blind") {
            let b = bracket(rest).ok_or(HandError::BadHeader)?;
            let plus = memchr::memchr(b'+', b).ok_or(HandError::BadHeader)?;
            let (dead, live) = (money(&b[..plus])?, money(&b[plus..])?);
            h.act(i, Act::PostDead, dead + live, dead);
        } else if rest.starts_with(b"collected ") {
            h.seats[i].won += add()?;
        } else if rest.starts_with(b"shows ") || rest.starts_with(b"mucks ") {
            cards::parse_cards(suits, bracket(rest).unwrap_or(b""), &mut h.seats[i].cards);
        }
    }
    if !ended {
        return Err(HandError::Incomplete);
    }
    h.finish(false)?;
    Ok(h)
}
