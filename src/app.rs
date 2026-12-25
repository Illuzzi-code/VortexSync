//! Aplicación VortexSync: estado global, orquestación de eventos, atajos y bucle de UI.

use crate::config::{AppConfig, AppPaths, PerformanceProfile};
use crate::downloads::{DownloadJob, DownloadManager};
use crate::events::{AppEvent, EventSink};
use crate::library::{self, db::Db};
use crate::lyrics::{self, LrclibClient, LrclibRecord, LyricsOutcome};
use crate::media::mpv::{PlaybackSnapshot, Player};
use crate::media::tools::{self, ToolSet};
use crate::media::video::VideoSession;
use crate::model::{
    LibraryFilter, LyricsBadge, Marker, PlayerAction, QualityPreset, RepeatMode, RightTab,
    StageMode, Track,
};
use crate::ui::textures::TextureCache;
use crate::ui::{self, theme};
use crate::util::fmt_time_ms;
use crate::youtube::{self, ThumbImage, YoutubeResult};
use eframe::egui::{
    self, Align2, ColorImage, Context, Key, Margin, Stroke, TextureHandle, TextureOptions, Vec2,
    ViewportCommand, WindowLevel,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

/// Estado de la UI para las letras de una pista concreta.
#[derive(Default)]
pub(crate) struct LyricsUiState {
    pub(crate) outcome: Option<LyricsOutcome>,
    pub(crate) loading: bool,
    pub(crate) from_cache: bool,
}

/// Estado del modal de búsqueda manual de letras.
pub(crate) struct ManualSearchUi {
    pub(crate) track_id: i64,
    pub(crate) request_id: u64,
    pub(crate) query: String,
    pub(crate) loading: bool,
    pub(crate) result: Option<Result<Vec<LrclibRecord>, String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToastLevel {
    Info,
    Warn,
    Error,
}

pub(crate) struct Toast {
    pub(crate) text: String,
    pub(crate) level: ToastLevel,
    pub(crate) expires_at: f64,
}

pub struct VortexApp {
    // ---- núcleo ----
    pub(crate) config: AppConfig,
    pub(crate) paths: AppPaths,
    pub(crate) db: Db,
    pub(crate) rt: tokio::runtime::Handle,
    _runtime: Arc<tokio::runtime::Runtime>,
    pub(crate) sink: EventSink,
    event_rx: Receiver<AppEvent>,
    pub(crate) tools: ToolSet,
    pub(crate) lrclib: Option<Arc<LrclibClient>>,

    // ---- reproducción ----
    pub(crate) player: Player,
    pub(crate) snapshot: PlaybackSnapshot,
    pub(crate) video: Option<VideoSession>,
    pub(crate) video_tex: Option<TextureHandle>,
    pub(crate) video_error: Option<String>,
    video_track_id: Option<i64>,
    /// Último (posición, tiempo_ui) del reloj de video para detectar saltos.
    video_clock: Option<(f64, f64)>,
    video_retry_after: f64,
    video_last_drift_drop: f64,
    video_burst_until: f64,

    // ---- biblioteca / cola ----
    pub(crate) tracks: Vec<Track>,
    pub(crate) filtered: Vec<usize>,
    pub(crate) lib_search: String,
    pub(crate) lib_filter: LibraryFilter,
    pub(crate) right_tab: RightTab,
    pub(crate) current_track_id: Option<i64>,
    pub(crate) current_track: Option<Track>,
    pub(crate) queue: Vec<i64>,
    pub(crate) queue_pos: Option<usize>,
    pub(crate) repeat: RepeatMode,
    pub(crate) stage_mode: StageMode,
    pub(crate) mini_mode: bool,
    pub(crate) focus_mode: bool,
    pub(crate) fullscreen: bool,
    pub(crate) settings_open: bool,
    pub(crate) volume: u8,
    pub(crate) scrub_drag: Option<f64>,
    pub(crate) markers: Vec<Marker>,
    eof_handled: bool,
    normal_window_size: Vec2,
    viewport_mode_applied: Option<bool>,
    last_window_title: String,

    // ---- letras ----
    pub(crate) lyrics: HashMap<i64, LyricsUiState>,
    pub(crate) lyrics_offsets: HashMap<i64, i32>,
    pub(crate) lyrics_follow: Option<(i64, usize)>,
    pub(crate) manual_search: Option<ManualSearchUi>,
    search_seq: u64,

    // ---- descargas ----
    pub(crate) downloads: DownloadManager,
    pub(crate) jobs: Vec<DownloadJob>,
    pub(crate) dl_input: String,
    pub(crate) dl_preset: QualityPreset,
    pub(crate) dl_auto_play: bool,
    pub(crate) installing_tool: Option<&'static str>,

    // ---- búsqueda en YouTube ----
    pub(crate) yt_query: String,
    pub(crate) yt_results: Vec<YoutubeResult>,
    pub(crate) yt_loading: bool,
    pub(crate) yt_error: Option<String>,
    pub(crate) yt_searched_query: Option<String>,
    pub(crate) yt_thumbs: HashMap<String, TextureHandle>,
    pub(crate) yt_thumbs_failed: HashSet<String>,
    yt_thumbs_pending: HashSet<String>,
    yt_http: Option<reqwest::Client>,
    yt_request_seq: u64,
    yt_search_abort: Option<tokio::task::AbortHandle>,

    // ---- portadas ----
    pub(crate) thumb_cache: TextureCache,
    pub(crate) full_cache: TextureCache,
    pub(crate) pending_covers: HashSet<String>,
    pub(crate) missing_covers: HashSet<String>,

    // ---- misc ----
    pub(crate) toasts: VecDeque<Toast>,
    config_dirty: bool,
    last_config_save: f64,
    last_frame_time: f64,
}

impl VortexApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        paths: AppPaths,
        mut config: AppConfig,
        rt: tokio::runtime::Handle,
        runtime: Arc<tokio::runtime::Runtime>,
    ) -> Result<Self, String> {
        config.sanitize(&paths);
        theme::install(&cc.egui_ctx, config.profile);
        if let Err(e) = AppPaths::ensure_library_dir(&config.library_dir) {
            log::warn!("No se pudo crear la carpeta de biblioteca: {e:#}");
        }
        let db = Db::open(&paths.db_file)
            .map_err(|e| format!("No se pudo abrir la base de datos {}: {e}", paths.db_file.display()))?;
        let (tx, event_rx) = std::sync::mpsc::channel();
        let sink = EventSink::new(&cc.egui_ctx, tx);
        let tools = ToolSet::detect(&paths);
        let player = Player::new(tools.mpv.clone(), rt.clone(), config.volume);
        let snapshot = player.snapshot();
        let downloads = DownloadManager::new(
            rt.clone(),
            paths.clone(),
            tools.clone(),
            config.library_dir.clone(),
            sink.clone(),
            config.profile.download_concurrency(),
        );
        let lrclib = match LrclibClient::new() {
            Ok(c) => Some(Arc::new(c)),
            Err(e) => {
                log::warn!("No se pudo inicializar el cliente de LRCLIB: {e}");
                None
            }
        };
        let thumb_cache = TextureCache::new(config.profile.thumb_cache());
        let full_cache = TextureCache::new(config.profile.full_cache());
        let dl_preset = config.download_preset;
        let dl_auto_play = config.download_auto_play;
        let volume = config.volume;
        let yt_http = reqwest::Client::builder()
            .user_agent(concat!(
                "VortexSync/",
                env!("CARGO_PKG_VERSION"),
                " (reproductor de escritorio)"
            ))
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| log::warn!("No se pudo crear el cliente HTTP de miniaturas: {e}"))
            .ok();

        let mut app = Self {
            config,
            paths,
            db,
            rt,
            _runtime: runtime,
            sink,
            event_rx,
            tools,
            lrclib,
            player,
            snapshot,
            video: None,
            video_tex: None,
            video_error: None,
            video_track_id: None,
            video_clock: None,
            video_retry_after: 0.0,
            video_last_drift_drop: -10.0,
            video_burst_until: 0.0,
            tracks: Vec::new(),
            filtered: Vec::new(),
            lib_search: String::new(),
            lib_filter: LibraryFilter::All,
            right_tab: RightTab::Lyrics,
            current_track_id: None,
            current_track: None,
            queue: Vec::new(),
            queue_pos: None,
            repeat: RepeatMode::Off,
            stage_mode: StageMode::Cover,
            mini_mode: false,
            focus_mode: false,
            fullscreen: false,
            settings_open: false,
            volume,
            scrub_drag: None,
            markers: Vec::new(),
            eof_handled: false,
            normal_window_size: Vec2::new(1380.0, 860.0),
            viewport_mode_applied: None,
            last_window_title: String::new(),
            lyrics: HashMap::new(),
            lyrics_offsets: HashMap::new(),
            lyrics_follow: None,
            manual_search: None,
            search_seq: 0,
            jobs: Vec::new(),
            downloads,
            dl_input: String::new(),
            dl_preset,
            dl_auto_play,
            installing_tool: None,
            yt_query: String::new(),
            yt_results: Vec::new(),
            yt_loading: false,
            yt_error: None,
            yt_searched_query: None,
            yt_thumbs: HashMap::new(),
            yt_thumbs_failed: HashSet::new(),
            yt_thumbs_pending: HashSet::new(),
            yt_http,
            yt_request_seq: 0,
            yt_search_abort: None,
            thumb_cache,
            full_cache,
            pending_covers: HashSet::new(),
            missing_covers: HashSet::new(),
            toasts: VecDeque::new(),
            config_dirty: false,
            last_config_save: 0.0,
            last_frame_time: 0.0,
        };

        app.jobs = app.downloads.snapshot();
        app.reload_library();

        if !app.tools.can_download() {
            app.push_toast(
                "Faltan yt-dlp y/o ffmpeg: las descargas están desactivadas. Revisa Ajustes.",
                ToastLevel::Warn,
            );
        }
        if !app.tools.can_play() {
            app.push_toast(
                "mpv no detectado: la reproducción no funcionará hasta instalarlo (Ajustes → Herramientas).",
                ToastLevel::Warn,
            );
        }
        app.rescan_library();
        Ok(app)
    }

    // ------------------------------------------------------------------ toasts / config

    pub(crate) fn push_toast(&mut self, text: impl Into<String>, level: ToastLevel) {
        let now = self.last_frame_time;
        self.toasts.push_back(Toast {
            text: text.into(),
            level,
            expires_at: now + 4.8,
        });
        while self.toasts.len() > 6 {
            self.toasts.pop_front();
        }
    }

    pub(crate) fn save_config_now(&mut self) {
        if let Err(e) = self.config.save(&self.paths) {
            log::warn!("No se pudo guardar la configuración: {e:#}");
        }
        self.config_dirty = false;
        self.last_config_save = self.last_frame_time;
    }

    fn mark_config_dirty(&mut self) {
        self.config_dirty = true;
    }

    // ------------------------------------------------------------------ biblioteca

    pub(crate) fn track_by_id(&self, id: i64) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    pub(crate) fn reload_library(&mut self) {
        self.tracks = library::reload_tracks(&self.db);
        if let Some(id) = self.current_track_id {
            if let Some(t) = self.tracks.iter().find(|t| t.id == id).cloned() {
                self.current_track = Some(t);
            }
        }
        if let Some(pos) = self.queue_pos {
            if pos >= self.queue.len() {
                self.queue_pos = None;
            }
        }
        self.rebuild_filtered();
    }

    pub(crate) fn rebuild_filtered(&mut self) {
        let query = self.lib_search.trim().to_lowercase();
        let tokens: Vec<&str> = query.split_whitespace().collect();
        let filter = self.lib_filter;
        let mut out = Vec::with_capacity(self.tracks.len());
        for (i, t) in self.tracks.iter().enumerate() {
            let pass = match filter {
                LibraryFilter::All => true,
                LibraryFilter::Audio => !t.has_video,
                LibraryFilter::Video => t.has_video,
                LibraryFilter::Synced => {
                    matches!(t.lyrics_badge, LyricsBadge::Synced | LyricsBadge::Plain)
                }
            };
            if !pass {
                continue;
            }
            if !tokens.is_empty() {
                let hay = format!(
                    "{} {} {} {}",
                    t.title,
                    t.artist,
                    t.album,
                    t.extension()
                )
                .to_lowercase();
                if !tokens.iter().all(|tok| hay.contains(tok)) {
                    continue;
                }
            }
            out.push(i);
        }
        self.filtered = out;
    }

    pub(crate) fn rescan_library(&mut self) {
        library::spawn_scan(
            &self.rt,
            self.db.clone(),
            self.config.library_dir.clone(),
            self.sink.clone(),
        );
    }

    pub(crate) fn pick_library_dir(&mut self) {
        let mut dialog = rfd::FileDialog::new()
            .set_title("Elegir carpeta de biblioteca y descargas");
        if self.config.library_dir.is_dir() {
            dialog = dialog.set_directory(&self.config.library_dir);
        }
        if let Some(dir) = dialog.pick_folder() {
            if dir != self.config.library_dir {
                self.config.library_dir = dir;
                if let Err(e) = AppPaths::ensure_library_dir(&self.config.library_dir) {
                    self.push_toast(format!("No se pudo crear la carpeta: {e:#}"), ToastLevel::Error);
                    return;
                }
                self.downloads.set_library_dir(self.config.library_dir.clone());
                self.save_config_now();
                self.push_toast(
                    format!("Carpeta de biblioteca: {}", self.config.library_dir.display()),
                    ToastLevel::Info,
                );
                self.rescan_library();
            }
        }
    }

    /// Quita una pista del índice de la biblioteca (no borra el archivo del disco).
    pub(crate) fn remove_track_from_index(&mut self, id: i64, ctx: &Context) {
        if let Err(e) = self.db.delete_track(id) {
            self.push_toast(format!("No se pudo quitar la pista: {e:#}"), ToastLevel::Error);
            return;
        }
        if self.current_track_id == Some(id) {
            self.player.stop();
            self.drop_video();
            self.current_track_id = None;
            self.current_track = None;
            self.markers.clear();
            self.snapshot = self.player.snapshot();
        }
        self.lyrics.remove(&id);
        self.lyrics_offsets.remove(&id);
        if let Some(ms) = self.manual_search.as_ref() {
            if ms.track_id == id {
                self.manual_search = None;
            }
        }
        self.reload_library();
        self.push_toast("Pista quitada del índice (el archivo sigue en disco).", ToastLevel::Info);
        let _ = ctx;
    }

    // ------------------------------------------------------------------ herramientas / perfil

    pub(crate) fn refresh_tools(&mut self, notify: bool) {
        let before = self.tools.clone();
        self.tools.refresh(&self.paths);
        self.player.set_tool(self.tools.mpv.clone());
        self.downloads.set_tools(self.tools.clone());
        let changed = before.yt_dlp != self.tools.yt_dlp
            || before.ffmpeg != self.tools.ffmpeg
            || before.mpv != self.tools.mpv;
        if notify || changed {
            let s = self.tools.status();
            let summary: Vec<String> = s
                .iter()
                .map(|(name, ok, _)| format!("{name}: {}", if *ok { "OK" } else { "FALTA" }))
                .collect();
            let level = if self.tools.can_download() && self.tools.can_play() {
                ToastLevel::Info
            } else {
                ToastLevel::Warn
            };
            self.push_toast(format!("Herramientas → {}", summary.join(" · ")), level);
        }
    }

    pub(crate) fn install_ytdlp(&mut self) {
        if let Some(t) = self.installing_tool {
            self.push_toast(format!("Ya se está instalando {t}…"), ToastLevel::Info);
            return;
        }
        self.installing_tool = Some("yt-dlp");
        tools::install_ytdlp_local(&self.rt, self.paths.clone(), self.sink.clone());
        self.push_toast("Descargando yt-dlp oficial desde GitHub…", ToastLevel::Info);
    }

    pub(crate) fn set_profile(&mut self, profile: PerformanceProfile, ctx: &Context) {
        if self.config.profile == profile {
            return;
        }
        self.config.profile = profile;
        theme::apply_profile(ctx, profile);
        self.thumb_cache = TextureCache::new(profile.thumb_cache());
        self.full_cache = TextureCache::new(profile.full_cache());
        self.pending_covers.clear();
        self.missing_covers.clear();
        self.save_config_now();
        if self.stage_mode == StageMode::Video && !self.mini_mode {
            self.restart_video_at(self.display_position(), ctx);
        }
        self.push_toast(
            format!(
                "Perfil {} activo. La concurrencia de descargas cambia al reiniciar.",
                profile.label()
            ),
            ToastLevel::Info,
        );
    }

    pub(crate) fn clear_cover_memory(&mut self) {
        self.thumb_cache = TextureCache::new(self.config.profile.thumb_cache());
        self.full_cache = TextureCache::new(self.config.profile.full_cache());
        self.pending_covers.clear();
        self.missing_covers.clear();
        self.push_toast("Caché de portadas recargada.", ToastLevel::Info);
    }

    // ------------------------------------------------------------------ reproducción

    pub(crate) fn display_position(&self) -> f64 {
        self.scrub_drag.unwrap_or(self.snapshot.position)
    }

    pub(crate) fn total_duration(&self) -> f64 {
        if self.snapshot.duration > 0.0 {
            self.snapshot.duration
        } else {
            self.current_track
                .as_ref()
                .map(|t| t.duration_secs())
                .unwrap_or(0.0)
        }
    }

    pub(crate) fn load_markers(&mut self, track_id: i64) {
        self.markers = self.db.markers(track_id).unwrap_or_default();
    }

    pub(crate) fn play_track_id(&mut self, id: i64, ctx: &Context) {
        let Some(track) = self.track_by_id(id).cloned() else {
            self.push_toast("La pista ya no está en la biblioteca.", ToastLevel::Warn);
            return;
        };
        let filtered_ids: Vec<i64> = self
            .filtered
            .iter()
            .filter_map(|&i| self.tracks.get(i).map(|t| t.id))
            .collect();
        if let Some(pos) = filtered_ids.iter().position(|&x| x == id) {
            self.queue = filtered_ids;
            self.queue_pos = Some(pos);
        } else if let Some(pos) = self.queue.iter().position(|&x| x == id) {
            self.queue_pos = Some(pos);
        } else {
            self.queue = vec![id];
            self.queue_pos = Some(0);
        }
        self.start_track(track, ctx);
    }

    fn start_track(&mut self, track: Track, ctx: &Context) {
        let id = track.id;
        self.current_track_id = Some(id);
        self.current_track = Some(track.clone());
        self.eof_handled = false;
        self.scrub_drag = None;
        self.lyrics_follow = None;
        self.last_window_title.clear();
        self.load_markers(id);
        self.drop_video();
        match self.player.load(&track.path) {
            Ok(()) => {
                self.player.set_volume(self.volume);
            }
            Err(e) => {
                self.push_toast(e, ToastLevel::Error);
            }
        }
        self.snapshot = self.player.snapshot();
        self.snapshot.position = 0.0;
        self.ensure_lyrics(id, false);
        ctx.request_repaint();
    }

    fn play_queue_index(&mut self, idx: usize, ctx: &Context) -> bool {
        let Some(&id) = self.queue.get(idx) else {
            return false;
        };
        let Some(track) = self.track_by_id(id).cloned() else {
            return false;
        };
        self.queue_pos = Some(idx);
        self.start_track(track, ctx);
        true
    }

    fn find_queue_index_forward(&self, start: usize) -> Option<usize> {
        if self.queue.is_empty() {
            return None;
        }
        let start = start.min(self.queue.len());
        for i in start..self.queue.len() {
            if self.track_by_id(self.queue[i]).is_some() {
                return Some(i);
            }
        }
        if self.repeat == RepeatMode::All {
            for i in 0..start {
                if self.track_by_id(self.queue[i]).is_some() {
                    return Some(i);
                }
            }
        }
        None
    }

    fn find_queue_index_backward(&self, start: usize) -> Option<usize> {
        if self.queue.is_empty() {
            return None;
        }
        let last = start.min(self.queue.len() - 1);
        for i in (0..=last).rev() {
            if self.track_by_id(self.queue[i]).is_some() {
                return Some(i);
            }
        }
        if self.repeat == RepeatMode::All {
            for i in ((last + 1)..self.queue.len()).rev() {
                if self.track_by_id(self.queue[i]).is_some() {
                    return Some(i);
                }
            }
        }
        None
    }

    pub(crate) fn toggle_play(&mut self, ctx: &Context) {
        if self.current_track_id.is_none() {
            if let Some(&idx) = self.filtered.first() {
                if let Some(id) = self.tracks.get(idx).map(|t| t.id) {
                    self.play_track_id(id, ctx);
                }
            } else if let Some(id) = self.tracks.first().map(|t| t.id) {
                self.play_track_id(id, ctx);
            } else {
                self.push_toast("La biblioteca está vacía. Descarga algo o suelta archivos.", ToastLevel::Info);
            }
            return;
        }
        let snap = self.player.snapshot();
        if snap.eof || snap.idle {
            if let Some(track) = self.current_track.clone() {
                self.start_track(track, ctx);
            }
        } else {
            let now_paused = !snap.paused;
            self.player.set_paused(now_paused);
            self.snapshot = self.player.snapshot();
            ctx.request_repaint();
        }
    }

    pub(crate) fn seek_to(&mut self, secs: f64, ctx: &Context) {
        if self.current_track_id.is_none() {
            return;
        }
        let total = self.total_duration();
        let target = if total > 0.0 {
            secs.clamp(0.0, (total - 0.05).max(0.0))
        } else {
            secs.max(0.0)
        };
        self.player.seek(target);
        self.snapshot.position = target;
        self.snapshot.eof = false;
        self.eof_handled = false;
        self.scrub_drag = None;
        self.lyrics_follow = None;
        if self.stage_mode == StageMode::Video && !self.mini_mode {
            self.restart_video_at(target, ctx);
        }
        ctx.request_repaint();
    }

    fn play_prev(&mut self, ctx: &Context) {
        if self.current_track_id.is_none() {
            self.toggle_play(ctx);
            return;
        }
        if self.snapshot.position > 3.0 && !self.snapshot.eof {
            self.seek_to(0.0, ctx);
            return;
        }
        let Some(pos) = self.queue_pos else {
            self.seek_to(0.0, ctx);
            return;
        };
        let target = if pos > 0 {
            self.find_queue_index_backward(pos - 1)
        } else if self.repeat == RepeatMode::All {
            self.find_queue_index_backward(self.queue.len().saturating_sub(1))
        } else {
            None
        };
        match target {
            Some(i) if Some(i) != self.queue_pos => {
                self.play_queue_index(i, ctx);
            }
            _ => {
                if let Some(track) = self.current_track.clone() {
                    self.start_track(track, ctx);
                }
            }
        }
    }

    fn play_next_manual(&mut self, ctx: &Context) {
        let Some(pos) = self.queue_pos else {
            return;
        };
        match self.find_queue_index_forward(pos + 1) {
            Some(i) if i != pos => {
                self.play_queue_index(i, ctx);
            }
            _ => {
                self.push_toast("Fin de la cola de reproducción.", ToastLevel::Info);
            }
        }
    }

    fn on_track_finished(&mut self, ctx: &Context) {
        if self.current_track_id.is_none() {
            return;
        }
        match self.repeat {
            RepeatMode::One => {
                if let Some(track) = self.current_track.clone() {
                    self.start_track(track, ctx);
                }
            }
            RepeatMode::Off | RepeatMode::All => {
                let Some(pos) = self.queue_pos else {
                    return;
                };
                if let Some(next) = self.find_queue_index_forward(pos + 1) {
                    if next != pos {
                        self.play_queue_index(next, ctx);
                    } else if let Some(track) = self.current_track.clone() {
                        // Cola de una sola pista con Repeat All.
                        self.start_track(track, ctx);
                    }
                }
            }
        }
    }

    fn check_eof(&mut self, ctx: &Context) {
        if self.snapshot.eof {
            if !self.eof_handled {
                self.eof_handled = true;
                self.on_track_finished(ctx);
            }
        } else {
            self.eof_handled = false;
        }
    }

    pub(crate) fn set_volume(&mut self, value: f32) {
        let v = if value.is_finite() {
            value.round().clamp(0.0, 100.0) as u8
        } else {
            self.volume
        };
        if v != self.volume {
            self.volume = v;
            self.player.set_volume(v);
            self.config.volume = v;
            self.mark_config_dirty();
        }
    }

    pub(crate) fn add_marker(&mut self, ctx: &Context) {
        let _ = ctx;
        let Some(track_id) = self.current_track_id else {
            self.push_toast("Reproduce algo para añadir una marca.", ToastLevel::Info);
            return;
        };
        let pos = self.display_position().max(0.0);
        let label = format!("M{}", self.markers.len() + 1);
        match self.db.add_marker(track_id, (pos * 1000.0).round() as i64, &label) {
            Ok(()) => {
                self.load_markers(track_id);
                self.push_toast(
                    format!("Marca añadida en {} ({})", fmt_time_ms((pos * 1000.0) as i64), label),
                    ToastLevel::Info,
                );
            }
            Err(e) => self.push_toast(format!("No se pudo guardar la marca: {e:#}"), ToastLevel::Error),
        }
    }

    pub(crate) fn handle_action(&mut self, action: PlayerAction, ctx: &Context) {
        match action {
            PlayerAction::TogglePlay => self.toggle_play(ctx),
            PlayerAction::Prev => self.play_prev(ctx),
            PlayerAction::Next => self.play_next_manual(ctx),
            PlayerAction::Seek(t) => self.seek_to(t, ctx),
            PlayerAction::ToggleRepeat => {
                self.repeat = self.repeat.next();
                self.push_toast(format!("Repetición: {}", self.repeat.label()), ToastLevel::Info);
            }
            PlayerAction::AddMarker => self.add_marker(ctx),
            PlayerAction::SetVolume(v) => self.set_volume(v),
            PlayerAction::SetStageMode(m) => self.set_stage_mode(m, ctx),
        }
    }

    // ------------------------------------------------------------------ etapas / video

    pub(crate) fn set_stage_mode(&mut self, mode: StageMode, ctx: &Context) {
        self.stage_mode = mode;
        if mode == StageMode::Video {
            self.restart_video_at(self.display_position(), ctx);
        } else {
            self.drop_video();
        }
        ctx.request_repaint();
    }

    fn cycle_stage_mode(&mut self, ctx: &Context) {
        let next = match self.stage_mode {
            StageMode::Video => StageMode::Cover,
            StageMode::Cover => StageMode::Lyrics,
            StageMode::Lyrics => StageMode::Video,
        };
        self.set_stage_mode(next, ctx);
    }

    pub(crate) fn drop_video(&mut self) {
        self.video = None;
        self.video_tex = None;
        self.video_error = None;
        self.video_track_id = None;
        self.video_clock = None;
    }

    fn restart_video_at(&mut self, pos: f64, ctx: &Context) {
        if self.stage_mode != StageMode::Video || self.mini_mode {
            self.drop_video();
            return;
        }
        self.drop_video();
        self.ensure_video_at(pos, ctx);
    }

    fn ensure_video_at(&mut self, start_pos: f64, ctx: &Context) {
        if self.mini_mode || self.stage_mode != StageMode::Video {
            return;
        }
        let Some(track) = self.current_track.clone() else {
            return;
        };
        if !track.has_video {
            return;
        }
        if self.tools.mpv.is_none() {
            return;
        }
        let Some(ffmpeg) = self.tools.ffmpeg.clone() else {
            self.video_error = Some(
                "ffmpeg no detectado: instálalo y pulsa REFRESCAR en Ajustes para ver video."
                    .to_string(),
            );
            return;
        };
        if self.video.is_some() {
            return;
        }
        let now = ctx.input(|i| i.time);
        if now < self.video_retry_after {
            return;
        }
        let profile = self.config.profile;
        let paused = self.snapshot.paused || self.snapshot.eof;
        match VideoSession::start(
            &ffmpeg,
            &track.path,
            start_pos,
            profile.video_width(),
            profile.video_height(),
            profile.video_fps(),
            paused,
        ) {
            Ok(session) => {
                self.video = Some(session);
                self.video_track_id = Some(track.id);
                self.video_error = None;
                self.video_clock = Some((start_pos, now));
                self.video_burst_until = now + 1.0;
            }
            Err(e) => {
                log::warn!("No se pudo iniciar el pipeline de video: {e}");
                self.video = None;
                self.video_error = Some(e);
                self.video_retry_after = now + 2.5;
            }
        }
    }

    fn update_video(&mut self, ctx: &Context) {
        if self.mini_mode || self.stage_mode != StageMode::Video {
            if self.video.is_some() || self.video_tex.is_some() {
                self.drop_video();
            }
            return;
        }
        let Some(track) = self.current_track.clone() else {
            self.drop_video();
            return;
        };
        if !track.has_video {
            if self.video.is_some() || self.video_tex.is_some() {
                self.drop_video();
            }
            return;
        }
        if self.video_track_id.is_some() && self.video_track_id != Some(track.id) {
            self.drop_video();
        }
        let now = ctx.input(|i| i.time);
        let snap = self.snapshot.clone();

        // Detección de saltos grandes de reloj (seek externo, repetición, etc.).
        if self.video.is_some() {
            if let Some((last_pos, last_t)) = self.video_clock {
                let dt = (now - last_t).clamp(0.0, 0.5);
                let expected = if snap.paused { last_pos } else { last_pos + dt };
                if snap.is_playing()
                    && (snap.position - expected).abs() > 1.25
                    && now - self.video_last_drift_drop > 1.0
                {
                    self.video_last_drift_drop = now;
                    self.drop_video();
                }
            }
        }

        if self.video.is_none() {
            self.ensure_video_at(snap.position, ctx);
        }
        if let Some(v) = self.video.as_ref() {
            v.set_clock(snap.position, snap.paused || snap.eof);
            if let Some(frame) = v.take_latest() {
                if frame.width > 0
                    && frame.height > 0
                    && frame.rgba.len() == frame.width * frame.height * 4
                {
                    let image = ColorImage::from_rgba_unmultiplied(
                        [frame.width, frame.height],
                        &frame.rgba,
                    );
                    let same_size = self
                        .video_tex
                        .as_ref()
                        .map(|t| t.size() == [frame.width, frame.height])
                        .unwrap_or(false);
                    if same_size {
                        if let Some(tex) = self.video_tex.as_mut() {
                            tex.set(image, TextureOptions::LINEAR);
                        }
                    } else {
                        self.video_tex = Some(ctx.load_texture(
                            "vx-video-frame",
                            image,
                            TextureOptions::LINEAR,
                        ));
                    }
                    self.video_burst_until = now + 0.6;
                }
            }
            self.video_clock = Some((snap.position, now));
        }
    }

    // ------------------------------------------------------------------ letras

    pub(crate) fn lyrics_offset(&self, track_id: i64) -> i32 {
        self.lyrics_offsets.get(&track_id).copied().unwrap_or(0)
    }

    pub(crate) fn set_lyrics_offset(&mut self, track_id: i64, offset_ms: i32) {
        let clamped = offset_ms.clamp(-20_000, 20_000);
        if clamped == 0 {
            self.lyrics_offsets.remove(&track_id);
        } else {
            self.lyrics_offsets.insert(track_id, clamped);
        }
        self.lyrics_follow = None;
    }

    pub(crate) fn adjust_lyrics_offset(&mut self, track_id: i64, delta_ms: i32) {
        let next = self.lyrics_offset(track_id).saturating_add(delta_ms);
        self.set_lyrics_offset(track_id, next);
    }

    pub(crate) fn adjust_lyrics_font(&mut self, delta: f32) {
        let next = (self.config.lyrics_font_size + delta).clamp(14.0, 38.0);
        if (next - self.config.lyrics_font_size).abs() > f32::EPSILON {
            self.config.lyrics_font_size = next;
            self.mark_config_dirty();
        }
    }

    pub(crate) fn ensure_lyrics(&mut self, track_id: i64, force: bool) {
        let already = self
            .lyrics
            .get(&track_id)
            .map(|s| s.loading || s.outcome.is_some())
            .unwrap_or(false);
        if already && !force {
            return;
        }
        let Some(track) = self.track_by_id(track_id).cloned() else {
            return;
        };
        let Some(client) = self.lrclib.clone() else {
            let state = self.lyrics.entry(track_id).or_default();
            state.loading = false;
            state.outcome = Some(LyricsOutcome::error(
                "No se pudo inicializar el cliente HTTP de LRCLIB.".to_string(),
            ));
            return;
        };
        {
            let state = self.lyrics.entry(track_id).or_default();
            state.loading = true;
        }
        lyrics::resolve_track_lyrics(
            &self.rt,
            &self.paths,
            self.db.clone(),
            client,
            track,
            self.sink.clone(),
            force,
        );
    }

    pub(crate) fn open_manual_search(&mut self, track_id: Option<i64>) {
        let Some(id) = track_id.or(self.current_track_id) else {
            self.push_toast("No hay ninguna pista activa para buscar letra.", ToastLevel::Info);
            return;
        };
        let Some(track) = self.track_by_id(id).cloned() else {
            return;
        };
        let (artist, title) = lyrics::normalize_for_lookup(&track.artist, &track.title);
        let query = format!("{} {}", title.trim(), artist.trim()).trim().to_string();
        self.search_seq = self.search_seq.wrapping_add(1);
        let request_id = self.search_seq;
        self.manual_search = Some(ManualSearchUi {
            track_id: id,
            request_id,
            query: query.clone(),
            loading: !query.is_empty(),
            result: if query.is_empty() { Some(Ok(Vec::new())) } else { None },
        });
        if query.is_empty() {
            return;
        }
        if let Some(client) = self.lrclib.clone() {
            lyrics::manual_search(&self.rt, client, request_id, query, self.sink.clone());
        } else if let Some(ms) = self.manual_search.as_mut() {
            ms.loading = false;
            ms.result = Some(Err("Cliente LRCLIB no disponible.".to_string()));
        }
    }

    pub(crate) fn run_manual_search(&mut self) {
        let Some(ms) = self.manual_search.as_mut() else {
            return;
        };
        let query = ms.query.trim().to_string();
        if query.is_empty() {
            ms.result = Some(Ok(Vec::new()));
            ms.loading = false;
            return;
        }
        self.search_seq = self.search_seq.wrapping_add(1);
        let request_id = self.search_seq;
        ms.request_id = request_id;
        ms.loading = true;
        ms.result = None;
        let Some(client) = self.lrclib.clone() else {
            if let Some(ms) = self.manual_search.as_mut() {
                ms.loading = false;
                ms.result = Some(Err("Cliente LRCLIB no disponible.".to_string()));
            }
            return;
        };
        lyrics::manual_search(&self.rt, client, request_id, query, self.sink.clone());
    }

    pub(crate) fn apply_manual_record(&mut self, record: LrclibRecord) {
        let Some(ms) = self.manual_search.as_ref() else {
            return;
        };
        let track_id = ms.track_id;
        let Some(track) = self.track_by_id(track_id).cloned() else {
            self.manual_search = None;
            return;
        };
        lyrics::apply_manual_choice(&self.paths, &self.db, &track, record, &self.sink);
        self.manual_search = None;
        self.push_toast("Letra aplicada manualmente a la pista.", ToastLevel::Info);
    }

    // ------------------------------------------------------------------ descargas

    pub(crate) fn enqueue_download(&mut self, ctx: &Context) {
        let target = self.dl_input.trim().to_string();
        match self.downloads.enqueue(&target, self.dl_preset, self.dl_auto_play) {
            Ok(_) => {
                self.dl_input.clear();
                self.jobs = self.downloads.snapshot();
                self.right_tab = RightTab::Downloads;
                self.push_toast("Descarga añadida a la cola.", ToastLevel::Info);
            }
            Err(e) => self.push_toast(e, ToastLevel::Warn),
        }
        ctx.request_repaint();
    }

    pub(crate) fn set_dl_preset(&mut self, preset: QualityPreset) {
        if self.dl_preset != preset {
            self.dl_preset = preset;
            self.config.download_preset = preset;
            self.mark_config_dirty();
        }
    }

    pub(crate) fn set_dl_auto_play(&mut self, auto: bool) {
        if self.dl_auto_play != auto {
            self.dl_auto_play = auto;
            self.config.download_auto_play = auto;
            self.mark_config_dirty();
        }
    }

    pub(crate) fn retry_download(&mut self, id: i64) {
        if let Err(e) = self.downloads.retry(id) {
            self.push_toast(e, ToastLevel::Info);
        }
        self.jobs = self.downloads.snapshot();
    }

    // ------------------------------------------------------------------ búsqueda en YouTube

    /// Lanza una búsqueda real en YouTube con `yt-dlp` (cancela la anterior si seguía viva).
    pub(crate) fn run_youtube_search(&mut self, ctx: &Context) {
        let query = self.yt_query.trim().to_string();
        if query.is_empty() {
            self.yt_error =
                Some("Escribe un artista, canción o título para buscar en YouTube.".to_string());
            ctx.request_repaint();
            return;
        }
        let Some(yt_dlp) = self.tools.yt_dlp.clone() else {
            self.yt_error = Some(
                "yt-dlp no está instalado o no se detectó. Instálalo desde Ajustes para buscar en YouTube."
                    .to_string(),
            );
            ctx.request_repaint();
            return;
        };
        self.cancel_youtube_search();
        self.yt_request_seq = self.yt_request_seq.wrapping_add(1);
        let request_id = self.yt_request_seq;
        self.yt_loading = true;
        self.yt_error = None;
        self.yt_results.clear();
        self.yt_searched_query = None;
        self.yt_thumbs_failed.clear();
        self.yt_search_abort = Some(youtube::spawn_search(
            &self.rt,
            yt_dlp,
            request_id,
            query,
            youtube::SEARCH_LIMIT,
            self.sink.clone(),
        ));
        ctx.request_repaint();
    }

    fn cancel_youtube_search(&mut self) {
        if let Some(handle) = self.yt_search_abort.take() {
            handle.abort();
        }
        self.yt_loading = false;
    }

    /// Pide en segundo plano las miniaturas que falten de los resultados actuales.
    fn request_youtube_thumbs(&mut self) {
        let Some(client) = self.yt_http.clone() else {
            for result in &self.yt_results {
                let key = youtube::thumb_key(&result.id);
                self.yt_thumbs_failed.insert(key);
            }
            return;
        };
        for result in &self.yt_results {
            let key = youtube::thumb_key(&result.id);
            if self.yt_thumbs.contains_key(&key)
                || self.yt_thumbs_failed.contains(&key)
                || self.yt_thumbs_pending.contains(&key)
            {
                continue;
            }
            self.yt_thumbs_pending.insert(key);
            youtube::spawn_fetch_thumb(
                &self.rt,
                client.clone(),
                self.paths.clone(),
                result.id.clone(),
                result.thumbnail_url.clone(),
                self.sink.clone(),
            );
        }
    }

    fn on_youtube_thumb(&mut self, key: String, image: Result<ThumbImage, String>, ctx: &Context) {
        self.yt_thumbs_pending.remove(&key);
        match image {
            Ok(img) if img.width > 0 && img.height > 0 && img.rgba.len() == img.width * img.height * 4 => {
                let color = ColorImage::from_rgba_unmultiplied([img.width, img.height], &img.rgba);
                let handle =
                    ctx.load_texture(format!("vx-{key}"), color, TextureOptions::LINEAR);
                self.yt_thumbs.insert(key, handle);
                if self.yt_thumbs.len() > 160 {
                    let keep: HashSet<String> = self
                        .yt_results
                        .iter()
                        .map(|r| youtube::thumb_key(&r.id))
                        .collect();
                    self.yt_thumbs.retain(|k, _| keep.contains(k));
                }
            }
            Ok(_) => {
                self.yt_thumbs_failed.insert(key);
            }
            Err(e) => {
                log::debug!("Miniatura de YouTube no disponible ({key}): {e}");
                self.yt_thumbs_failed.insert(key);
            }
        }
        if self.yt_thumbs_failed.len() > 240 {
            self.yt_thumbs_failed.clear();
        }
        ctx.request_repaint();
    }

    /// Encola la descarga de un resultado de la pestaña YOUTUBE con el preset activo.
    pub(crate) fn download_youtube_result(&mut self, index: usize, ctx: &Context) {
        let Some(result) = self.yt_results.get(index).cloned() else {
            return;
        };
        match self
            .downloads
            .enqueue(&result.url, self.dl_preset, self.dl_auto_play)
        {
            Ok(_) => {
                self.jobs = self.downloads.snapshot();
                self.right_tab = RightTab::Downloads;
                self.push_toast(
                    format!(
                        "Descarga añadida a la cola: {}",
                        crate::util::ellipsize(&result.title, 58)
                    ),
                    ToastLevel::Info,
                );
            }
            Err(e) => self.push_toast(e, ToastLevel::Warn),
        }
        ctx.request_repaint();
    }

    // ------------------------------------------------------------------ eventos

    fn drain_events(&mut self, ctx: &Context) {
        loop {
            match self.event_rx.try_recv() {
                Ok(ev) => self.handle_event(ev, ctx),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }
    }

    fn handle_event(&mut self, event: AppEvent, ctx: &Context) {
        match event {
            AppEvent::LibraryUpdated => {
                self.reload_library();
            }
            AppEvent::ScanFinished { added, errors } => {
                if added > 0 {
                    self.push_toast(
                        format!("Biblioteca actualizada: {added} pista(s) nueva(s)."),
                        ToastLevel::Info,
                    );
                }
                if !errors.is_empty() {
                    self.push_toast(
                        format!("Escaneo con {} aviso(s): {}", errors.len(), errors[0]),
                        ToastLevel::Warn,
                    );
                }
            }
            AppEvent::LyricsResolved {
                track_id,
                outcome,
                from_cache,
            } => {
                let badge = outcome.badge();
                if let Some(t) = self.tracks.iter_mut().find(|t| t.id == track_id) {
                    t.lyrics_badge = badge;
                }
                if self.current_track_id == Some(track_id) {
                    if let Some(ct) = self.current_track.as_mut() {
                        ct.lyrics_badge = badge;
                    }
                }
                let err = outcome.error.clone();
                self.lyrics.insert(
                    track_id,
                    LyricsUiState {
                        outcome: Some(outcome),
                        loading: false,
                        from_cache,
                    },
                );
                if let Some(e) = err {
                    log::warn!("LRCLIB (pista {track_id}): {e}");
                }
                ctx.request_repaint();
            }
            AppEvent::ManualSearchFinished { request_id, result } => {
                if let Some(ms) = self.manual_search.as_mut() {
                    if ms.request_id == request_id {
                        ms.loading = false;
                        ms.result = Some(result);
                    }
                }
            }
            AppEvent::DownloadUpdated => {
                self.jobs = self.downloads.snapshot();
            }
            AppEvent::DownloadCompleted {
                job_id,
                target,
                title,
                outcome,
                auto_play,
            } => match outcome {
                Ok(out) => {
                    log::info!(
                        "Descarga {job_id} completada ({title} / {target}); importando {:?}",
                        out.path
                    );
                    library::spawn_import_download(
                        &self.rt,
                        self.paths.clone(),
                        self.db.clone(),
                        self.config.profile,
                        out,
                        auto_play,
                        self.sink.clone(),
                    );
                }
                Err(e) => {
                    log::warn!("Descarga {job_id} ({title} / {target}) sin éxito: {e}");
                }
            },
            AppEvent::DownloadImported {
                track_id,
                title,
                auto_play,
            } => {
                self.push_toast(format!("Importado a la biblioteca: {title}"), ToastLevel::Info);
                if self.tracks.iter().all(|t| t.id != track_id) {
                    self.reload_library();
                }
                self.ensure_lyrics(track_id, false);
                if auto_play {
                    self.play_track_id(track_id, ctx);
                }
            }
            AppEvent::YoutubeSearchFinished {
                request_id,
                query,
                result,
            } => {
                // Ignora respuestas de búsquedas antiguas que ya fueron reemplazadas.
                if request_id != self.yt_request_seq {
                    ctx.request_repaint();
                    return;
                }
                self.yt_loading = false;
                self.yt_search_abort = None;
                self.yt_searched_query = Some(query);
                match result {
                    Ok(results) => {
                        self.yt_error = None;
                        self.yt_results = results;
                        self.request_youtube_thumbs();
                    }
                    Err(e) => {
                        self.yt_results.clear();
                        self.yt_error = Some(e);
                    }
                }
                ctx.request_repaint();
            }
            AppEvent::YoutubeThumb { key, result } => {
                self.on_youtube_thumb(key, result, ctx);
            }
            AppEvent::ToolInstallFinished { tool, result } => {
                self.installing_tool = None;
                match result {
                    Ok(path) => {
                        self.push_toast(
                            format!("{tool} instalado en {}", path.display()),
                            ToastLevel::Info,
                        );
                        self.refresh_tools(true);
                    }
                    Err(e) => {
                        self.push_toast(format!("No se pudo instalar {tool}: {e}"), ToastLevel::Error);
                    }
                }
            }
            AppEvent::CoverReady {
                cache_key,
                kind: _,
                ok,
            } => {
                self.pending_covers.remove(&cache_key);
                if ok {
                    self.missing_covers.remove(&cache_key);
                } else {
                    self.missing_covers.insert(cache_key);
                }
            }
            AppEvent::Toast(msg) => {
                self.push_toast(msg, ToastLevel::Info);
            }
        }
    }

    // ------------------------------------------------------------------ entrada / atajos

    fn handle_dropped(&mut self, ctx: &Context) {
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped.is_empty() {
            let n = dropped.len();
            self.push_toast(
                format!("Indexando {n} elemento(s) soltado(s)…"),
                ToastLevel::Info,
            );
            library::spawn_import_paths(&self.rt, self.db.clone(), dropped, self.sink.clone());
        }
    }

    fn handle_shortcuts(&mut self, ctx: &Context) {
        // Los modales consumen Esc/teclado por su cuenta.
        if self.settings_open || self.manual_search.is_some() {
            return;
        }
        if ctx.wants_keyboard_input() {
            return;
        }
        let keys = ctx.input(|i| {
            (
                i.key_pressed(Key::Space),
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.modifiers.shift,
                i.key_pressed(Key::M),
                i.key_pressed(Key::V),
                i.key_pressed(Key::H),
                i.key_pressed(Key::F11),
                i.key_pressed(Key::B),
                i.key_pressed(Key::Num1),
                i.key_pressed(Key::Num2),
                i.key_pressed(Key::Num3),
                i.key_pressed(Key::Escape),
            )
        });
        let (space, left, right, up, down, shift, m, v, h, f11, b, n1, n2, n3, esc) = keys;

        if esc {
            if self.fullscreen {
                self.fullscreen = false;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
            } else if self.focus_mode {
                self.focus_mode = false;
            }
        }
        if space {
            self.toggle_play(ctx);
        }
        if left {
            if shift {
                self.play_prev(ctx);
            } else {
                let t = self.display_position() - 5.0;
                self.seek_to(t, ctx);
            }
        }
        if right {
            if shift {
                self.play_next_manual(ctx);
            } else {
                let t = self.display_position() + 5.0;
                self.seek_to(t, ctx);
            }
        }
        if up {
            self.set_volume(self.volume as f32 + 5.0);
        }
        if down {
            self.set_volume(self.volume as f32 - 5.0);
        }
        if m {
            self.set_mini_mode(!self.mini_mode, ctx);
        }
        if v {
            self.cycle_stage_mode(ctx);
        }
        if n1 {
            self.set_stage_mode(StageMode::Video, ctx);
        }
        if n2 {
            self.set_stage_mode(StageMode::Cover, ctx);
        }
        if n3 {
            self.set_stage_mode(StageMode::Lyrics, ctx);
        }
        if h {
            self.focus_mode = !self.focus_mode;
        }
        if b {
            self.add_marker(ctx);
        }
        if f11 {
            self.toggle_fullscreen(ctx);
        }
    }

    pub(crate) fn toggle_fullscreen(&mut self, ctx: &Context) {
        self.fullscreen = !self.fullscreen;
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
        ctx.request_repaint();
    }

    pub(crate) fn set_mini_mode(&mut self, on: bool, ctx: &Context) {
        if self.mini_mode == on {
            return;
        }
        if on {
            let size = ctx.screen_rect().size();
            if size.x > 700.0 && size.y > 400.0 {
                self.normal_window_size = size;
            }
            self.settings_open = false;
            self.manual_search = None;
            self.mini_mode = true;
        } else {
            self.mini_mode = false;
        }
        ctx.request_repaint();
    }

    fn apply_viewport_mode(&mut self, ctx: &Context) {
        if self.viewport_mode_applied == Some(self.mini_mode) {
            return;
        }
        self.viewport_mode_applied = Some(self.mini_mode);
        if self.mini_mode {
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::new(400.0, 168.0)));
            ctx.send_viewport_cmd(ViewportCommand::MaxInnerSize(Vec2::new(680.0, 300.0)));
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(452.0, 190.0)));
            ctx.send_viewport_cmd(ViewportCommand::Resizable(false));
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop));
        } else {
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::Normal));
            ctx.send_viewport_cmd(ViewportCommand::Resizable(true));
            ctx.send_viewport_cmd(ViewportCommand::MaxInnerSize(Vec2::new(16384.0, 16384.0)));
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::new(980.0, 620.0)));
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(self.normal_window_size));
        }
    }

    fn update_window_title(&mut self, ctx: &Context) {
        let title = match self.current_track.as_ref() {
            Some(t) if self.current_track_id.is_some() => {
                format!("VortexSync · {} — {}", t.title, t.artist_display())
            }
            _ => "VortexSync".to_string(),
        };
        if title != self.last_window_title {
            self.last_window_title = title.clone();
            ctx.send_viewport_cmd(ViewportCommand::Title(title));
        }
    }

    // ------------------------------------------------------------------ overlays

    fn draw_toasts(&mut self, ctx: &Context) {
        if self.toasts.is_empty() {
            return;
        }
        let offset = if self.mini_mode {
            egui::vec2(-10.0, -8.0)
        } else {
            egui::vec2(-20.0, -152.0)
        };
        egui::Area::new(egui::Id::new("vx_toasts"))
            .anchor(Align2::RIGHT_BOTTOM, offset)
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_max_width(440.0);
                ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                    for toast in self.toasts.iter().rev().take(4) {
                        let (accent, fg) = match toast.level {
                            ToastLevel::Info => (theme::LIME, theme::TEXT),
                            ToastLevel::Warn => (theme::CYAN, theme::TEXT),
                            ToastLevel::Error => (theme::CORAL, theme::TEXT),
                        };
                        egui::Frame::new()
                            .fill(theme::PANEL_HI)
                            .stroke(Stroke::new(1.5_f32, accent))
                            .corner_radius(theme::CR0)
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (bar, _) = ui.allocate_exact_size(
                                        egui::vec2(4.0, 18.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(bar, theme::CR0, accent);
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&toast.text)
                                                .font(theme::body(12.5))
                                                .color(fg),
                                        )
                                        .wrap(),
                                    );
                                });
                            });
                    }
                });
            });
    }

    fn draw_drop_overlay(&mut self, ctx: &Context) {
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if !hovering {
            return;
        }
        egui::Area::new(egui::Id::new("vx_drop_overlay"))
            .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::PANEL)
                    .stroke(Stroke::new(3.0_f32, theme::LIME))
                    .corner_radius(theme::CR0)
                    .inner_margin(Margin::symmetric(26, 20))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new("SUELTA PARA INDEXAR EN LA BIBLIOTECA")
                                .font(theme::display(20.0))
                                .color(theme::LIME),
                        );
                        ui.label(
                            egui::RichText::new("Audio y video soportados · los archivos no se copian")
                                .font(theme::body(12.5))
                                .color(theme::MUTED),
                        );
                    });
            });
    }

    // ------------------------------------------------------------------ frame

    fn schedule_repaint(&self, ctx: &Context) {
        let now = self.last_frame_time;
        let starting = self.current_track_id.is_some()
            && !self.snapshot.connected
            && self.snapshot.error.is_none();
        let video_burst = now < self.video_burst_until;
        let active = self.snapshot.is_playing()
            || starting
            || video_burst
            || self.installing_tool.is_some();
        let any_loading = self.lyrics.values().any(|s| s.loading)
            || self.manual_search.as_ref().map(|m| m.loading).unwrap_or(false)
            || self.yt_loading
            || !self.yt_thumbs_pending.is_empty();
        let delay_ms = if active || any_loading {
            (1000 / self.config.profile.ui_fps().max(5)) as u64
        } else {
            220
        };
        ctx.request_repaint_after(Duration::from_millis(delay_ms));
    }

    fn handle_close_request(&mut self, ctx: &Context) {
        if ctx.input(|i| i.viewport().close_requested()) {
            self.cancel_youtube_search();
            self.downloads.cancel_all();
            self.save_config_now();
        }
    }
}

impl eframe::App for VortexApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        let now = ctx.input(|i| i.time);
        self.last_frame_time = now;

        self.handle_close_request(ctx);
        self.drain_events(ctx);
        self.snapshot = self.player.snapshot();
        self.check_eof(ctx);
        self.handle_dropped(ctx);
        self.handle_shortcuts(ctx);
        self.apply_viewport_mode(ctx);
        self.update_window_title(ctx);
        self.update_video(ctx);

        if self.mini_mode {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(theme::BG))
                .show(ctx, |ui| {
                    ui::mini::show(self, ctx, ui);
                });
        } else {
            egui::TopBottomPanel::top("vx_topbar")
                .exact_height(54.0)
                .frame(egui::Frame::NONE.fill(theme::PANEL))
                .show(ctx, |ui| {
                    ui::topbar::show(self, ctx, ui);
                });
            egui::TopBottomPanel::bottom("vx_controls")
                .exact_height(142.0)
                .frame(egui::Frame::NONE.fill(theme::PANEL))
                .show(ctx, |ui| {
                    ui::player::controls(self, ctx, ui);
                });
            if !self.focus_mode {
                egui::SidePanel::left("vx_library")
                    .resizable(true)
                    .default_width(366.0)
                    .width_range(300.0..=560.0)
                    .frame(
                        egui::Frame::NONE
                            .fill(theme::PANEL)
                            .stroke(Stroke::new(1.0_f32, theme::LINE_DIM))
                            .inner_margin(Margin::same(12)),
                    )
                    .show(ctx, |ui| {
                        ui::library_panel::show(self, ctx, ui);
                    });
                egui::SidePanel::right("vx_right")
                    .resizable(true)
                    .default_width(408.0)
                    .width_range(330.0..=620.0)
                    .frame(
                        egui::Frame::NONE
                            .fill(theme::PANEL)
                            .stroke(Stroke::new(1.0_f32, theme::LINE_DIM))
                            .inner_margin(Margin::same(12)),
                    )
                    .show(ctx, |ui| {
                        ui::right_panel::show(self, ctx, ui);
                    });
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(theme::STAGE_BG))
                .show(ctx, |ui| {
                    ui::player::stage(self, ctx, ui);
                });
        }

        if self.settings_open {
            ui::settings::show(self, ctx);
        }
        if self.manual_search.is_some() {
            ui::lyrics_panel::show_manual_search(self, ctx);
        }
        self.draw_toasts(ctx);
        self.draw_drop_overlay(ctx);

        // Limpieza de toasts caducados.
        while self
            .toasts
            .front()
            .map(|t| t.expires_at <= now)
            .unwrap_or(false)
        {
            self.toasts.pop_front();
        }

        // Autoguardado diferido de la configuración.
        if self.config_dirty && now - self.last_config_save > 1.0 {
            self.save_config_now();
        }

        self.schedule_repaint(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.cancel_youtube_search();
        self.downloads.cancel_all();
        self.save_config_now();
    }
}
