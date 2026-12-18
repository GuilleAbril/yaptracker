//! Rangos guardados de la calculadora de equity: un nombre y el rango escrito, en
//! `ranges.json` dentro de la carpeta de datos. Se pueden exportar e importar en JSON
//! (lo mismo que se guarda) o en texto, una línea por rango: `Nombre: rango`.

use crate::equity::parse_range;
use serde::{Deserialize, Serialize};
use std::path::Path;

const FILE: &str = "ranges.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub name: String,
    pub text: String,
}

/// Lo que se ha leído de un archivo: los rangos buenos y, de los que no se han podido
/// leer, la línea y el motivo.
#[derive(Debug, Default, PartialEq)]
pub struct Read {
    pub ranges: Vec<Saved>,
    pub errors: Vec<String>,
}

/// Los guardados, ordenados por nombre. Sin archivo, ninguno.
pub fn load(dir: &Path) -> Result<Vec<Saved>, String> {
    match std::fs::read(dir.join(FILE)) {
        Ok(bytes) => parse_json(&bytes).map(sorted),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("No se pueden leer los rangos guardados: {e}")),
    }
}

/// Guarda la lista entera (a un archivo aparte y luego se cambia de nombre, para no
/// dejarla a medias).
pub fn save(dir: &Path, ranges: &[Saved]) -> Result<(), String> {
    let text = serde_json::to_vec_pretty(ranges).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{FILE}.tmp"));
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join(FILE)).map_err(|e| e.to_string())
}

fn sorted(mut v: Vec<Saved>) -> Vec<Saved> {
    v.sort_by_key(|s| s.name.to_lowercase());
    v
}

/// Añade o sustituye (mismo nombre, sin mirar mayúsculas) y deja la lista ordenada.
pub fn upsert(list: &mut Vec<Saved>, new: Saved) {
    list.retain(|s| !s.name.eq_ignore_ascii_case(&new.name));
    list.push(new);
    *list = sorted(std::mem::take(list));
}

/// Comprueba un rango antes de guardarlo: nombre no vacío y rango que se entiende.
pub fn check(name: &str, text: &str) -> Result<Saved, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Falta el nombre".into());
    }
    let text = text.trim();
    if text.is_empty() {
        return Err("El rango está vacío".into());
    }
    parse_range(text)?;
    Ok(Saved { name: name.into(), text: text.into() })
}

fn parse_json(bytes: &[u8]) -> Result<Vec<Saved>, String> {
    // El Bloc de notas y PowerShell lo guardan con BOM delante.
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    serde_json::from_slice(bytes).map_err(|e| format!("El archivo de rangos no se entiende: {e}"))
}

/// Lee un archivo exportado: JSON (lista de `{name, text}`) o texto con una línea por
/// rango, `Nombre: rango` (sin nombre, se le pone uno con `stem` y el número de línea).
/// Las líneas vacías y las que empiezan por `#` no cuentan.
pub fn read(bytes: &[u8], stem: &str) -> Read {
    let body = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut out = Read::default();
    if body.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'[') {
        match parse_json(body) {
            Ok(list) => {
                for s in list {
                    match check(&s.name, &s.text) {
                        Ok(s) => out.ranges.push(s),
                        Err(e) => out.errors.push(format!("{}: {e}", s.name)),
                    }
                }
            }
            Err(e) => out.errors.push(e),
        }
        return out;
    }
    let text = String::from_utf8_lossy(body);
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // «Nombre: rango». Ojo: los pesos también llevan dos puntos («AKo:0.5»): el
        // nombre es lo de antes de los primeros dos puntos solo si lo de antes no es
        // un rango.
        let (name, range) = match line.split_once(':') {
            Some((a, b)) if parse_range(a).is_err() => (a.trim().to_string(), b.trim()),
            _ => (format!("{stem} {}", n + 1), line),
        };
        match check(&name, range) {
            Ok(s) => out.ranges.push(s),
            Err(e) => out.errors.push(format!("Línea {}: {e}", n + 1)),
        }
    }
    out
}

/// Texto para exportar: una línea por rango.
pub fn to_text(ranges: &[Saved]) -> String {
    let mut s = String::from("# Rangos de YAPTracker: «Nombre: rango», uno por línea\n");
    for r in ranges {
        s.push_str(&format!("{}: {}\n", r.name.replace(':', " "), r.text));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(name: &str, text: &str) -> Saved {
        Saved { name: name.into(), text: text.into() }
    }

    #[test]
    fn texto_de_ida_y_vuelta() {
        let list =
            vec![saved("Apertura BTN", "22+, A2s+, KTo+"), saved("3bet", "QQ+, AKs, A5s:0.5")];
        let back = read(to_text(&list).as_bytes(), "x");
        assert_eq!(back.ranges, list);
        assert!(back.errors.is_empty());
        let json = serde_json::to_vec(&list).unwrap();
        assert_eq!(read(&json, "x").ranges, list);
    }

    #[test]
    fn lineas_sin_nombre_y_errores() {
        let r =
            read("\u{feff}# comentario\nQQ+, AKo:0.5\n\nMalo: XYZ\nBueno: 77\n".as_bytes(), "Mis");
        assert_eq!(r.ranges, vec![saved("Mis 2", "QQ+, AKo:0.5"), saved("Bueno", "77")]);
        assert_eq!(r.errors.len(), 1);
        assert!(r.errors[0].starts_with("Línea 4"), "{:?}", r.errors);
    }

    #[test]
    fn guardar_sustituye_por_nombre() {
        let mut list = vec![saved("b", "AA"), saved("A", "KK")];
        upsert(&mut list, saved("a", "QQ"));
        assert_eq!(list, vec![saved("a", "QQ"), saved("b", "AA")]);
        assert!(check(" ", "AA").is_err());
        assert!(check("x", "").is_err());
        assert!(check("x", "ZZ").is_err());
    }

    #[test]
    fn archivo_en_disco() {
        let dir = std::env::temp_dir().join(format!("yap-ranges-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(load(&dir).unwrap(), vec![]);
        let list = vec![saved("x", "AA")];
        save(&dir, &list).unwrap();
        assert_eq!(load(&dir).unwrap(), list);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
