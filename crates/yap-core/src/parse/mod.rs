//! Lectores de historiales. Cada sala tiene su módulo; aquí está lo común:
//! separar el texto en manos, leer importes y fechas.

mod pacific;
mod party;
mod stars;
mod winamax;

use crate::hand::{Hand, HandError};
use memchr::memmem;

/// 888 y partypoker titulan así cada mano: `***** … Hand History for Game 123 *****`.
const TITLE: &[u8] = b"Hand History for Game ";
/// Línea que esas dos ponen antes del título y que PokerTracker 4 quita.
const MARK: &[u8] = b"#Game No :";
/// Cómo empieza la cabecera de las demás salas (ver `header`).
const ROOMS: [&[u8]; 3] = [b"PokerStars ", b"Betfair ", b"Winamax Poker - "];

/// Una línea sin la marca de UTF-8 ni los espacios que pueda llevar delante.
fn bare(line: &[u8]) -> &[u8] {
    line.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(line).trim_ascii_start()
}

/// Si la línea es la cabecera de una mano de PokerStars o Winamax.
fn header(line: &[u8]) -> bool {
    stars::header(line).is_some() || winamax::header(line)
}

/// Trozos de texto con una mano cada uno, empezando por su título. Una marca sin título
/// detrás (partypoker: «Game #123 not available here») también sale, para que se cuente.
pub fn split(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    let line_start = |i| memchr::memrchr(b'\n', &text[..i]).map_or(0, |n| n + 1);
    let mut starts: Vec<usize> = memmem::find_iter(text, TITLE)
        .map(line_start)
        .filter(|&a| text[a..].trim_ascii_start().starts_with(b"*****"))
        .collect();
    starts.extend(memmem::find_iter(text, MARK).filter(|&i| {
        let next = Lines(&text[i..]).nth(1);
        line_start(i) == i && next.is_some_and(|l| memmem::find(l, TITLE).is_none())
    }));
    for room in ROOMS {
        starts.extend(memmem::find_iter(text, room).filter_map(|i| {
            let a = line_start(i);
            let line = Lines(&text[a..]).next()?;
            (bare(&text[a..i]).is_empty() && header(bare(line))).then_some(a)
        }));
    }
    starts.sort_unstable();
    let mut starts = starts.into_iter().peekable();
    std::iter::from_fn(move || {
        let a = starts.next()?;
        let b = starts.peek().copied().unwrap_or(text.len());
        let hand = text[a..b].trim_ascii_end();
        // La marca de la mano siguiente no es de esta.
        let last = memchr::memrchr(b'\n', hand).map_or(0, |n| n + 1);
        Some(if hand[last..].starts_with(MARK) { hand[..last].trim_ascii_end() } else { hand })
    })
}

pub fn parse(text: &[u8]) -> Result<Hand<'_>, HandError> {
    let mut lines = Lines(text);
    let title = bare(lines.next().ok_or(HandError::BadHeader)?);
    if stars::header(title).is_some() {
        return stars::parse(title, lines);
    }
    if winamax::header(title) {
        return winamax::parse(title, lines);
    }
    let at = memmem::find(title, TITLE).ok_or(HandError::BadHeader)?;
    let game_no = number(&title[at + TITLE.len()..]).ok_or(HandError::BadHeader)?;
    if title[..at].trim_ascii() == b"*****" {
        party::parse(game_no, lines)
    } else {
        pacific::parse(game_no, title, lines)
    }
}

/// Líneas no vacías, sin el salto de línea (LF o CRLF).
pub(crate) struct Lines<'a>(&'a [u8]);

impl<'a> Iterator for Lines<'a> {
    type Item = &'a [u8];
    fn next(&mut self) -> Option<&'a [u8]> {
        while !self.0.is_empty() {
            let (line, rest) = match memchr::memchr(b'\n', self.0) {
                Some(i) => (&self.0[..i], &self.0[i + 1..]),
                None => (self.0, &b""[..]),
            };
            self.0 = rest;
            let line = line.trim_ascii();
            if !line.is_empty() {
                return Some(line);
            }
        }
        None
    }
}

/// Primer entero del texto.
pub(crate) fn number(s: &[u8]) -> Option<u64> {
    let a = s.iter().position(u8::is_ascii_digit)?;
    s[a..]
        .iter()
        .take_while(|c| c.is_ascii_digit())
        .try_fold(0u64, |n, c| n.checked_mul(10)?.checked_add((c - b'0') as u64))
}

/// Primer importe del texto, en centésimas: `0,05 €`, `€1.50 EUR`, `1,060`, `10 €`.
/// Un separador con una o dos cifras detrás es decimal; con tres, de millares.
pub(crate) fn amount(s: &[u8]) -> Option<i64> {
    let a = s.iter().position(u8::is_ascii_digit)?;
    let len = s[a..].iter().take_while(|c| matches!(c, b'0'..=b'9' | b',' | b'.')).count();
    let mut tok = &s[a..a + len];
    while let [rest @ .., b',' | b'.'] = tok {
        tok = rest;
    }
    let decimals = match tok.iter().rposition(|c| matches!(c, b',' | b'.')) {
        Some(i) if tok.len() - i - 1 <= 2 => tok.len() - i - 1,
        _ => 0,
    };
    let digits = tok
        .iter()
        .filter(|c| c.is_ascii_digit())
        .try_fold(0i64, |n, c| n.checked_mul(10)?.checked_add((c - b'0') as i64))?;
    digits.checked_mul([100, 10, 1][decimals])
}

/// Lo que hay entre el primer `[` y el `]` siguiente.
pub(crate) fn bracket(s: &[u8]) -> Option<&[u8]> {
    let a = memchr::memchr(b'[', s)? + 1;
    let b = memchr::memchr(b']', &s[a..])?;
    Some(&s[a..a + b])
}

/// Lo que hay entre los últimos corchetes: en `[Kc 7d 2s] [9h]`, la carta nueva.
fn last_bracket(s: &[u8]) -> Option<&[u8]> {
    bracket(&s[memchr::memrchr(b'[', s)?..])
}

/// Lo que hay entre la primera comilla y la última, y lo que sigue.
fn between(s: &[u8], quote: u8) -> Option<(&[u8], &[u8])> {
    let a = memchr::memchr(quote, s)? + 1;
    let b = memchr::memrchr(quote, s).filter(|&b| b >= a)?;
    Some((&s[a..b], &s[b + 1..]))
}

/// Las dos ciegas de `… (€0.05/€0.10 EUR) - …`. Con ante delante (`(140/600/1200)`, en
/// Winamax), las dos últimas.
fn stakes(s: &[u8]) -> Option<(i64, i64)> {
    let slash = memchr::memchr(b'/', s)?;
    let a = s[..slash].iter().rposition(|c| matches!(c, b'(' | b' '))? + 1;
    let end = s[slash..].iter().position(|c| matches!(c, b')' | b' '))? + slash;
    let mut parts = s[a..end].rsplit(|c| *c == b'/');
    let bb = amount(parts.next()?)?;
    Some((amount(parts.next()?)?, bb))
}

/// La primera fecha del texto: `2026/12/01 21:30:15` o `2008/09/03 - 21:14:06`.
fn date(s: &[u8]) -> Option<u32> {
    let a = s.windows(8).position(|w| {
        w[4] == b'/' && w[7] == b'/' && w[..4].iter().chain(&w[5..7]).all(u8::is_ascii_digit)
    })?;
    let [y, mo, d, h, mi, sec] = ints::<6>(&s[a..])?;
    timestamp(y, mo, d, h, mi, sec)
}

/// Una hora UTC en la de España: una más, o dos entre el último domingo de marzo y el
/// de octubre a la 01:00 UTC.
fn spain(utc: u32) -> u32 {
    let year = year_month(utc).0 as i64;
    let last_sunday = |month| {
        let t = timestamp(year, month, 31, 1, 0, 0).unwrap_or(0);
        t - (t / 86400 + 4) % 7 * 86400 // el 1 de enero de 1970 fue jueves
    };
    let summer = (last_sunday(3)..last_sunday(10)).contains(&utc);
    utc + if summer { 7200 } else { 3600 }
}

/// Si la línea parece la acción de alguien, aunque no se sepa de quién: `sep` es lo que
/// la sala pone entre el nick y lo que hace. Lo que se escribe en el chat no cuenta.
fn stranger(line: &[u8], sep: &[u8]) -> bool {
    const VERBS: [&[u8]; 6] = [b"folds", b"checks", b"calls ", b"bets ", b"raises ", b"posts "];
    memmem::find(line, b" said, \"").is_none()
        && memmem::find_iter(line, sep)
            .any(|i| VERBS.iter().any(|v| line[i + sep.len()..].starts_with(v)))
}

/// `Seat 3: Nombre (10.05€)` -> (3, nombre, importe). El nombre puede llevar paréntesis.
fn parens_seat(line: &[u8]) -> Option<(u8, &[u8], i64)> {
    let rest = line.strip_prefix(b"Seat ")?;
    let colon = memmem::find(rest, b": ")?;
    let open = memmem::rfind(rest, b" (")?;
    let name = rest.get(colon + 2..open)?;
    Some((u8::try_from(number(&rest[..colon])?).ok()?, name, amount(&rest[open..])?))
}

/// `Seat 3: Nombre ( 10,05 € )` -> (3, nombre, importe).
pub(crate) fn seat_line(line: &[u8]) -> Option<(u8, &[u8], i64)> {
    let rest = line.strip_prefix(b"Seat ")?;
    let colon = memchr::memchr(b':', rest)?;
    let no = number(&rest[..colon])?;
    let open = memmem::rfind(rest, b" ( ")?;
    let name = rest.get(colon + 2..open)?;
    Some((u8::try_from(no).ok()?, name, amount(&rest[open..])?))
}

/// Segundos desde 1970 de una fecha civil (algoritmo de Howard Hinnant).
pub(crate) fn timestamp(y: i64, mo: i64, d: i64, h: i64, mi: i64, s: i64) -> Option<u32> {
    if !(1990..2100).contains(&y) || !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return None;
    }
    let y = if mo <= 2 { y - 1 } else { y };
    let (era, doy) = (y.div_euclid(400), (153 * ((mo + 9) % 12) + 2) / 5 + d - 1);
    let yoe = y - era * 400;
    let days = era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
    u32::try_from(days * 86400 + h * 3600 + mi * 60 + s).ok()
}

/// Año y mes de una fecha en segundos (inversa de `timestamp`).
pub fn year_month(time: u32) -> (u32, u32) {
    let z = time / 86400 + 719468;
    let doe = z % 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mp = (5 * (doe - (365 * yoe + yoe / 4 - yoe / 100)) + 2) / 153;
    let (y, m) = (yoe + z / 146097 * 400, if mp < 10 { mp + 3 } else { mp - 9 });
    (if m <= 2 { y + 1 } else { y }, m)
}

/// Todos los enteros de un texto, en orden.
pub(crate) fn ints<const N: usize>(s: &[u8]) -> Option<[i64; N]> {
    let mut out = [0i64; N];
    let mut it = s.split(|c| !c.is_ascii_digit()).filter(|t| !t.is_empty());
    for o in &mut out {
        *o = number(it.next()?)? as i64;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts() {
        for (s, v) in [
            ("0,05 €", 5),
            ("€0.02 EUR", 2),
            ("10 €", 1000),
            ("1,060", 106000),
            ("1.234,56 €", 123456),
            ("€1,234.5 EUR", 123450),
            ("[0,03 €].", 3),
            ("20].", 2000),
        ] {
            assert_eq!(amount(s.as_bytes()), Some(v), "{s}");
        }
    }

    #[test]
    fn dates() {
        assert_eq!(timestamp(1990, 1, 1, 0, 0, 0), Some(631152000));
        assert_eq!(timestamp(2024, 2, 29, 12, 0, 1), Some(1709208001));
        for (y, m, d) in [(2024, 2, 29), (2024, 3, 1), (2025, 12, 31), (2026, 1, 1)] {
            let t = timestamp(y, m, d, 23, 59, 59).unwrap();
            assert_eq!(year_month(t), (y as u32, m as u32));
        }
    }
}
