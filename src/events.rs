//! Eventos asíncronos hacia la interfaz ( canal mpsc + despertar de egui ).

use crate::lyrics::{LyricsOutcome, LrclibRecord};
use crate::model::QualityPreset;
use crate::youtube::{ThumbImage, YoutubeResult};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::Arc;

/// Resultado de una descarga terminada, listo para importar a la biblioteca.
#[derive(Clone, Debug)]
pub struct DownloadOutcome {
    pub path: PathBuf,
    pub raw_title: String,
    pub uploader: String,
    pub album: String,
    pub duration_ms: i64,
    pub thumbnail: Option<PathBuf>,
    pub youtube_id: Option<String>,
    pub preset: QualityPreset,
    pub total_bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoverKind {
    Thumb,
    Full,
}

#[derive(Clone, Debug)]
pub enum AppEvent {
    LibraryUpdated,
    ScanFinished {
        added: usize,
        errors: Vec<String>,
    },
    LyricsResolved {
        track_id: i64,
        outcome: LyricsOutcome,
        from_cache: bool,
    },
    ManualSearchFinished {
        request_id: u64,
        result: Result<Vec<LrclibRecord>, String>,
    },
    DownloadUpdated,
    DownloadCompleted {
        job_id: i64,
        target: String,
        title: String,
        outcome: Result<DownloadOutcome, String>,
        auto_play: bool,
    },
    /// Una descarga terminada ya fue importada a la biblioteca (con id de pista).
    DownloadImported {
        track_id: i64,
        title: String,
        auto_play: bool,
    },
    /// Búsqueda en YouTube terminada (pestaña YOUTUBE).
    YoutubeSearchFinished {
        request_id: u64,
        query: String,
        result: Result<Vec<YoutubeResult>, String>,
    },
    /// Miniatura de un resultado de YouTube descargada y decodificada (RGBA8).
    YoutubeThumb {
        key: String,
        result: Result<ThumbImage, String>,
    },
    ToolInstallFinished {
        tool: &'static str,
        result: Result<PathBuf, String>,
    },
    CoverReady {
        cache_key: String,
        kind: CoverKind,
        ok: bool,
    },
    Toast(String),
}

/// Clon ligero para que los workers emitan eventos y despierten a la UI.
#[derive(Clone)]
pub struct EventSink {
    tx: Sender<AppEvent>,
    repaint: Arc<dyn Fn() + Send + Sync>,
}

impl EventSink {
    pub fn new(ctx: &eframe::egui::Context, tx: Sender<AppEvent>) -> Self {
        let repaint_ctx = ctx.clone();
        Self {
            tx,
            repaint: Arc::new(move || repaint_ctx.request_repaint()),
        }
    }

    pub fn emit(&self, event: AppEvent) {
        if self.tx.send(event).is_err() {
            log::debug!("event sink cerrado; evento descartado");
        }
        (self.repaint)();
    }

    pub fn toast(&self, msg: impl Into<String>) {
        self.emit(AppEvent::Toast(msg.into()));
    }
}
