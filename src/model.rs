//! Modelos compartidos entre el núcleo, los motores y la interfaz.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackSource {
    Local,
    YouTube,
}

impl TrackSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::YouTube => "youtube",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "youtube" => Self::YouTube,
            _ => Self::Local,
        }
    }
}

/// Estado de letras para el badge de la biblioteca.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LyricsBadge {
    #[default]
    Unknown,
    Synced,
    Plain,
    Instrumental,
}

impl LyricsBadge {
    pub fn short(self) -> &'static str {
        match self {
            Self::Unknown => "",
            Self::Synced => "LYR",
            Self::Plain => "TXT",
            Self::Instrumental => "INST",
        }
    }
}

/// Pista indexada en la biblioteca local.
#[derive(Clone, Debug)]
pub struct Track {
    pub id: i64,
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
    pub source: TrackSource,
    pub has_video: bool,
    pub cover_path: Option<PathBuf>,
    pub youtube_id: Option<String>,
    pub added_at: i64,
    pub lyrics_badge: LyricsBadge,
}

impl Track {
    pub fn artist_display(&self) -> &str {
        let a = self.artist.trim();
        if a.is_empty() {
            "Artista desconocido"
        } else {
            a
        }
    }

    pub fn album_display(&self) -> &str {
        let a = self.album.trim();
        if a.is_empty() {
            "Sin álbum"
        } else {
            a
        }
    }

    pub fn duration_secs(&self) -> f64 {
        (self.duration_ms.max(0) as f64) / 1000.0
    }

    pub fn key_string(&self) -> String {
        self.path.to_string_lossy().to_string()
    }

    pub fn extension(&self) -> String {
        self.path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default()
    }
}

/// Fila para insertar/actualizar una pista.
#[derive(Clone, Debug)]
pub struct NewTrack {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
    pub source: TrackSource,
    pub has_video: bool,
    pub cover_path: Option<String>,
    pub youtube_id: Option<String>,
}

impl NewTrack {
    pub fn thumbnail_path(&self) -> Option<PathBuf> {
        self.cover_path.as_ref().map(PathBuf::from)
    }
}

#[derive(Clone, Debug)]
pub struct Marker {
    pub id: i64,
    pub time_ms: i64,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StageMode {
    Video,
    #[default]
    Cover,
    Lyrics,
}

impl StageMode {
    pub const ALL: [StageMode; 3] = [StageMode::Video, StageMode::Cover, StageMode::Lyrics];

    pub fn label(self) -> &'static str {
        match self {
            Self::Video => "VIDEO",
            Self::Cover => "PORTADA",
            Self::Lyrics => "LETRAS",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RightTab {
    #[default]
    Lyrics,
    Youtube,
    Downloads,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

impl RepeatMode {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "REP:OFF",
            Self::All => "REP:ALL",
            Self::One => "REP:1",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LibraryFilter {
    #[default]
    All,
    Audio,
    Video,
    Synced,
}

impl LibraryFilter {
    pub const ALL: [LibraryFilter; 4] = [
        LibraryFilter::All,
        LibraryFilter::Audio,
        LibraryFilter::Video,
        LibraryFilter::Synced,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "TODOS",
            Self::Audio => "AUDIO",
            Self::Video => "VIDEO",
            Self::Synced => "LETRAS",
        }
    }
}

/// Presets de descarga de yt-dlp.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityPreset {
    AudioMp3,
    AudioM4a,
    Video1080,
    Video720,
    VideoBest,
}

impl Default for QualityPreset {
    fn default() -> Self {
        Self::AudioMp3
    }
}

impl QualityPreset {
    pub const ALL: [QualityPreset; 5] = [
        Self::AudioMp3,
        Self::AudioM4a,
        Self::Video1080,
        Self::Video720,
        Self::VideoBest,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::AudioMp3 => "MP3 320",
            Self::AudioM4a => "M4A 256",
            Self::Video1080 => "VIDEO 1080P",
            Self::Video720 => "VIDEO 720P",
            Self::VideoBest => "VIDEO BEST",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Self::AudioMp3 => "Solo audio · MP3 VBR máxima calidad",
            Self::AudioM4a => "Solo audio · AAC/M4A 256k",
            Self::Video1080 => "MP4 H.264/AAC hasta 1080p",
            Self::Video720 => "MP4 H.264/AAC hasta 720p · ideal PCs modestos",
            Self::VideoBest => "Mejor video+audio disponible · contenedor MKV",
        }
    }

    pub fn is_audio(self) -> bool {
        matches!(self, Self::AudioMp3 | Self::AudioM4a)
    }

    pub fn filename_hint(self) -> &'static str {
        match self {
            Self::AudioMp3 => "audio .mp3",
            Self::AudioM4a => "audio .m4a",
            Self::Video1080 | Self::Video720 => "video .mp4",
            Self::VideoBest => "video .mkv",
        }
    }
}

/// Acción sobre el reproductor devuelta por los widgets de UI.
#[derive(Clone, Debug, PartialEq)]
pub enum PlayerAction {
    TogglePlay,
    Prev,
    Next,
    Seek(f64),
    ToggleRepeat,
    AddMarker,
    SetVolume(f32),
    SetStageMode(StageMode),
}

/// Extensiones de video reconocidas (para decidir si vale la pena el pipeline ffmpeg).
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "m4v", "ts", "flv", "wmv", "mpg", "mpeg", "ogv", "3gp",
];

/// Extensiones de audio reconocidas.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "wav", "ogg", "oga", "opus", "m4a", "aac", "wma", "m4b", "aiff", "aif", "alac",
];

pub fn is_video_extension(ext: &str) -> bool {
    VIDEO_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str())
}

pub fn is_audio_extension(ext: &str) -> bool {
    AUDIO_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str())
}

pub fn is_supported_media(path: &std::path::Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    is_audio_extension(&ext) || is_video_extension(&ext)
}
