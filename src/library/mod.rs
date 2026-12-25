//! Biblioteca local: índice SQLite, escaneo de carpetas, importación de descargas y portadas.

pub mod covers;
pub mod db;
pub mod meta;

use crate::config::{AppPaths, PerformanceProfile};
use crate::events::{AppEvent, DownloadOutcome, EventSink};
use crate::lyrics;
use crate::model::{
    is_supported_media, is_video_extension, NewTrack, Track, TrackSource,
};
use crate::util::now_unix;
use db::Db;
use std::path::Path;

/// Carga las pistas de la base de datos y les asigna el badge de letras desde la caché.
pub fn reload_tracks(db: &Db) -> Vec<Track> {
    let index = db.lyrics_cache_index();
    let mut tracks = match db.list_tracks() {
        Ok(t) => t,
        Err(e) => {
            log::error!("No se pudo listar la biblioteca: {e}");
            Vec::new()
        }
    };
    for track in &mut tracks {
        if let Some(badge) = index.manual.get(&track.id) {
            track.lyrics_badge = *badge;
        } else {
            let key = lyrics::auto_key_for_track(track);
            if let Some(badge) = index.by_key.get(&key) {
                track.lyrics_badge = *badge;
            }
        }
    }
    tracks
}

/// Escanea `library_dir` en segundo plano, indexa archivos nuevos y elimina pistas locales
/// cuyo archivo ya no existe. Emite `LibraryUpdated` y `ScanFinished`.
pub fn spawn_scan(
    rt: &tokio::runtime::Handle,
    db: Db,
    library_dir: std::path::PathBuf,
    sink: EventSink,
) {
    rt.spawn_blocking(move || {
        let mut errors: Vec<String> = Vec::new();
        let mut added = 0usize;
        if let Err(e) = std::fs::create_dir_all(&library_dir) {
            errors.push(format!(
                "No se pudo crear la carpeta de biblioteca {}: {e}",
                library_dir.display()
            ));
        } else {
            let walker = walkdir::WalkDir::new(&library_dir)
                .max_depth(5)
                .follow_links(false)
                .into_iter()
                .filter_entry(|e| e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'));
            for entry in walker {
                match entry {
                    Ok(e) if e.file_type().is_file() => {
                        let path = e.path();
                        let name = e.file_name().to_string_lossy();
                        if name.starts_with('.') || !is_supported_media(path) {
                            continue;
                        }
                        let tags = meta::read_local_tags(path);
                        let ext = path
                            .extension()
                            .and_then(|s| s.to_str())
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        let new_track = NewTrack {
                            path: path.to_path_buf(),
                            title: tags.title,
                            artist: tags.artist,
                            album: tags.album,
                            duration_ms: tags.duration_ms,
                            source: TrackSource::Local,
                            has_video: is_video_extension(&ext),
                            cover_path: None,
                            youtube_id: None,
                        };
                        match db.insert_if_absent(&new_track) {
                            Ok((_, true)) => added += 1,
                            Ok((_, false)) => {}
                            Err(e) => errors.push(format!("{}: {e}", path.display())),
                        }
                    }
                    Ok(_) => {}
                    Err(e) => {
                        if errors.len() < 12 {
                            errors.push(e.to_string());
                        }
                    }
                }
            }
        }
        if let Err(e) = db.prune_missing() {
            errors.push(format!("Limpiando pistas inexistentes: {e}"));
        }
        sink.emit(AppEvent::LibraryUpdated);
        sink.emit(AppEvent::ScanFinished { added, errors });
    });
}

/// Importa una descarga completada a la biblioteca (metadatos derivados de YouTube +
/// tags del archivo), genera sus portadas en segundo plano y emite `DownloadImported`.
#[allow(clippy::too_many_arguments)]
pub fn spawn_import_download(
    rt: &tokio::runtime::Handle,
    paths: AppPaths,
    db: Db,
    profile: PerformanceProfile,
    outcome: DownloadOutcome,
    auto_play: bool,
    sink: EventSink,
) {
    let rt_worker = rt.clone();
    rt.spawn_blocking(move || {
        let file = outcome.path.clone();
        if !file.is_file() {
            sink.toast(format!(
                "La descarga terminó pero el archivo no existe: {}",
                file.display()
            ));
            return;
        }
        let tags = meta::read_local_tags(&file);
        let (derived_title, derived_artist, derived_album) =
            meta::derive_yt_meta(&outcome.raw_title, &outcome.uploader, &outcome.album);
        let title = if derived_title.trim().is_empty() {
            tags.title.clone()
        } else {
            derived_title
        };
        let artist = if derived_artist.trim().is_empty() {
            tags.artist.clone()
        } else {
            derived_artist
        };
        let album = if derived_album.trim().is_empty() {
            tags.album.clone()
        } else {
            derived_album
        };
        let duration_ms = if outcome.duration_ms > 0 {
            outcome.duration_ms
        } else {
            tags.duration_ms
        };
        let ext = file
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let new_track = NewTrack {
            path: file.clone(),
            title: title.clone(),
            artist,
            album,
            duration_ms,
            source: TrackSource::YouTube,
            has_video: is_video_extension(&ext),
            cover_path: outcome
                .thumbnail
                .as_ref()
                .map(|p| p.to_string_lossy().to_string()),
            youtube_id: outcome.youtube_id.clone(),
        };
        match db.upsert_track_meta(&new_track) {
            Ok(track_id) => {
                if let Ok(Some(track)) = db.get_track(track_id) {
                    covers::spawn_ensure_cover(
                        &rt_worker,
                        paths.clone(),
                        db.clone(),
                        track,
                        profile,
                        sink.clone(),
                    );
                }
                sink.emit(AppEvent::LibraryUpdated);
                sink.emit(AppEvent::DownloadImported {
                    track_id,
                    title,
                    auto_play,
                });
            }
            Err(e) => {
                sink.toast(format!(
                    "Descarga completada, pero no se pudo importar a la biblioteca: {e}"
                ));
            }
        }
    });
}

/// Indexa archivos o carpetas soltados en la ventana (sin copiarlos). Emite `LibraryUpdated`
/// y `ScanFinished` con el número de pistas nuevas.
pub fn spawn_import_paths(
    rt: &tokio::runtime::Handle,
    db: Db,
    inputs: Vec<std::path::PathBuf>,
    sink: EventSink,
) {
    rt.spawn_blocking(move || {
        let mut files: Vec<std::path::PathBuf> = Vec::new();
        for input in inputs {
            if input.is_file() {
                if is_supported_media(&input) {
                    files.push(input);
                }
            } else if input.is_dir() {
                let walker = walkdir::WalkDir::new(&input)
                    .max_depth(5)
                    .follow_links(false)
                    .into_iter()
                    .filter_entry(|e| e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'));
                for entry in walker.flatten() {
                    if entry.file_type().is_file() {
                        let p = entry.path();
                        let name = entry.file_name().to_string_lossy();
                        if !name.starts_with('.') && is_supported_media(p) {
                            files.push(p.to_path_buf());
                        }
                    }
                }
            }
        }
        let mut added = 0usize;
        let mut errors = Vec::new();
        for path in files {
            let tags = meta::read_local_tags(&path);
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let new_track = NewTrack {
                path: path.clone(),
                title: tags.title,
                artist: tags.artist,
                album: tags.album,
                duration_ms: tags.duration_ms,
                source: TrackSource::Local,
                has_video: is_video_extension(&ext),
                cover_path: None,
                youtube_id: None,
            };
            match db.insert_if_absent(&new_track) {
                Ok((_, true)) => added += 1,
                Ok((_, false)) => {}
                Err(e) => {
                    if errors.len() < 8 {
                        errors.push(format!("{}: {e}", path.display()));
                    }
                }
            }
        }
        sink.emit(AppEvent::LibraryUpdated);
        sink.emit(AppEvent::ScanFinished { added, errors });
    });
}

/// Elimina de la biblioteca las pistas cuyo archivo ya no existe (para pistas locales).
pub fn remove_missing(db: &Db) -> usize {
    db.prune_missing().map(|v| v.len()).unwrap_or(0)
}

/// Comprueba si una ruta está dentro de la carpeta de biblioteca (utilidad UI/ajustes).
pub fn is_inside_dir(path: &Path, dir: &Path) -> bool {
    path.starts_with(dir)
}

/// Marca de tiempo actual (reexportada para la UI).
pub fn current_timestamp() -> i64 {
    now_unix()
}
