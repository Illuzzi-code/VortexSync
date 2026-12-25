//! Resolución de letras: normalización de metadatos, caché SQLite (automática y manual),
//! consultas asíncronas a LRCLIB y búsqueda manual.

pub mod lrc;
pub mod lrclib;

pub use crate::model::LyricsBadge;
pub use lrc::{LrcDocument, LrcMeta, LyricLine};
pub use lrclib::{pick_best, LrclibClient, LrclibError, LrclibRecord};

use crate::config::AppPaths;
use crate::events::{AppEvent, EventSink};
use crate::library::db::Db;
use crate::library::meta;
use crate::model::Track;
use crate::util::normalize_alnum;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LyricsStatus {
    Synced,
    Plain,
    Instrumental,
    NotFound,
    Error,
}

#[derive(Clone, Debug)]
pub struct LyricsOutcome {
    pub status: LyricsStatus,
    pub record: Option<LrclibRecord>,
    pub document: LrcDocument,
    pub plain_lines: Vec<String>,
    pub error: Option<String>,
}

impl LyricsOutcome {
    pub fn from_record(record: LrclibRecord) -> Self {
        let document = record
            .synced_lyrics
            .as_deref()
            .map(LrcDocument::parse)
            .unwrap_or_default();
        let plain_lines: Vec<String> = record
            .plain_lyrics
            .as_deref()
            .map(|raw| {
                raw.lines()
                    .map(|l| l.trim_end().to_string())
                    .skip_while(|l| l.trim().is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        // Quitamos líneas vacías al final para que el scroll no tenga huecos raros.
        let mut plain_lines = plain_lines;
        while plain_lines.last().map(|l| l.trim().is_empty()).unwrap_or(false) {
            plain_lines.pop();
        }

        let status = if !document.is_empty() {
            LyricsStatus::Synced
        } else if !plain_lines.is_empty() {
            LyricsStatus::Plain
        } else if record.is_instrumental() {
            LyricsStatus::Instrumental
        } else {
            LyricsStatus::NotFound
        };
        Self {
            status,
            record: Some(record),
            document,
            plain_lines,
            error: None,
        }
    }

    pub fn not_found() -> Self {
        Self {
            status: LyricsStatus::NotFound,
            record: None,
            document: LrcDocument::default(),
            plain_lines: Vec::new(),
            error: None,
        }
    }

    pub fn error(message: String) -> Self {
        Self {
            status: LyricsStatus::Error,
            record: None,
            document: LrcDocument::default(),
            plain_lines: Vec::new(),
            error: Some(message),
        }
    }

    pub fn badge(&self) -> LyricsBadge {
        match self.status {
            LyricsStatus::Synced => LyricsBadge::Synced,
            LyricsStatus::Plain => LyricsBadge::Plain,
            LyricsStatus::Instrumental => LyricsBadge::Instrumental,
            LyricsStatus::NotFound | LyricsStatus::Error => LyricsBadge::Unknown,
        }
    }

    pub fn has_content(&self) -> bool {
        matches!(
            self.status,
            LyricsStatus::Synced | LyricsStatus::Plain | LyricsStatus::Instrumental
        )
    }
}

/// Limpia artista y título para consultar LRCLIB (quita ruido tipo "(Official Video)").
pub fn normalize_for_lookup(artist: &str, title: &str) -> (String, String) {
    let mut artist_clean = meta::clean_uploader(artist);
    let mut title_clean = meta::clean_title(title);
    let artist_norm = normalize_alnum(&artist_clean);
    let artist_is_generic = artist_norm.is_empty()
        || artist_norm == "artistasdesconocido"
        || artist_norm == "youtube";
    // Si el título trae "Artista - Título" y el artista falta o coincide con el prefijo,
    // separamos para mejorar el match contra LRCLIB.
    if let Some((a, t)) = meta::split_artist_title(&title_clean) {
        let a_norm = normalize_alnum(&a);
        if artist_is_generic || artist_norm == a_norm {
            title_clean = t;
            if artist_is_generic {
                artist_clean = a;
            }
        }
    }
    (artist_clean, title_clean)
}

/// Clave de caché automática (independiente de la pista concreta).
pub fn auto_cache_key(artist: &str, title: &str) -> String {
    format!(
        "auto:{}|{}",
        normalize_alnum(artist),
        normalize_alnum(title)
    )
}

/// Clave de caché para una elección manual de letra de una pista concreta.
pub fn manual_cache_key(track_id: i64) -> String {
    format!("manual:{track_id}")
}

/// Clave automática para una pista ya normalizada.
pub fn auto_key_for_track(track: &Track) -> String {
    let (artist, title) = normalize_for_lookup(&track.artist, &track.title);
    auto_cache_key(&artist, &title)
}

/// Resuelve las letras de una pista en segundo plano (caché manual → caché automática → red).
/// Emite siempre `LyricsResolved` (también para no encontrado o error).
pub fn resolve_track_lyrics(
    rt: &tokio::runtime::Handle,
    paths: &AppPaths,
    db: Db,
    client: Arc<LrclibClient>,
    track: Track,
    sink: EventSink,
    force_refresh: bool,
) {
    let manual_key = manual_cache_key(track.id);
    let (artist_q, title_q) = normalize_for_lookup(&track.artist, &track.title);
    let auto_key = auto_cache_key(&artist_q, &title_q);
    let artist_norm = normalize_alnum(&artist_q);
    let title_norm = normalize_alnum(&title_q);
    let _paths = paths.clone();

    rt.spawn(async move {
        let track_id = track.id;
        let db_read = db.clone();
        let manual_key_c = manual_key.clone();
        let auto_key_c = auto_key.clone();
        let cached = tokio::task::spawn_blocking(move || {
            if let Some(rec) = db_read.lyrics_cache_get(&manual_key_c) {
                return Some(rec);
            }
            if !force_refresh {
                if let Some(rec) = db_read.lyrics_cache_get(&auto_key_c) {
                    return Some(rec);
                }
            }
            None
        })
        .await
        .ok()
        .flatten();

        if let Some(rec) = cached {
            let outcome = LyricsOutcome::from_record(rec);
            sink.emit(AppEvent::LyricsResolved {
                track_id,
                outcome,
                from_cache: true,
            });
            return;
        }

        if title_q.trim().is_empty() {
            sink.emit(AppEvent::LyricsResolved {
                track_id,
                outcome: LyricsOutcome::not_found(),
                from_cache: false,
            });
            return;
        }

        let album = {
            let a = track.album.trim();
            if a.is_empty() || a.eq_ignore_ascii_case("YouTube") || a.eq_ignore_ascii_case("NA") {
                None
            } else {
                Some(a.to_string())
            }
        };
        let duration = if track.duration_ms > 0 {
            Some(track.duration_ms as f64 / 1000.0)
        } else {
            None
        };

        let result = client
            .lookup(&artist_q, &title_q, album.as_deref(), duration)
            .await;

        match result {
            Ok(found) => {
                let record = match found {
                    Some(rec) => rec,
                    None => LrclibRecord {
                        track_name: Some(title_q.clone()),
                        artist_name: Some(artist_q.clone()),
                        ..Default::default()
                    },
                };
                let outcome = LyricsOutcome::from_record(record.clone());
                if outcome.status != LyricsStatus::NotFound || record.synced_lyrics.is_some() || record.plain_lyrics.is_some() || record.instrumental.is_some() {
                    let db_write = db.clone();
                    let key = auto_key.clone();
                    let dur_ms = track.duration_ms;
                    let rec_c = record;
                    let _ = tokio::task::spawn_blocking(move || {
                        db_write.lyrics_cache_put(&key, &artist_norm, &title_norm, dur_ms, &rec_c, false)
                    })
                    .await;
                }
                sink.emit(AppEvent::LyricsResolved {
                    track_id,
                    outcome,
                    from_cache: false,
                });
            }
            Err(e) => {
                log::warn!("LRCLIB falló para '{title_q}' de '{artist_q}': {e}");
                sink.emit(AppEvent::LyricsResolved {
                    track_id,
                    outcome: LyricsOutcome::error(e.to_string()),
                    from_cache: false,
                });
            }
        }
    });
}

/// Guarda una elección manual de letra para la pista y notifica a la UI.
pub fn apply_manual_choice(
    _paths: &AppPaths,
    db: &Db,
    track: &Track,
    record: LrclibRecord,
    sink: &EventSink,
) {
    let (artist_q, title_q) = normalize_for_lookup(&track.artist, &track.title);
    let artist_norm = normalize_alnum(&artist_q);
    let title_norm = normalize_alnum(&title_q);
    let key = manual_cache_key(track.id);
    let outcome = LyricsOutcome::from_record(record.clone());
    match db.lyrics_cache_put(
        &key,
        &artist_norm,
        &title_norm,
        track.duration_ms,
        &record,
        true,
    ) {
        Ok(()) => {
            sink.emit(AppEvent::LyricsResolved {
                track_id: track.id,
                outcome,
                from_cache: false,
            });
        }
        Err(e) => {
            sink.toast(format!("No se pudo guardar la letra elegida: {e}"));
        }
    }
}

/// Lanza una búsqueda manual en LRCLIB y emite `ManualSearchFinished`.
pub fn manual_search(
    rt: &tokio::runtime::Handle,
    client: Arc<LrclibClient>,
    request_id: u64,
    query: String,
    sink: EventSink,
) {
    rt.spawn(async move {
        let result = match client.search(&query).await {
            Ok(mut records) => {
                records.sort_by(|a, b| {
                    b.has_synced()
                        .cmp(&a.has_synced())
                        .then_with(|| b.has_plain().cmp(&a.has_plain()))
                        .then_with(|| a.title().to_lowercase().cmp(&b.title().to_lowercase()))
                });
                records.truncate(60);
                Ok(records)
            }
            Err(e) => Err(e.to_string()),
        };
        sink.emit(AppEvent::ManualSearchFinished { request_id, result });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_youtube_style_titles() {
        let (a, t) = normalize_for_lookup(
            "Rick Astley",
            "Rick Astley - Never Gonna Give You Up (Official Video) (4K Remaster)",
        );
        assert_eq!(a, "Rick Astley");
        assert_eq!(t, "Never Gonna Give You Up");
        assert_eq!(auto_cache_key(&a, &t), "auto:rickastley|nevergonnagiveyouup");
    }

    #[test]
    fn outcome_statuses() {
        let synced = LrclibRecord {
            track_name: Some("T".into()),
            artist_name: Some("A".into()),
            synced_lyrics: Some("[00:01.00]hola\n[00:02.00]mundo".into()),
            plain_lyrics: Some("hola\nmundo".into()),
            ..Default::default()
        };
        let out = LyricsOutcome::from_record(synced);
        assert_eq!(out.status, LyricsStatus::Synced);
        assert_eq!(out.badge(), LyricsBadge::Synced);
        assert_eq!(out.document.lines.len(), 2);

        let plain = LrclibRecord {
            plain_lyrics: Some("linea 1\nlinea 2\n".into()),
            ..Default::default()
        };
        let out = LyricsOutcome::from_record(plain);
        assert_eq!(out.status, LyricsStatus::Plain);
        assert_eq!(out.plain_lines, vec!["linea 1", "linea 2"]);

        let inst = LrclibRecord {
            instrumental: Some(true),
            ..Default::default()
        };
        assert_eq!(LyricsOutcome::from_record(inst).status, LyricsStatus::Instrumental);

        let none = LrclibRecord::default();
        assert_eq!(LyricsOutcome::from_record(none).status, LyricsStatus::NotFound);
        assert!(!LyricsOutcome::not_found().has_content());
        assert_eq!(LyricsOutcome::error("x".into()).status, LyricsStatus::Error);
    }
}
