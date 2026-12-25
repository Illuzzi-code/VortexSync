//! Caché LRU de texturas de portadas en memoria (subidas a la GPU vía egui).

use crate::app::VortexApp;
use crate::events::CoverKind;
use crate::library::covers;
use crate::model::Track;
use eframe::egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use lru::LruCache;
use std::num::NonZeroUsize;
use std::path::Path;

#[derive(Clone, Copy, Debug)]
pub struct TexRef {
    pub id: TextureId,
    pub size: [usize; 2],
}

pub struct TextureCache {
    lru: LruCache<String, TextureHandle>,
}

impl TextureCache {
    pub fn new(capacity: usize) -> Self {
        let cap = NonZeroUsize::new(capacity.max(1)).unwrap_or(NonZeroUsize::MIN);
        Self {
            lru: LruCache::new(cap),
        }
    }

    pub fn get(&mut self, key: &str) -> Option<TexRef> {
        self.lru.get(key).map(|handle| TexRef {
            id: handle.id(),
            size: handle.size(),
        })
    }

    pub fn put(&mut self, key: String, handle: TextureHandle) {
        self.lru.put(key, handle);
    }

    pub fn load_from_disk(&mut self, ctx: &Context, key: &str, path: &Path) -> Option<TexRef> {
        if let Some(t) = self.get(key) {
            return Some(t);
        }
        let (w, h, rgba) = covers::load_rgba(path)?;
        if w == 0 || h == 0 || rgba.len() != w * h * 4 {
            return None;
        }
        let image = ColorImage::from_rgba_unmultiplied([w, h], &rgba);
        let handle = ctx.load_texture(format!("vx-cover-{key}"), image, TextureOptions::LINEAR);
        let reference = TexRef {
            id: handle.id(),
            size: [w, h],
        };
        self.put(key.to_string(), handle);
        Some(reference)
    }
}

impl VortexApp {
    /// Devuelve la textura de la miniatura de una pista, cargándola de disco o
    /// programando su extracción en segundo plano si aún no existe.
    pub(crate) fn thumb_tex(&mut self, ctx: &Context, track: &Track) -> Option<TexRef> {
        self.cover_tex(ctx, track, CoverKind::Thumb)
    }

    /// Devuelve la textura de la portada grande de una pista.
    pub(crate) fn full_tex(&mut self, ctx: &Context, track: &Track) -> Option<TexRef> {
        self.cover_tex(ctx, track, CoverKind::Full)
    }

    fn cover_tex(&mut self, ctx: &Context, track: &Track, kind: CoverKind) -> Option<TexRef> {
        let key = covers::track_cover_key(track);
        let disk_path = match kind {
            CoverKind::Thumb => self.paths.thumb_cover_cache(&key),
            CoverKind::Full => self.paths.full_cover_cache(&key),
        };
        let cached = match kind {
            CoverKind::Thumb => self.thumb_cache.get(&key),
            CoverKind::Full => self.full_cache.get(&key),
        };
        if let Some(t) = cached {
            return Some(t);
        }
        if self.missing_covers.contains(&key) {
            return None;
        }
        if disk_path.is_file() {
            let loaded = match kind {
                CoverKind::Thumb => self.thumb_cache.load_from_disk(ctx, &key, &disk_path),
                CoverKind::Full => self.full_cache.load_from_disk(ctx, &key, &disk_path),
            };
            if loaded.is_none() {
                self.missing_covers.insert(key);
            }
            return loaded;
        }
        if self.pending_covers.insert(key.clone()) {
            covers::spawn_ensure_cover(
                &self.rt,
                self.paths.clone(),
                self.db.clone(),
                track.clone(),
                self.config.profile,
                self.sink.clone(),
            );
        }
        None
    }
}
