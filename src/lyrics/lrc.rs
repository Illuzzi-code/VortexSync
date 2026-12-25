//! Parser LRC tolerante: múltiples timestamps por línea, metadatos, offset, timestamps
//! de palabra (`<mm:ss.xx>`) y ordenación estable.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LrcMeta {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub by: Option<String>,
    /// Offset declarado en el propio LRC (`[offset:+500]`), informativo.
    pub offset_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricLine {
    pub time_ms: i64,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LrcDocument {
    pub lines: Vec<LyricLine>,
    pub meta: LrcMeta,
}

impl LrcDocument {
    /// Parsea texto LRC. Nunca falla: las líneas inválidas se ignoran.
    pub fn parse(input: &str) -> Self {
        let mut meta = LrcMeta::default();
        let mut entries: Vec<(i64, usize, String)> = Vec::new();
        let mut order = 0usize;

        let clean_input = input.trim_start_matches('\u{feff}');
        for raw_line in clean_input.lines() {
            let mut rest = raw_line.trim_start();
            let mut times: Vec<i64> = Vec::new();

            loop {
                if !rest.starts_with('[') {
                    break;
                }
                let Some(close) = rest.find(']') else {
                    break;
                };
                let inner = &rest[1..close];
                if let Some(ms) = parse_timestamp_ms(inner) {
                    times.push(ms);
                    rest = rest[close + 1..].trim_start();
                } else if let Some((key, value)) = inner.split_once(':') {
                    apply_meta(&mut meta, key, value);
                    rest = rest[close + 1..].trim_start();
                } else {
                    break;
                }
            }

            if times.is_empty() {
                continue;
            }
            let text = strip_word_timestamps(rest).trim().to_string();
            if text.is_empty() {
                continue;
            }
            for t in times {
                entries.push((t, order, text.clone()));
                order += 1;
            }
        }

        entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let lines = entries
            .into_iter()
            .map(|(time_ms, _, text)| LyricLine { time_ms, text })
            .collect();
        Self { lines, meta }
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Índice de la línea activa. Un `offset_ms` positivo retrasa la letra (se muestra más tarde).
    pub fn active_line(&self, time_secs: f64, offset_ms: i64) -> Option<usize> {
        if self.lines.is_empty() || !time_secs.is_finite() {
            return None;
        }
        let t_ms = (time_secs * 1000.0).round() as i64 - offset_ms;
        let idx = self.lines.partition_point(|l| l.time_ms <= t_ms);
        if idx == 0 {
            None
        } else {
            Some(idx - 1)
        }
    }

    /// Tiempo de reproducción real al que hay que saltar para que empiece una línea
    /// (teniendo en cuenta el offset manual, en ms).
    pub fn seek_time_secs(&self, line_index: usize, offset_ms: i64) -> Option<f64> {
        let line = self.lines.get(line_index)?;
        Some(((line.time_ms + offset_ms).max(0) as f64) / 1000.0)
    }
}

fn apply_meta(meta: &mut LrcMeta, key: &str, value: &str) {
    let value = value.trim();
    if value.is_empty() {
        return;
    }
    match key.trim().to_ascii_lowercase().as_str() {
        "ti" | "title" => meta.title = Some(value.to_string()),
        "ar" | "artist" => meta.artist = Some(value.to_string()),
        "al" | "album" => meta.album = Some(value.to_string()),
        "by" | "author" => meta.by = Some(value.to_string()),
        "offset" => {
            if let Ok(v) = value.replace('+', "").trim().parse::<i64>() {
                meta.offset_ms = v;
            }
        }
        _ => {}
    }
}

/// Parsea `mm:ss.xx`, `mm:ss.xxx`, `mm:ss,xx` o `hh:mm:ss.xxx`. Devuelve milisegundos.
pub fn parse_timestamp_ms(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if !s.chars().next()?.is_ascii_digit() {
        return None;
    }
    if s.chars().any(|c| c.is_alphabetic() || c.is_whitespace()) {
        return None;
    }
    let parts: Vec<&str> = s.split(':').collect();
    match parts.len() {
        2 => {
            let minutes: f64 = parts[0].parse().ok()?;
            let seconds = parse_seconds_fraction(parts[1])?;
            if minutes < 0.0 || !(0.0..60.0).contains(&seconds) {
                return None;
            }
            Some(((minutes * 60.0 + seconds) * 1000.0).round() as i64)
        }
        3 => {
            let hours: f64 = parts[0].parse().ok()?;
            let minutes: f64 = parts[1].parse().ok()?;
            let seconds = parse_seconds_fraction(parts[2])?;
            if hours < 0.0 || minutes < 0.0 || minutes >= 60.0 || !(0.0..60.0).contains(&seconds) {
                return None;
            }
            Some(((hours * 3600.0 + minutes * 60.0 + seconds) * 1000.0).round() as i64)
        }
        _ => None,
    }
}

fn parse_seconds_fraction(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let (sec_part, frac_part) = match s.split_once('.').or_else(|| s.split_once(',')) {
        Some((a, b)) => (a, Some(b)),
        None => (s, None),
    };
    if sec_part.is_empty() || !sec_part.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let sec: f64 = sec_part.parse().ok()?;
    let frac = match frac_part {
        Some(f) => {
            if f.is_empty() || !f.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            // Sólo los primeros 3 decimales importan (ms); se toleran más.
            let capped: String = f.chars().take(3).collect();
            let scaled = 10f64.powi(3 - capped.len() as i32);
            capped.parse::<f64>().ok()? * scaled / 1000.0
        }
        None => 0.0,
    };
    Some(sec + frac)
}

fn strip_word_timestamps(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            let mut inner = String::new();
            let mut closed = false;
            while let Some(&next) = chars.peek() {
                chars.next();
                if next == '>' {
                    closed = true;
                    break;
                }
                inner.push(next);
            }
            if closed && parse_timestamp_ms(&inner).is_some() {
                continue;
            }
            out.push('<');
            out.push_str(&inner);
            if closed {
                out.push('>');
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_basic() {
        assert_eq!(parse_timestamp_ms("00:12.34"), Some(12_340));
        assert_eq!(parse_timestamp_ms("01:02.345"), Some(62_345));
        assert_eq!(parse_timestamp_ms("1:02,5"), Some(62_500));
        assert_eq!(parse_timestamp_ms("01:02:03.5"), Some(3_723_500));
        assert_eq!(parse_timestamp_ms("00:99.00"), None);
        assert_eq!(parse_timestamp_ms("ar:Someone"), None);
        assert_eq!(parse_timestamp_ms(""), None);
    }
}
