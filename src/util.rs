//! Utilidades pequeñas y sin dependencias usadas en todo VortexSync.

use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

/// Bloquea un mutex recuperándose de un posible envenenamiento (nunca entra en pánico).
pub fn lock_or_recover<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Formatea segundos como `m:ss` o `h:mm:ss`.
pub fn fmt_time(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return "0:00".to_string();
    }
    let total = secs.floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn fmt_time_ms(ms: i64) -> String {
    fmt_time(ms.max(0) as f64 / 1000.0)
}

/// Formatea milisegundos como `mm:ss.xx` (para letras / marcas).
pub fn fmt_time_precise(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return "0:00.0".to_string();
    }
    let total_tenths = (secs * 10.0).floor() as u64;
    let m = total_tenths / 600;
    let s = (total_tenths % 600) / 10;
    let t = total_tenths % 10;
    format!("{m}:{s:02}.{t}")
}

pub fn fmt_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub fn fmt_speed(bytes_per_sec: f64) -> String {
    if !bytes_per_sec.is_finite() || bytes_per_sec <= 0.0 {
        return "--".to_string();
    }
    format!("{}/s", fmt_bytes(bytes_per_sec as u64))
}

pub fn fmt_eta(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}h {:02}m", secs / 3600, (secs % 3600) / 60)
    } else {
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }
}

/// Hash FNV-1a de 64 bits, estable entre ejecuciones (para nombres de caché).
pub fn stable_hash(s: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in s.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Corta un texto por caracteres añadiendo elipsis.
pub fn ellipsize(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Normaliza texto para búsquedas y claves (minúsculas, alfanumérico).
pub fn normalize_alnum(s: &str) -> String {
    s.chars()
        .flat_map(|c| c.to_lowercase())
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Formatea un número de visitas de forma compacta en español: `890,4 M`, `12,3 mil`, `842`.
pub fn fmt_views(views: u64) -> String {
    let compact = |value: f64, suffix: &str| format!("{:.1} {suffix}", value).replace('.', ",");
    if views >= 999_950_000 {
        compact(views as f64 / 1_000_000_000.0, "mil M")
    } else if views >= 999_950 {
        compact(views as f64 / 1_000_000.0, "M")
    } else if views >= 1_000 {
        compact(views as f64 / 1_000.0, "mil")
    } else {
        views.to_string()
    }
}

/// Iniciales de un título (hasta 2 letras) para marcadores de posición de miniaturas.
pub fn initials_of(title: &str) -> String {
    let mut out = String::new();
    for word in title.split_whitespace() {
        if let Some(c) = word.chars().find(|c| c.is_alphanumeric()) {
            out.extend(c.to_uppercase());
            if out.chars().count() >= 2 {
                break;
            }
        }
    }
    if out.is_empty() {
        "V//S".to_string()
    } else {
        out
    }
}

/// Un valor de yt-dlp que puede venir como `NA` / `None` / vacío.
pub fn sanitize_yt_field(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("NA") || t.eq_ignore_ascii_case("none") || t.eq_ignore_ascii_case("null") {
        None
    } else {
        Some(t.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_formatting() {
        assert_eq!(fmt_time(0.0), "0:00");
        assert_eq!(fmt_time(-4.0), "0:00");
        assert_eq!(fmt_time(65.7), "1:05");
        assert_eq!(fmt_time(3661.0), "1:01:01");
        assert_eq!(fmt_time_precise(75.26), "1:15.2");
    }

    #[test]
    fn sizes_and_hash() {
        assert_eq!(fmt_bytes(512), "512 B");
        assert_eq!(fmt_bytes(1536), "1.5 KB");
        assert_eq!(stable_hash("abc"), stable_hash("abc"));
        assert_ne!(stable_hash("abc"), stable_hash("abd"));
        assert_eq!(ellipsize("abcdef", 4), "abc…");
    }

    #[test]
    fn compact_views_are_spanish_and_safe() {
        assert_eq!(fmt_views(0), "0");
        assert_eq!(fmt_views(842), "842");
        assert_eq!(fmt_views(1_500), "1,5 mil");
        assert_eq!(fmt_views(890_391_393), "890,4 M");
        assert_eq!(fmt_views(2_400_000_000), "2,4 mil M");
        // Los límites redondean al siguiente tramo en vez de mostrar «1000,0 mil».
        assert_eq!(fmt_views(999_960), "1,0 M");
        assert_eq!(fmt_views(999_960_000), "1,0 mil M");
        assert_eq!(initials_of("Daft Punk - Get Lucky"), "DP");
        assert_eq!(initials_of("   "), "V//S");
    }
}
