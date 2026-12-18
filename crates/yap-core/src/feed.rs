//! Volver a escribir historiales mano a mano, al ritmo en que se jugaron, para probar la
//! importación en directo y el HUD sin jugar (`yap feed` y la mesa simulada).

use crate::parse;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Las manos de unos historiales, entremezcladas por su hora como en varias mesas a la vez.
pub struct Feed {
    pub files: Vec<PathBuf>,
    texts: Vec<Vec<u8>>,
    pub hands: Vec<FeedHand>,
    /// Lo que se sabe de cada mesa (una por archivo), de su primera mano.
    pub tables: Vec<Table>,
}

pub struct FeedHand {
    pub time: u32,
    pub file: usize,
    /// El trozo del archivo, con las líneas en blanco de detrás.
    range: Range<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct Table {
    /// Nombre como lo escribe la sala en el historial (`Moscavide 6 Max`).
    pub name: String,
    pub max_seats: u8,
    pub sb: i64,
    pub bb: i64,
}

impl Feed {
    /// Lee archivos o carpetas (con subcarpetas) de historiales `.txt`.
    pub fn load(sources: &[PathBuf]) -> io::Result<Feed> {
        let mut files = Vec::new();
        for s in sources {
            collect(s, &mut files)?;
        }
        let texts: Vec<Vec<u8>> = files.iter().map(fs::read).collect::<io::Result<_>>()?;
        let mut hands = Vec::new();
        let mut tables = vec![Table::default(); files.len()];
        for (f, text) in texts.iter().enumerate() {
            let (mut from, mut time) = (0, 0);
            for chunk in parse::split(text) {
                let mut end = chunk.as_ptr().addr() - text.as_ptr().addr() + chunk.len();
                while end < text.len() && text[end].is_ascii_whitespace() {
                    end += 1;
                }
                if let Ok(h) = parse::parse(chunk) {
                    time = h.time;
                    if tables[f].name.is_empty() {
                        tables[f] = Table {
                            name: String::from_utf8_lossy(h.table).into_owned(),
                            max_seats: h.max_seats,
                            sb: h.sb,
                            bb: h.bb,
                        };
                    }
                }
                hands.push(FeedHand { time, file: f, range: from..end });
                from = end;
            }
        }
        hands.sort_by_key(|h| h.time);
        Ok(Feed { files, texts, hands, tables })
    }

    pub fn text(&self, h: &FeedHand) -> &[u8] {
        &self.texts[h.file][h.range.clone()]
    }

    /// Escribe las manos en `dest`, cada una al final del archivo de su mesa (con el mismo
    /// nombre que el original), esperando entre ellas lo que pasó al jugarlas dividido
    /// por `speed`, y como mucho un minuto (entre sesiones puede haber días).
    pub fn run(
        &self,
        dest: &Path,
        speed: f64,
        mut done: impl FnMut(usize, &FeedHand),
    ) -> io::Result<()> {
        fs::create_dir_all(dest)?;
        let speed = speed.max(0.001);
        let max_gap = Duration::from_secs(60).div_f64(speed);
        let mut prev = self.hands.first().map_or(0, |h| h.time);
        for (i, h) in self.hands.iter().enumerate() {
            let gap = Duration::from_secs(h.time.saturating_sub(prev) as u64).div_f64(speed);
            std::thread::sleep(gap.min(max_gap));
            prev = h.time;
            let name = self.files[h.file]
                .file_name()
                .ok_or_else(|| io::Error::other("archivo sin nombre"))?;
            let mut out = OpenOptions::new().create(true).append(true).open(dest.join(name))?;
            out.write_all(self.text(h))?;
            drop(out);
            done(i, h);
        }
        Ok(())
    }
}

fn collect(path: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    if path.is_dir() {
        let mut entries: Vec<PathBuf> =
            fs::read_dir(path)?.map(|e| e.map(|e| e.path())).collect::<io::Result<_>>()?;
        entries.sort();
        for e in entries {
            collect(&e, out)?;
        }
    } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt")) {
        out.push(path.to_path_buf());
    }
    Ok(())
}
