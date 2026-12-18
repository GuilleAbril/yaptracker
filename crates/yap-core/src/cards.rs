//! Cartas como `u8`: `rango * 4 + palo`, con rango 0 = dos … 12 = as.

pub const NONE: u8 = 255;
const RANKS: &[u8; 13] = b"23456789TJQKA";
/// Letras de tréboles, diamantes, corazones y picas según el idioma del cliente.
pub type Suits = [u8; 4];
pub const ENGLISH: &Suits = b"cdhs";
/// Ojo: en español la `c` son corazones, no tréboles.
pub const SPANISH: &Suits = b"tdcp";

pub fn parse_card(suits: &Suits, rank: u8, suit: u8) -> Option<u8> {
    let r = RANKS.iter().position(|&c| c == rank)?;
    let s = suits.iter().position(|&c| c == suit)?;
    Some((r * 4 + s) as u8)
}

/// Extrae en orden las cartas de un texto como `[ Ah, Qc ]` o `[  Kd 4d ]`.
/// Devuelve cuántas ha escrito en `out`.
pub fn parse_cards(suits: &Suits, text: &[u8], out: &mut [u8]) -> usize {
    let (mut i, mut n) = (0, 0);
    while i + 1 < text.len() && n < out.len() {
        if let Some(c) = parse_card(suits, text[i], text[i + 1]) {
            out[n] = c;
            n += 1;
            i += 2;
        } else {
            i += 1;
        }
    }
    n
}

pub fn name(card: u8) -> String {
    if card >= 52 {
        return "??".into();
    }
    let (r, s) = (RANKS[card as usize / 4], ENGLISH[card as usize % 4]);
    format!("{}{}", r as char, s as char)
}

/// Clase de mano inicial 0..169 en una rejilla 13x13 (AA arriba a la izquierda):
/// por encima de la diagonal las suited, por debajo las offsuit.
pub fn hole_class(a: u8, b: u8) -> Option<u8> {
    if a >= 52 || b >= 52 {
        return None;
    }
    let (hi, lo) = (a.max(b), a.min(b));
    let (h, l) = (12 - hi / 4, 12 - lo / 4);
    Some(if h == l || hi % 4 == lo % 4 { h * 13 + l } else { l * 13 + h })
}

pub fn class_name(class: u8) -> String {
    let (row, col) = (class as usize / 13, class as usize % 13);
    let c = |i: usize| RANKS[12 - i] as char;
    match row.cmp(&col) {
        std::cmp::Ordering::Equal => format!("{0}{0}", c(row)),
        std::cmp::Ordering::Less => format!("{}{}s", c(row), c(col)),
        std::cmp::Ordering::Greater => format!("{}{}o", c(col), c(row)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_and_classes() {
        let mut c = [NONE; 5];
        assert_eq!(parse_cards(ENGLISH, b"[ Ah, Qc ]", &mut c), 2);
        assert_eq!((name(c[0]), name(c[1])), ("Ah".into(), "Qc".into()));
        let cl = |s: &[u8]| {
            let mut c = [NONE; 2];
            parse_cards(ENGLISH, s, &mut c);
            class_name(hole_class(c[0], c[1]).unwrap())
        };
        assert_eq!(cl(b"Ah Qc"), "AQo");
        assert_eq!(cl(b"Qc Ac"), "AQs");
        assert_eq!(cl(b"2c 2d"), "22");
        parse_cards(SPANISH, b"[ Jp, 5c ]", &mut c);
        assert_eq!((name(c[0]), name(c[1])), ("Js".into(), "5h".into()));
    }
}
