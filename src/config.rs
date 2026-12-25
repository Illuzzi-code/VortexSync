//! Configuración persistente, rutas de la aplicación y perfiles de rendimiento.

use crate::model::QualityPreset;
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerformanceProfile {
    UltraLow,
    Balanced,
    BrutalGpu,
}

impl Default for PerformanceProfile {
    fn default() -> Self {
        Self::Balanced
    }
}

impl PerformanceProfile {
    pub const ALL: [PerformanceProfile; 3] = [
        PerformanceProfile::UltraLow,
        PerformanceProfile::Balanced,
        PerformanceProfile::BrutalGpu,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::UltraLow => "ULTRA LOW",
            Self::Balanced => "BALANCED",
            Self::BrutalGpu => "BRUTAL GPU",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::UltraLow => "LOW",
            Self::Balanced => "BAL",
            Self::BrutalGpu => "BRUTAL",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::UltraLow => "15 FPS de UI, video 320x180, sin sombras duras. Ideal para equipos muy modestos.",
            Self::Balanced => "30 FPS de UI, video 640x360 a 24 fps. El equilibrio recomendado.",
            Self::BrutalGpu => "60 FPS de UI, video 960x540 a 30 fps, sombras y más caché. Para estaciones de trabajo.",
        }
    }

    /// FPS objetivo del repintado de la interfaz.
    pub fn ui_fps(self) -> u64 {
        match self {
            Self::UltraLow => 15,
            Self::Balanced => 30,
            Self::BrutalGpu => 60,
        }
    }

    /// Resolución de decodificación de video (ancho; el alto se calcula 16:9).
    pub fn video_width(self) -> u32 {
        match self {
            Self::UltraLow => 320,
            Self::Balanced => 640,
            Self::BrutalGpu => 960,
        }
    }

    pub fn video_height(self) -> u32 {
        match self {
            Self::UltraLow => 180,
            Self::Balanced => 360,
            Self::BrutalGpu => 540,
        }
    }

    pub fn video_fps(self) -> u32 {
        match self {
            Self::UltraLow => 15,
            Self::Balanced => 24,
            Self::BrutalGpu => 30,
        }
    }

    /// Lado máximo de la portada completa en caché.
    pub fn cover_full_px(self) -> u32 {
        match self {
            Self::UltraLow => 480,
            Self::Balanced => 640,
            Self::BrutalGpu => 800,
        }
    }

    pub fn thumb_px(self) -> u32 {
        match self {
            Self::UltraLow => 96,
            Self::Balanced => 128,
            Self::BrutalGpu => 160,
        }
    }

    pub fn thumb_cache(self) -> usize {
        match self {
            Self::UltraLow => 64,
            Self::Balanced => 160,
            Self::BrutalGpu => 320,
        }
    }

    pub fn full_cache(self) -> usize {
        match self {
            Self::UltraLow => 6,
            Self::Balanced => 16,
            Self::BrutalGpu => 32,
        }
    }

    /// Descargas simultáneas (se aplica al iniciar la aplicación).
    pub fn download_concurrency(self) -> usize {
        match self {
            Self::UltraLow => 1,
            Self::Balanced => 2,
            Self::BrutalGpu => 2,
        }
    }

    /// Sombras duras offset (efecto neo-brutalista).
    pub fn hard_shadows(self) -> bool {
        !matches!(self, Self::UltraLow)
    }

    pub fn animations(self) -> bool {
        !matches!(self, Self::UltraLow)
    }

    pub fn async_workers(self) -> usize {
        match self {
            Self::UltraLow => 1,
            _ => 2,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::UltraLow => Self::Balanced,
            Self::Balanced => Self::BrutalGpu,
            Self::BrutalGpu => Self::UltraLow,
        }
    }

    pub fn parse_loose(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "ultra" | "ultra_low" | "ultra-low" | "low" | "ultralow" => Some(Self::UltraLow),
            "balanced" | "bal" | "default" => Some(Self::Balanced),
            "brutal" | "brutal_gpu" | "brutal-gpu" | "gpu" => Some(Self::BrutalGpu),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// Carpeta biblioteca / destino de descargas.
    pub library_dir: PathBuf,
    pub profile: PerformanceProfile,
    /// Volumen maestro 0..=100.
    pub volume: u8,
    /// Tamaño base de letra del panel de letras.
    pub lyrics_font_size: f32,
    pub download_preset: QualityPreset,
    pub download_auto_play: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            library_dir: PathBuf::new(),
            profile: PerformanceProfile::Balanced,
            volume: 80,
            lyrics_font_size: 19.0,
            download_preset: QualityPreset::AudioMp3,
            download_auto_play: false,
        }
    }
}

impl AppConfig {
    pub fn load(paths: &AppPaths) -> Self {
        let mut cfg: AppConfig = fs::read_to_string(&paths.config_file)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        cfg.sanitize(paths);
        cfg
    }

    pub fn sanitize(&mut self, paths: &AppPaths) {
        if self.library_dir.as_os_str().is_empty() {
            self.library_dir = paths.default_library_dir.clone();
        }
        self.volume = self.volume.min(100);
        self.lyrics_font_size = self.lyrics_font_size.clamp(14.0, 38.0);
    }

    pub fn save(&self, paths: &AppPaths) -> Result<()> {
        paths.ensure_dirs()?;
        let json = serde_json::to_string_pretty(self).context("serializando configuración")?;
        let tmp = paths.base.join("config.json.tmp");
        fs::write(&tmp, json).with_context(|| format!("escribiendo {}", tmp.display()))?;
        fs::rename(&tmp, &paths.config_file)
            .with_context(|| format!("renombrando configuración a {}", paths.config_file.display()))?;
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct AppPaths {
    pub base: PathBuf,
    pub config_file: PathBuf,
    pub db_file: PathBuf,
    pub covers_dir: PathBuf,
    pub thumbs_dir: PathBuf,
    pub bin_dir: PathBuf,
    pub tmp_dir: PathBuf,
    pub default_library_dir: PathBuf,
}

impl AppPaths {
    /// Descubre las rutas de datos. `VORTEXSYNC_DATA_DIR` permite aislar la instalación.
    pub fn discover() -> Result<Self> {
        let base = if let Some(dir) = std::env::var_os("VORTEXSYNC_DATA_DIR") {
            PathBuf::from(dir)
        } else if let Some(dir) = dirs::data_dir() {
            dir.join("VortexSync")
        } else if let Some(home) = dirs::home_dir() {
            home.join(".vortexsync")
        } else {
            return Err(anyhow!("no se pudo determinar un directorio de datos para VortexSync"));
        };

        let default_library_dir = if std::env::var_os("VORTEXSYNC_DATA_DIR").is_some() {
            base.join("library")
        } else if let Some(audio) = dirs::audio_dir() {
            audio.join("VortexSync")
        } else if let Some(home) = dirs::home_dir() {
            home.join("Music").join("VortexSync")
        } else {
            base.join("library")
        };

        let paths = Self {
            config_file: base.join("config.json"),
            db_file: base.join("library.db"),
            covers_dir: base.join("cache").join("covers"),
            thumbs_dir: base.join("cache").join("thumbs"),
            bin_dir: base.join("bin"),
            tmp_dir: base.join("tmp"),
            default_library_dir,
            base,
        };
        paths.ensure_dirs()?;
        Ok(paths)
    }

    pub fn ensure_dirs(&self) -> Result<()> {
        for dir in [
            &self.base,
            &self.covers_dir,
            &self.thumbs_dir,
            &self.bin_dir,
            &self.tmp_dir,
        ] {
            fs::create_dir_all(dir).with_context(|| format!("creando directorio {}", dir.display()))?;
        }
        Ok(())
    }

    /// Ruta de la caché de portada completa (jpg) para una pista.
    pub fn full_cover_cache(&self, hash_key: &str) -> PathBuf {
        self.covers_dir.join(format!("{hash_key}.jpg"))
    }

    /// Ruta de la miniatura (jpg) para una pista.
    pub fn thumb_cover_cache(&self, hash_key: &str) -> PathBuf {
        self.thumbs_dir.join(format!("{hash_key}.jpg"))
    }

    pub fn ensure_library_dir(dir: &Path) -> Result<()> {
        fs::create_dir_all(dir).with_context(|| format!("creando biblioteca {}", dir.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_are_ordered_by_power() {
        assert!(PerformanceProfile::UltraLow.ui_fps() < PerformanceProfile::Balanced.ui_fps());
        assert!(PerformanceProfile::Balanced.ui_fps() < PerformanceProfile::BrutalGpu.ui_fps());
        assert!(!PerformanceProfile::UltraLow.hard_shadows());
        assert!(PerformanceProfile::BrutalGpu.hard_shadows());
        assert_eq!(PerformanceProfile::Balanced.next(), PerformanceProfile::BrutalGpu);
        assert_eq!(
            PerformanceProfile::parse_loose("Brutal-GPU"),
            Some(PerformanceProfile::BrutalGpu)
        );
    }
}
