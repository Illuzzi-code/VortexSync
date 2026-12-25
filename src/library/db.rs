//! Persistencia SQLite: biblioteca, caché de letras y marcadores del scrubber.

use crate::lyrics::LrclibRecord;
use crate::model::{LyricsBadge, Marker, NewTrack, Track, TrackSource};
use crate::util::{lock_or_recover, now_unix};
use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
}

#[derive(Debug, Default)]
pub struct LyricsCacheIndex {
    /// Claves automáticas (`auto:artista|titulo`) y de pista (`track:id`).
    pub by_key: HashMap<String, LyricsBadge>,
    pub manual: HashMap<i64, LyricsBadge>,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)
            .with_context(|| format!("abriendo base de datos {}", path.display()))?;
        conn.busy_timeout(Duration::from_secs(4))
            .context("configurando busy_timeout")?;
        let _: String = conn
            .query_row("PRAGMA journal_mode = WAL;", [], |row| row.get(0))
            .unwrap_or_else(|_| "wal".to_string());
        conn.execute_batch("PRAGMA synchronous = NORMAL;")
            .context("configurando synchronous")?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.migrate()?;
        Ok(db)
    }

    fn migrate(&self) -> Result<()> {
        let conn = lock_or_recover(&self.conn);
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS tracks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                path TEXT NOT NULL UNIQUE,
                title TEXT NOT NULL DEFAULT '',
                artist TEXT NOT NULL DEFAULT '',
                album TEXT NOT NULL DEFAULT '',
                duration_ms INTEGER NOT NULL DEFAULT 0,
                source TEXT NOT NULL DEFAULT 'local',
                has_video INTEGER NOT NULL DEFAULT 0,
                cover_path TEXT,
                youtube_id TEXT,
                added_at INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_tracks_added ON tracks(added_at DESC, id DESC);
            CREATE TABLE IF NOT EXISTS lyrics_cache (
                cache_key TEXT PRIMARY KEY,
                artist_norm TEXT NOT NULL DEFAULT '',
                track_norm TEXT NOT NULL DEFAULT '',
                duration_ms INTEGER NOT NULL DEFAULT 0,
                record_json TEXT NOT NULL,
                manual INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS markers (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                track_id INTEGER NOT NULL,
                time_ms INTEGER NOT NULL,
                label TEXT NOT NULL DEFAULT '',
                UNIQUE(track_id, time_ms)
            );
            "#,
        )
        .context("creando esquema SQLite")?;
        Ok(())
    }

    // ------------------------------------------------------------------ tracks

    fn row_to_track(row: &rusqlite::Row<'_>) -> rusqlite::Result<Track> {
        let path: String = row.get("path")?;
        let cover_path: Option<String> = row.get("cover_path")?;
        let source: String = row.get("source")?;
        let has_video: i64 = row.get("has_video")?;
        Ok(Track {
            id: row.get("id")?,
            path: PathBuf::from(path),
            title: row.get("title")?,
            artist: row.get("artist")?,
            album: row.get("album")?,
            duration_ms: row.get("duration_ms")?,
            source: TrackSource::from_str(&source),
            has_video: has_video != 0,
            cover_path: cover_path.filter(|s| !s.is_empty()).map(PathBuf::from),
            youtube_id: row.get("youtube_id")?,
            added_at: row.get("added_at")?,
            lyrics_badge: LyricsBadge::Unknown,
        })
    }

    /// Inserta una pista si su ruta no existe. Devuelve `(id, insertada)`.
    pub fn insert_if_absent(&self, new: &NewTrack) -> Result<(i64, bool)> {
        let conn = lock_or_recover(&self.conn);
        let path = new.path.to_string_lossy().to_string();
        let inserted = conn
            .execute(
                "INSERT OR IGNORE INTO tracks
                 (path, title, artist, album, duration_ms, source, has_video, cover_path, youtube_id, added_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    path,
                    new.title,
                    new.artist,
                    new.album,
                    new.duration_ms,
                    new.source.as_str(),
                    new.has_video as i64,
                    new.cover_path.as_deref(),
                    new.youtube_id.as_deref(),
                    now_unix(),
                ],
            )
            .context("insertando pista")?;
        let id: i64 = conn
            .query_row("SELECT id FROM tracks WHERE path = ?1", params![path], |r| r.get(0))
            .context("recuperando id de pista")?;
        Ok((id, inserted > 0))
    }

    /// Inserta o actualiza metadatos (usado por descargas de YouTube y playlists).
    pub fn upsert_track_meta(&self, new: &NewTrack) -> Result<i64> {
        let conn = lock_or_recover(&self.conn);
        let path = new.path.to_string_lossy().to_string();
        conn.query_row(
            "INSERT INTO tracks
             (path, title, artist, album, duration_ms, source, has_video, cover_path, youtube_id, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(path) DO UPDATE SET
                title = CASE WHEN excluded.title <> '' THEN excluded.title ELSE tracks.title END,
                artist = excluded.artist,
                album = excluded.album,
                duration_ms = CASE WHEN excluded.duration_ms > 0 THEN excluded.duration_ms ELSE tracks.duration_ms END,
                source = excluded.source,
                has_video = excluded.has_video,
                cover_path = COALESCE(excluded.cover_path, tracks.cover_path),
                youtube_id = COALESCE(excluded.youtube_id, tracks.youtube_id)
             RETURNING id",
            params![
                path,
                new.title,
                new.artist,
                new.album,
                new.duration_ms,
                new.source.as_str(),
                new.has_video as i64,
                new.cover_path.as_deref(),
                new.youtube_id.as_deref(),
                now_unix(),
            ],
            |r| r.get(0),
        )
        .context("guardando metadatos de pista")
    }

    pub fn list_tracks(&self) -> Result<Vec<Track>> {
        let conn = lock_or_recover(&self.conn);
        let mut stmt = conn
            .prepare(
                "SELECT id, path, title, artist, album, duration_ms, source, has_video,
                        cover_path, youtube_id, added_at
                 FROM tracks ORDER BY added_at DESC, id DESC",
            )
            .context("preparando listado de pistas")?;
        let rows = stmt
            .query_map([], |row| Self::row_to_track(row))
            .context("consultando pistas")?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.context("leyendo fila de pista")?);
        }
        Ok(out)
    }

    pub fn get_track(&self, id: i64) -> Result<Option<Track>> {
        let conn = lock_or_recover(&self.conn);
        conn.query_row(
            "SELECT id, path, title, artist, album, duration_ms, source, has_video,
                    cover_path, youtube_id, added_at
             FROM tracks WHERE id = ?1",
            params![id],
            Self::row_to_track,
        )
        .optional()
        .context("consultando pista")
    }

    pub fn update_duration(&self, id: i64, duration_ms: i64) -> Result<()> {
        if duration_ms <= 0 {
            return Ok(());
        }
        let conn = lock_or_recover(&self.conn);
        conn.execute(
            "UPDATE tracks SET duration_ms = ?1 WHERE id = ?2",
            params![duration_ms, id],
        )
        .context("actualizando duración")?;
        Ok(())
    }

    pub fn set_cover_path(&self, id: i64, cover_path: &str) -> Result<()> {
        let conn = lock_or_recover(&self.conn);
        conn.execute(
            "UPDATE tracks SET cover_path = ?1 WHERE id = ?2",
            params![cover_path, id],
        )
        .context("actualizando portada")?;
        Ok(())
    }

    pub fn delete_track(&self, id: i64) -> Result<()> {
        let conn = lock_or_recover(&self.conn);
        conn.execute("DELETE FROM markers WHERE track_id = ?1", params![id])
            .context("borrando marcadores")?;
        conn.execute("DELETE FROM tracks WHERE id = ?1", params![id])
            .context("borrando pista")?;
        Ok(())
    }

    /// Borra pistas locales cuyo archivo ya no existe. Devuelve los ids eliminados.
    pub fn prune_missing(&self) -> Result<Vec<i64>> {
        let tracks = self.list_tracks()?;
        let mut removed = Vec::new();
        for track in tracks {
            if track.source == TrackSource::Local && !track.path.is_file() {
                self.delete_track(track.id)?;
                removed.push(track.id);
            }
        }
        Ok(removed)
    }

    // ------------------------------------------------------------------ markers

    pub fn add_marker(&self, track_id: i64, time_ms: i64, label: &str) -> Result<()> {
        let conn = lock_or_recover(&self.conn);
        conn.execute(
            "INSERT OR IGNORE INTO markers (track_id, time_ms, label) VALUES (?1, ?2, ?3)",
            params![track_id, time_ms.max(0), label],
        )
        .context("guardando marcador")?;
        Ok(())
    }

    pub fn markers(&self, track_id: i64) -> Result<Vec<Marker>> {
        let conn = lock_or_recover(&self.conn);
        let mut stmt = conn
            .prepare("SELECT id, time_ms, label FROM markers WHERE track_id = ?1 ORDER BY time_ms ASC")
            .context("preparando marcadores")?;
        let rows = stmt
            .query_map(params![track_id], |row| {
                Ok(Marker {
                    id: row.get(0)?,
                    time_ms: row.get(1)?,
                    label: row.get(2)?,
                })
            })
            .context("consultando marcadores")?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.context("leyendo marcador")?);
        }
        Ok(out)
    }

    // ------------------------------------------------------------------ lyrics cache

    pub fn lyrics_cache_get(&self, key: &str) -> Option<LrclibRecord> {
        let conn = lock_or_recover(&self.conn);
        let json: Option<String> = conn
            .query_row(
                "SELECT record_json FROM lyrics_cache WHERE cache_key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        json.and_then(|raw| serde_json::from_str::<LrclibRecord>(&raw).ok())
    }

    pub fn lyrics_cache_put(
        &self,
        key: &str,
        artist_norm: &str,
        track_norm: &str,
        duration_ms: i64,
        record: &LrclibRecord,
        manual: bool,
    ) -> Result<()> {
        let json = serde_json::to_string(record).context("serializando letra")?;
        let conn = lock_or_recover(&self.conn);
        conn.execute(
            "INSERT INTO lyrics_cache
                (cache_key, artist_norm, track_norm, duration_ms, record_json, manual, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(cache_key) DO UPDATE SET
                artist_norm = excluded.artist_norm,
                track_norm = excluded.track_norm,
                duration_ms = excluded.duration_ms,
                record_json = excluded.record_json,
                manual = excluded.manual,
                updated_at = excluded.updated_at",
            params![
                key,
                artist_norm,
                track_norm,
                duration_ms,
                json,
                manual as i64,
                now_unix()
            ],
        )
        .context("guardando letra en caché")?;
        Ok(())
    }

    pub fn lyrics_cache_has(&self, key: &str) -> bool {
        let conn = lock_or_recover(&self.conn);
        conn.query_row(
            "SELECT 1 FROM lyrics_cache WHERE cache_key = ?1",
            params![key],
            |_| Ok(()),
        )
        .optional()
        .ok()
        .flatten()
        .is_some()
    }

    /// Índice ligero para pintar badges de letras en la biblioteca sin consultar por fila.
    pub fn lyrics_cache_index(&self) -> LyricsCacheIndex {
        let mut index = LyricsCacheIndex::default();
        let conn = lock_or_recover(&self.conn);
        let Ok(mut stmt) = conn.prepare("SELECT cache_key, record_json, manual FROM lyrics_cache") else {
            return index;
        };
        let Ok(rows) = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        }) else {
            return index;
        };
        for row in rows.flatten() {
            let (key, raw, manual) = row;
            let Ok(rec) = serde_json::from_str::<LrclibRecord>(&raw) else {
                continue;
            };
            let badge = if rec.has_synced() {
                LyricsBadge::Synced
            } else if rec.has_plain() {
                LyricsBadge::Plain
            } else if rec.is_instrumental() {
                LyricsBadge::Instrumental
            } else {
                continue;
            };
            if let Some(id_str) = key.strip_prefix("manual:") {
                if let Ok(id) = id_str.parse::<i64>() {
                    if manual != 0 {
                        index.manual.insert(id, badge);
                    } else {
                        index.by_key.insert(key, badge);
                    }
                    continue;
                }
            }
            index.by_key.insert(key, badge);
        }
        index
    }
}
