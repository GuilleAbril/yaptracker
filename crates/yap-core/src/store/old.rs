//! Segmentos del formato 4 (hasta el 2026-12-18): las mismas columnas, pero mano a mano,
//! con las máscaras enteras y sin los datos de la mano copiados en cada fila. Como nada ha
//! cambiado de significado, al abrir se convierten en vez de volver a importar: así no
//! hace falta que sigan estando los historiales.

use super::{HEADER, HandRow, MAGIC, Rows, bad, crc, read_names, seg_path, write_columns};
use bytemuck::Pod;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

pub const FORMAT: u32 = 4;

/// Si el segmento `id` es del formato 4, lo reescribe en el de ahora.
pub fn upgrade(dir: &Path, id: u32) -> io::Result<()> {
    let path = seg_path(dir, id, "seg");
    let mut head = [0u8; HEADER];
    // Si está cortado, ya lo dirá quien lo abra.
    if File::open(&path)?.read_exact(&mut head).is_err() {
        return Ok(());
    }
    let word = |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
    if head[..4] != MAGIC || word(4) != FORMAT {
        return Ok(());
    }
    let bytes = fs::read(&path)?;
    let mut rest = &bytes[HEADER..];
    if crc(&[rest]) != word(8) {
        return Err(bad("datos dañados (suma de verificación incorrecta)"));
    }
    let mut next = || -> io::Result<&[u8]> {
        let (len, tail) = rest.split_first_chunk::<8>().ok_or_else(|| bad("cortado"))?;
        let len = u64::from_le_bytes(*len) as usize;
        let (column, tail) = tail.split_at_checked(len).ok_or_else(|| bad("cortado"))?;
        rest = tail;
        Ok(column)
    };
    fn col<T: Pod>(b: &[u8]) -> Vec<T> {
        bytemuck::allocation::pod_collect_to_vec(b)
    }
    let hands: Vec<HandRow> = col(next()?);
    let mut rows = Rows {
        player: col(next()?),
        hand: col(next()?),
        net: col(next()?),
        ev: col(next()?),
        stack: col(next()?),
        ..Default::default()
    };
    (rows.opps_lo, rows.opps_hi) = split(next()?)?;
    (rows.acts_lo, rows.acts_hi) = split(next()?)?;
    rows.aggr = col(next()?);
    rows.position = col(next()?);
    rows.opener = col(next()?);
    rows.hole = col(next()?);
    let blocks: Vec<u64> = col(next()?);
    let names = read_names(next()?)?;
    // Solo la llevaban los segmentos que juntan otros.
    let covers = match next() {
        Ok(&[a, b, c, d]) => u32::from_le_bytes([a, b, c, d]),
        Ok(_) => return Err(bad("columna desconocida")),
        Err(_) => id,
    };
    if rows.hand.iter().any(|&h| h as usize >= hands.len()) {
        return Err(bad("hay filas de manos que no existen"));
    }
    rows.arrange(&hands);
    write_columns(dir, id, word(12) as usize, &hands, &mut rows, &blocks, &names, covers)
}

/// Una columna de máscaras de 128 bits, en sus dos mitades.
fn split(bytes: &[u8]) -> io::Result<(Vec<u64>, Vec<u64>)> {
    let (words, rest) = bytes.as_chunks::<16>();
    if !rest.is_empty() {
        return Err(bad("máscaras cortadas"));
    }
    let halves = words.iter().map(|c| u128::from_le_bytes(*c));
    Ok(halves.map(|w| (w as u64, (w >> 64) as u64)).unzip())
}

#[cfg(test)]
mod tests {
    use super::super::{Db, NewHands, PlayerKey};
    use super::*;

    /// Un lote de `n` manos de dos jugadores, con todas las columnas distintas.
    fn batch(first: u64, n: u64, names: [&str; 2]) -> NewHands {
        let mut new = NewHands {
            names: names.map(|n| PlayerKey { site: 1, name: n.into() }).into(),
            ..Default::default()
        };
        for k in 0..n {
            let no = first + k;
            let v = no as u32;
            new.hands.push(HandRow {
                game_no: no,
                // Al revés y con empates: hay que ordenar por fecha y por número.
                time: 1_000 - v / 2,
                bb: 10 + v % 3,
                raw_len: 4,
                raw_off: k as u32 * 4,
                kind: 4,
                players: 2,
                ..bytemuck::Zeroable::zeroed()
            });
            new.raw.extend(format!("{no:04}").bytes());
            new.hero_row.push(k as u32 * 2);
            let r = &mut new.rows;
            for seat in 0..2u32 {
                r.player.push(seat);
                r.hand.push(k as u32);
                r.net.push(v as i32 * if seat == 0 { 7 } else { -7 });
                r.ev.push(v as i32 - 50);
                r.stack.push(v * 3 + seat);
                r.push_masks((v as u128) << 60 | seat as u128, (no as u128 % 2) << 64);
                r.aggr.push(v ^ 5);
                r.position.push(seat as u8);
                r.opener.push((v % 6) as u8);
                r.hole.push([v as u8, seat as u8]);
            }
        }
        new
    }

    /// Reescribe un segmento como lo hacía el formato 4.
    fn downgrade(dir: &Path, id: u32) {
        let h = super::super::Head::open(dir, id).unwrap();
        let (hands, mut rows) = super::super::load(&[h], 0).unwrap();
        let h = super::super::Head::open(dir, id).unwrap();
        // Mano a mano, como salían del historial.
        let mut order: Vec<u32> = (0..rows.len() as u32).collect();
        order.sort_by_key(|&i| (rows.hand[i as usize], rows.position[i as usize]));
        rows.permute_tail(0, &order);
        let whole = |f: &dyn Fn(usize) -> u128| (0..rows.len()).map(f).collect::<Vec<u128>>();
        let (opps, acts) = (whole(&|i| rows.opps(i)), whole(&|i| rows.acts(i)));
        let names = h.column(super::super::NAMES).unwrap();
        let columns: [&[u8]; 14] = [
            bytemuck::cast_slice(&hands),
            bytemuck::cast_slice(&rows.player),
            bytemuck::cast_slice(&rows.hand),
            bytemuck::cast_slice(&rows.net),
            bytemuck::cast_slice(&rows.ev),
            bytemuck::cast_slice(&rows.stack),
            bytemuck::cast_slice(&opps),
            bytemuck::cast_slice(&acts),
            bytemuck::cast_slice(&rows.aggr),
            &rows.position,
            &rows.opener,
            bytemuck::cast_slice(&rows.hole),
            bytemuck::cast_slice(&h.blocks),
            &names,
        ];
        let mut body = Vec::new();
        for c in columns {
            body.extend((c.len() as u64).to_le_bytes());
            body.extend(c);
        }
        let mut out = MAGIC.to_vec();
        out.extend(FORMAT.to_le_bytes());
        out.extend(crc(&[&body]).to_le_bytes());
        out.extend((h.known as u32).to_le_bytes());
        out.extend(body);
        fs::write(seg_path(dir, id, "seg"), out).unwrap();
    }

    /// Todo lo que hay en las filas, una por una.
    fn dump(db: &Db) -> Vec<String> {
        let r = &db.rows;
        let row = |i: usize| {
            let a = (r.player[i], r.hand[i], r.net[i], r.ev[i], r.stack[i], r.opps(i), r.acts(i));
            let b = (r.aggr[i], r.position[i], r.opener[i], r.hole[i], r.time[i], r.bb[i]);
            let c = (r.kind[i], r.players[i], r.milli_bb[i], r.ev_milli_bb[i]);
            format!("{a:?} {b:?} {c:?}")
        };
        (0..r.len()).map(row).collect()
    }

    #[test]
    fn format_4_is_converted_without_importing_again() {
        let dir = std::env::temp_dir().join(format!("yap-formato-4-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut db = Db::open(&dir).unwrap();
        db.append(batch(1, 90, ["Ana", "Bea"])).unwrap();
        db.append(batch(91, 7, ["Bea", "Carla"])).unwrap();
        let before = dump(&Db::open(&dir).unwrap());
        // Sin reabrir, las mismas filas en otro orden: aún están todas en la zona reciente.
        let sorted = |mut rows: Vec<String>| {
            rows.sort();
            rows
        };
        assert_eq!(sorted(before.clone()), sorted(dump(&db)));
        downgrade(&dir, 0);
        downgrade(&dir, 1);
        assert_eq!(super::super::other_format(&dir), None);

        // Dañado no se convierte ni se toca.
        let path = seg_path(&dir, 1, "seg");
        let good = fs::read(&path).unwrap();
        let mut broken = good.clone();
        *broken.last_mut().unwrap() ^= 1;
        fs::write(&path, &broken).unwrap();
        let error = Db::open(&dir).err().unwrap().to_string();
        assert!(error.contains("000001.seg: datos dañados"), "{error}");
        assert_eq!(fs::read(&path).unwrap(), broken);

        // Uno ya convertido y el otro no: como tras un corte a mitad.
        fs::write(&path, &good).unwrap();
        for _ in 0..2 {
            let db = Db::open(&dir).unwrap();
            assert_eq!(before, dump(&db));
            assert_eq!(db.raw_text(95).unwrap(), "0096");
            assert_eq!(db.seen().len(), 97);
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
