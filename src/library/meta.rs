//! Lectura de metadatos locales (tags/portadas con `lofty`) y limpieza de títulos de YouTube.

use lofty::prelude::*;
use lofty::picture::PictureType;
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub struct LocalMeta {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
    pub picture: Option<Vec<u8>>,
}

/// Palabras clave (en minúsculas) que hacen que un segmento entre paréntesis/corchetes
/// se considere "ruido promocional" de YouTube y se elimine del título.
const NOISE_KEYWORDS: &[&str] = &[
    "official",
    "oficial",
    "videoclip",
    "video",
    "audio",
    "lyric",
    "lyrics",
    "letra",
    "visualizer",
    "visualiser",
    "remaster",
    "m/v",
    "hd",
    "4k",
    "1080",
    "720",
    "full hd",
    "color coded",
    "sub español",
    "subtitulado",
    "premiere",
];

/// Elimina segmentos entre `(...)` o `[...]` que contengan palabras promocionales.
pub fn clean_title(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut buf = String::new();
    let mut closer: Option<char> = None;
    for ch in raw.chars() {
        if let Some(close) = closer {
            if ch == close {
                let lower = buf.to_lowercase();
                let noisy = NOISE_KEYWORDS.iter().any(|k| lower.contains(k));
                if !noisy {
                    out.push(if close == ')' { '(' } else { '[' });
                    out.push_str(&buf);
                    out.push(close);
                }
                buf.clear();
                closer = None;
            } else {
                buf.push(ch);
            }
        } else if ch == '(' {
            closer = Some(')');
            buf.clear();
        } else if ch == '[' {
            closer = Some(']');
            buf.clear();
        } else {
            out.push(ch);
        }
    }
    if let Some(close) = closer {
        out.push(if close == ')' { '(' } else { '[' });
        out.push_str(&buf);
    }
    let cleaned = collapse_spaces(
        out.trim()
            .trim_matches(|c: char| c == '-' || c == '|' || c == '–' || c == '—' || c == '·')
            .trim(),
    );
    if cleaned.is_empty() {
        collapse_spaces(raw.trim())
    } else {
        cleaned
    }
}

fn collapse_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !prev_space && !out.is_empty() {
                out.push(' ');
            }
            prev_space = true;
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out.trim_end().to_string()
}

/// Quita el sufijo `" - Topic"` típico de los canales auto-generados de YouTube.
pub fn clean_uploader(uploader: &str) -> String {
    let trimmed = uploader.trim();
    let lower = trimmed.to_lowercase();
    if let Some(stripped) = lower.strip_suffix(" - topic") {
        let cut = trimmed.len().saturating_sub(" - topic".len());
        let _ = stripped;
        trimmed[..cut].trim().to_string()
    } else {
        trimmed.to_string()
    }
}

/// Intenta separar `"Artista - Título"` (con guion normal, en dash o em dash).
pub fn split_artist_title(raw: &str) -> Option<(String, String)> {
    const SEPS: [&str; 3] = [" - ", " – ", " — "];
    let mut best: Option<(usize, usize)> = None;
    for sep in SEPS {
        if let Some(pos) = raw.find(sep) {
            let len = sep.len();
            match best {
                Some((p, _)) if p <= pos => {}
                _ => best = Some((pos, len)),
            }
        }
    }
    let (pos, len) = best?;
    let left = raw[..pos].trim();
    let right = raw[pos + len..].trim();
    if left.is_empty() || right.is_empty() {
        None
    } else {
        Some((left.to_string(), right.to_string()))
    }
}

/// Deriva `(título, artista, álbum)` a partir de los campos crudos de yt-dlp.
pub fn derive_yt_meta(raw_title: &str, uploader: &str, album: &str) -> (String, String, String) {
    let cleaned = clean_title(raw_title);
    let channel = clean_uploader(uploader);
    let (artist, title) = match split_artist_title(&cleaned) {
        Some((a, t)) => (a, t),
        None => {
            let artist = if channel.is_empty() {
                "YouTube".to_string()
            } else {
                channel.clone()
            };
            (artist, cleaned)
        }
    };
    let album_out = {
        let a = album.trim();
        if a.is_empty() || a.eq_ignore_ascii_case("NA") {
            "YouTube".to_string()
        } else {
            a.to_string()
        }
    };
    let title_out = if title.trim().is_empty() {
        raw_title.trim().to_string()
    } else {
        title
    };
    (title_out, artist, album_out)
}

/// Lee los metadatos de un archivo local (título, artista, álbum, duración, portada embebida).
/// Nunca falla: si el archivo no tiene tags o no se puede leer, usa el nombre del archivo.
pub fn read_local_meta(path: &Path) -> LocalMeta {
    read_local_inner(path, true)
}

/// Igual que `read_local_meta` pero sin copiar la portada embebida (ideal para escanear).
pub fn read_local_tags(path: &Path) -> LocalMeta {
    read_local_inner(path, false)
}

fn read_local_inner(path: &Path, want_picture: bool) -> LocalMeta {
    let mut meta = LocalMeta::default();
    match lofty::read_from_path(path) {
        Ok(tagged) => {
            let props = tagged.properties();
            let dur = props.duration();
            meta.duration_ms = dur.as_millis().min(i64::MAX as u128) as i64;
            let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
            if let Some(tag) = tag {
                meta.title = tag.title().map(|v| v.trim().to_string()).unwrap_or_default();
                meta.artist = tag.artist().map(|v| v.trim().to_string()).unwrap_or_default();
                meta.album = tag.album().map(|v| v.trim().to_string()).unwrap_or_default();
                if want_picture {
                    let pics = tag.pictures();
                    let chosen = pics
                        .iter()
                        .find(|p| p.pic_type() == PictureType::CoverFront && !p.data().is_empty())
                        .or_else(|| pics.iter().find(|p| !p.data().is_empty()));
                    if let Some(pic) = chosen {
                        meta.picture = Some(pic.data().to_vec());
                    }
                }
            }
        }
        Err(e) => {
            log::debug!("lofty no pudo leer {}: {e}", path.display());
        }
    }

    if meta.title.is_empty() || meta.artist.is_empty() {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Sin título");
        match split_artist_title(stem) {
            Some((artist, title)) => {
                if meta.artist.is_empty() {
                    meta.artist = artist;
                }
                if meta.title.is_empty() {
                    meta.title = title;
                }
            }
            None => {
                if meta.title.is_empty() {
                    meta.title = stem.to_string();
                }
            }
        }
    }
    meta
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_noise_segments() {
        assert_eq!(
            clean_title("Rick Astley - Never Gonna Give You Up (Official Video) (4K Remaster)"),
            "Rick Astley - Never Gonna Give You Up"
        );
        assert_eq!(clean_title("Song [Official Lyric Video]"), "Song");
        assert_eq!(clean_title("Song (Live at Wembley)"), "Song (Live at Wembley)");
        assert_eq!(clean_title("Video Killed the Radio Star"), "Video Killed the Radio Star");
    }

    #[test]
    fn splits_artist_and_title() {
        assert_eq!(
            split_artist_title("Daft Punk - Around The World"),
            Some(("Daft Punk".to_string(), "Around The World".to_string()))
        );
        assert_eq!(split_artist_title("Sin separador"), None);
    }

    #[test]
    fn derives_youtube_metadata() {
        let (t, a, al) = derive_yt_meta(
            "Rick Astley - Never Gonna Give You Up (Official Video) (4K Remaster)",
            "Rick Astley",
            "NA",
        );
        assert_eq!(t, "Never Gonna Give You Up");
        assert_eq!(a, "Rick Astley");
        assert_eq!(al, "YouTube");

        let (t, a, _) = derive_yt_meta("Me at the zoo", "jawed", "");
        assert_eq!(t, "Me at the zoo");
        assert_eq!(a, "jawed");

        let (_, a, _) = derive_yt_meta("Some Song (Audio)", "Daft Punk - Topic", "");
        assert_eq!(a, "Daft Punk");
    }
}
