//! Copias de seguridad de PokerTracker 4: un `.zip` con el volcado de su base de
//! datos en SQL, partido en trozos (`Databases/DB0.backup.001`, `.002`…), y los
//! historiales que tenga guardados. El texto original de cada mano está en las tablas
//! `*_hand_histories`, sin la línea `#Game No` inicial.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;
use std::sync::mpsc::{Receiver, sync_channel};
use zip::ZipArchive;

/// Tamaño de los textos que se entregan; cada uno lo lee un hilo distinto.
const TEXT: usize = 2 * 1024 * 1024;

/// Entrega los textos de manos que contiene el archivo, en trozos manejables.
pub fn read(path: &Path, mut out: impl FnMut(Vec<u8>) -> io::Result<()>) -> io::Result<()> {
    let zip = ZipArchive::new(BufReader::new(File::open(path)?))?;
    let mut dumps: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut texts = Vec::new();
    for name in zip.file_names() {
        let name = name?;
        if name.to_ascii_lowercase().ends_with(".txt") {
            texts.push(name.to_string());
        } else if let Some((base, part)) = name.split_once(".backup")
            // PokerTracker escribe las rutas con barra invertida.
            && matches!(base.strip_prefix("Databases"), Some(b) if b.starts_with(['/', '\\']))
            && part.trim_start_matches('.').bytes().all(|c| c.is_ascii_digit())
        {
            dumps.entry(base.into()).or_default().push(name.into());
        }
    }
    let mut zip = zip;
    for name in texts {
        let mut text = Vec::new();
        zip.by_name(&name)?.read_to_end(&mut text)?;
        out(text)?;
    }
    for mut parts in dumps.into_values() {
        parts.sort();
        // Descomprimir en otro hilo mientras este busca las manos.
        let (tx, rx) = sync_channel::<io::Result<Vec<u8>>>(16);
        let path = path.to_path_buf();
        let unpack = move || -> io::Result<()> {
            let mut zip = ZipArchive::new(BufReader::new(File::open(path)?))?;
            for part in parts {
                let mut f = zip.by_name(&part)?;
                loop {
                    let mut block = Vec::with_capacity(1 << 20);
                    if f.by_ref().take(1 << 20).read_to_end(&mut block)? == 0 {
                        break;
                    }
                    if tx.send(Ok(block)).is_err() {
                        return Ok(()); // quien lee ha parado por un error suyo
                    }
                }
            }
            Ok(())
        };
        std::thread::scope(|s| {
            let worker = s.spawn(unpack);
            let found = hands_in_dump(Blocks { rx, block: Vec::new(), at: 0 }, &mut out);
            worker.join().unwrap_or_else(|_| Err(io::Error::other("falló la descompresión")))?;
            found
        })?;
    }
    Ok(())
}

/// Busca en un volcado de PostgreSQL las tablas de historiales y entrega su texto.
pub fn hands_in_dump(
    mut dump: impl BufRead,
    out: &mut impl FnMut(Vec<u8>) -> io::Result<()>,
) -> io::Result<()> {
    let (mut line, mut text, mut inside) = (Vec::new(), Vec::new(), false);
    loop {
        line.clear();
        if dump.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if !inside {
            inside = line.starts_with(b"COPY ")
                && memchr::memmem::find(&line[..line.len().min(80)], b"_hand_histories (")
                    .is_some();
        } else if line.starts_with(b"\\.") {
            inside = false;
        } else if let Some(tab) = memchr::memchr(b'\t', &line) {
            unescape(line[tab + 1..].trim_ascii_end(), &mut text);
            text.extend(b"\n\n");
            if text.len() >= TEXT {
                out(std::mem::take(&mut text))?;
            }
        }
    }
    if !text.is_empty() {
        out(text)?;
    }
    Ok(())
}

/// Deshace el formato de texto de `COPY`: `\n`, `\t`, `\\`…
fn unescape(s: &[u8], out: &mut Vec<u8>) {
    let mut rest = s;
    while let Some(i) = memchr::memchr(b'\\', rest) {
        out.extend(&rest[..i]);
        match rest.get(i + 1) {
            Some(b'n') => out.push(b'\n'),
            Some(b'r') => out.push(b'\r'),
            Some(b't') => out.push(b'\t'),
            Some(&c) => out.push(c),
            None => return,
        }
        rest = &rest[i + 2..];
    }
    out.extend(rest);
}

/// Los bloques que llegan del otro hilo, como un lector normal.
struct Blocks {
    rx: Receiver<io::Result<Vec<u8>>>,
    block: Vec<u8>,
    at: usize,
}

impl Read for Blocks {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        let n = self.fill_buf()?.read(to)?;
        self.consume(n);
        Ok(n)
    }
}

impl BufRead for Blocks {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.at >= self.block.len() {
            self.block = self.rx.recv().unwrap_or(Ok(Vec::new()))?;
            self.at = 0;
        }
        Ok(&self.block[self.at..])
    }

    fn consume(&mut self, n: usize) {
        self.at += n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_hands_in_a_dump() {
        let dump = "--\n-- PostgreSQL database dump\n--\n\
            COPY public.cash_cache (id_player) FROM stdin;\n7\n\\.\n\n\
            COPY public.cash_hand_histories (id_hand, history) FROM stdin;\n\
            1\tuno\\nAna\\\\B raises\\n\n2\tdos\n\\.\n\n\
            COPY public.player (id_player, player_name) FROM stdin;\n1\tno es una mano\n\\.\n";
        let mut got = Vec::new();
        hands_in_dump(dump.as_bytes(), &mut |t| {
            got.extend(t);
            Ok(())
        })
        .unwrap();
        assert_eq!(
            String::from_utf8(got).unwrap(),
            "uno\nAna\\B raises\\n\n\ndos\n\n".replace("\\n", "\n")
        );
    }
}
