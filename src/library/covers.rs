//! Portadas y miniaturas: extracción (tag embebido, sidecar o miniatura de YouTube),
//! redimensionado y caché en disco. El trabajo pesado corre en `spawn_blocking`.

use crate::config::{AppPaths, PerformanceProfile};
use crate::events::{AppEvent, CoverKind, EventSink};
use crate::library::db::Db;
use crate::library::meta;
use crate::model::Track;
use crate::util::stable_hash;
use image::imageops::FilterType;
use image::DynamicImage;
use std::path::{Path, PathBuf};

/// Clave estable de caché para la portada de una pista.
pub fn track_cover_key(track: &Track) -> String {
    format!("{:016x}", stable_hash(&track.key_string()))
}

pub fn thumb_file(paths: &AppPaths, key: &str) -> PathBuf {
    paths.thumb_cover_cache(key)
}

pub fn full_file(paths: &AppPaths, key: &str) -> PathBuf {
    paths.full_cover_cache(key)
}

/// Busca una imagen sidecar con el mismo nombre base que el archivo multimedia.
pub fn sidecar_image(media: &Path) -> Option<PathBuf> {
    let dir = media.parent()?;
    let stem = media.file_stem()?;
    for ext in ["jpg", "jpeg", "png", "webp"] {
        let candidate = dir.join(format!("{}.{}", stem.to_string_lossy(), ext));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    // Fallback habitual: cover.jpg / folder.jpg en la misma carpeta.
    for name in ["cover.jpg", "folder.jpg", "front.jpg"] {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn source_bytes(track: &Track) -> Option<Vec<u8>> {
    if let Some(cover) = track.cover_path.as_ref().filter(|p| p.is_file()) {
        if let Ok(bytes) = std::fs::read(cover) {
            if !bytes.is_empty() {
                return Some(bytes);
            }
        }
    }
    if let Some(sidecar) = sidecar_image(&track.path) {
        if let Ok(bytes) = std::fs::read(&sidecar) {
            if !bytes.is_empty() {
                return Some(bytes);
            }
        }
    }
    // Último recurso: portada embebida en los tags (solo tiene sentido en archivos locales;
    // en videos de YouTube no hay tags, pero leer el archivo no es caro si falla).
    let embedded = meta::read_local_meta(&track.path).picture;
    embedded.filter(|b| !b.is_empty())
}

fn save_jpeg(img: &DynamicImage, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("creando {}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension("tmp.jpg");
    let rgb = DynamicImage::ImageRgb8(img.to_rgb8());
    rgb.save(&tmp)
        .map_err(|e| format!("guardando {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("renombrando portada {}: {e}", path.display())
    })
}

/// Genera y guarda la portada completa y la miniatura si faltan en disco.
fn ensure_cover_blocking(
    paths: &AppPaths,
    db: &Db,
    track: &Track,
    profile: PerformanceProfile,
    key: &str,
) -> (bool, bool) {
    let thumb = paths.thumb_cover_cache(key);
    let full = paths.full_cover_cache(key);
    let had_thumb = thumb.is_file();
    let had_full = full.is_file();
    if had_thumb && had_full {
        return (true, true);
    }
    let Some(bytes) = source_bytes(track) else {
        return (had_thumb, had_full);
    };
    let Ok(img) = image::load_from_memory(&bytes) else {
        return (had_thumb, had_full);
    };

    let full_ok = if had_full {
        true
    } else {
        let resized = fit_within(&img, profile.cover_full_px());
        save_jpeg(&resized, &full).is_ok()
    };
    let thumb_ok = if had_thumb {
        true
    } else {
        let resized = fit_within(&img, profile.thumb_px().saturating_mul(2));
        save_jpeg(&resized, &thumb).is_ok()
    };
    if full_ok {
        let full_str = full.to_string_lossy().to_string();
        let already = track
            .cover_path
            .as_ref()
            .map(|p| p == &full)
            .unwrap_or(false);
        if !already {
            let _ = db.set_cover_path(track.id, &full_str);
        }
    }
    (thumb_ok, full_ok)
}

fn fit_within(img: &DynamicImage, max_side: u32) -> DynamicImage {
    let (w, h) = (img.width(), img.height());
    if w <= max_side && h <= max_side {
        return img.clone();
    }
    let scale = max_side as f32 / w.max(h) as f32;
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    img.resize_exact(nw, nh, FilterType::Triangle)
}

/// Lanza en segundo plano la extracción/redimensionado de la portada de una pista.
/// Emite `CoverReady` por cada variante (miniatura y portada completa).
pub fn spawn_ensure_cover(
    rt: &tokio::runtime::Handle,
    paths: AppPaths,
    db: Db,
    track: Track,
    profile: PerformanceProfile,
    sink: EventSink,
) {
    let key = track_cover_key(&track);
    rt.spawn_blocking(move || {
        let (thumb_ok, full_ok) = ensure_cover_blocking(&paths, &db, &track, profile, &key);
        sink.emit(AppEvent::CoverReady {
            cache_key: key.clone(),
            kind: CoverKind::Thumb,
            ok: thumb_ok,
        });
        if full_ok {
            sink.emit(AppEvent::CoverReady {
                cache_key: key,
                kind: CoverKind::Full,
                ok: true,
            });
        }
    });
}

/// Carga una imagen de disco como RGBA8 para subirla a textura en la UI.
pub fn load_rgba(path: &Path) -> Option<(usize, usize, Vec<u8>)> {
    let img = image::open(path).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Some((w as usize, h as usize, rgba.into_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_within_keeps_aspect_ratio() {
        let img = DynamicImage::new_rgb8(1600, 800);
        let out = fit_within(&img, 640);
        assert_eq!((out.width(), out.height()), (640, 320));
        let small = DynamicImage::new_rgb8(100, 50);
        let out = fit_within(&small, 640);
        assert_eq!((out.width(), out.height()), (100, 50));
    }
}
