//! Gestor de descargas de YouTube vía `yt-dlp` (proceso hijo asíncrono, cola con
//! concurrencia limitada, progreso en tiempo real, reintentos y cancelación limpia).

use crate::config::AppPaths;
use crate::events::{AppEvent, DownloadOutcome, EventSink};
use crate::library::meta::clean_title;
use crate::media::tools::{tokio_command, ToolSet};
use crate::model::QualityPreset;
use crate::util::{lock_or_recover, now_unix};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::{mpsc, Notify, Semaphore};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadStatus {
    Queued,
    Running,
    Completed,
    Failed(String),
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct DownloadJob {
    pub id: i64,
    pub target: String,
    pub display_title: String,
    pub preset: QualityPreset,
    pub auto_play: bool,
    pub status: DownloadStatus,
    pub progress: f32,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bps: f64,
    pub eta_secs: Option<u64>,
    pub attempts: u32,
    pub max_attempts: u32,
    pub error: Option<String>,
    pub file_path: Option<PathBuf>,
    pub created_at: i64,
}

impl DownloadJob {
    pub fn is_active(&self) -> bool {
        matches!(self.status, DownloadStatus::Queued | DownloadStatus::Running)
    }

    pub fn is_finished(&self) -> bool {
        matches!(
            self.status,
            DownloadStatus::Completed | DownloadStatus::Failed(_) | DownloadStatus::Cancelled
        )
    }

    pub fn progress_fraction(&self) -> f32 {
        match self.status {
            DownloadStatus::Completed => 1.0,
            _ => self.progress.clamp(0.0, 1.0),
        }
    }

    pub fn status_label(&self) -> &'static str {
        match self.status {
            DownloadStatus::Queued => "EN COLA",
            DownloadStatus::Running => "DESCARGANDO",
            DownloadStatus::Completed => "LISTO",
            DownloadStatus::Failed(_) => "ERROR",
            DownloadStatus::Cancelled => "CANCELADO",
        }
    }

    pub fn can_retry(&self) -> bool {
        matches!(
            self.status,
            DownloadStatus::Failed(_) | DownloadStatus::Cancelled
        )
    }
}

struct JobCancel {
    flag: AtomicBool,
    notify: Notify,
}

impl JobCancel {
    fn new() -> Self {
        Self {
            flag: AtomicBool::new(false),
            notify: Notify::new(),
        }
    }

    fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
}

/// Espera hasta que el token de cancelación esté activo (comprueba el flag antes de dormir).
async fn wait_cancelled(cancel: &JobCancel) {
    loop {
        if cancel.flag.load(Ordering::SeqCst) {
            return;
        }
        let notified = cancel.notify.notified();
        if cancel.flag.load(Ordering::SeqCst) {
            return;
        }
        notified.await;
    }
}

#[derive(Default)]
struct Inner {
    jobs: Vec<DownloadJob>,
    cancels: HashMap<i64, Arc<JobCancel>>,
}

/// Manejador clonable de la cola de descargas.
#[derive(Clone)]
pub struct DownloadManager {
    rt: tokio::runtime::Handle,
    paths: AppPaths,
    tools: Arc<Mutex<ToolSet>>,
    library_dir: Arc<Mutex<PathBuf>>,
    sink: EventSink,
    inner: Arc<Mutex<Inner>>,
    semaphore: Arc<Semaphore>,
    next_id: Arc<AtomicI64>,
}

impl DownloadManager {
    pub fn new(
        rt: tokio::runtime::Handle,
        paths: AppPaths,
        tools: ToolSet,
        library_dir: PathBuf,
        sink: EventSink,
        max_concurrent: usize,
    ) -> Self {
        Self {
            rt,
            paths,
            tools: Arc::new(Mutex::new(tools)),
            library_dir: Arc::new(Mutex::new(library_dir)),
            sink,
            inner: Arc::new(Mutex::new(Inner::default())),
            semaphore: Arc::new(Semaphore::new(max_concurrent.max(1))),
            next_id: Arc::new(AtomicI64::new(1)),
        }
    }

    pub fn set_tools(&self, tools: ToolSet) {
        *lock_or_recover(&self.tools) = tools;
    }

    pub fn set_library_dir(&self, dir: PathBuf) {
        *lock_or_recover(&self.library_dir) = dir;
    }

    pub fn tools_snapshot(&self) -> ToolSet {
        lock_or_recover(&self.tools).clone()
    }

    pub fn snapshot(&self) -> Vec<DownloadJob> {
        lock_or_recover(&self.inner).jobs.clone()
    }

    pub fn active_count(&self) -> usize {
        lock_or_recover(&self.inner)
            .jobs
            .iter()
            .filter(|j| j.is_active())
            .count()
    }

    /// Añade una descarga a la cola. `target` puede ser una URL o un término de búsqueda.
    pub fn enqueue(
        &self,
        target: &str,
        preset: QualityPreset,
        auto_play: bool,
    ) -> Result<i64, String> {
        let target = target.trim();
        if target.is_empty() {
            return Err("Escribe una URL de YouTube o un término de búsqueda.".to_string());
        }
        {
            let tools = lock_or_recover(&self.tools);
            if tools.yt_dlp.is_none() {
                return Err(
                    "yt-dlp no está instalado o no se detectó. Instálalo desde Ajustes o añádelo al PATH."
                        .to_string(),
                );
            }
            if tools.ffmpeg.is_none() {
                return Err(
                    "ffmpeg no está instalado o no se detectó. VortexSync lo necesita para convertir audio/video."
                        .to_string(),
                );
            }
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let is_url = target.starts_with("http://") || target.starts_with("https://");
        let display_title = if is_url {
            target.to_string()
        } else {
            format!("Buscando: {target}")
        };
        let job = DownloadJob {
            id,
            target: target.to_string(),
            display_title,
            preset,
            auto_play,
            status: DownloadStatus::Queued,
            progress: 0.0,
            downloaded_bytes: 0,
            total_bytes: 0,
            speed_bps: 0.0,
            eta_secs: None,
            attempts: 0,
            max_attempts: 3,
            error: None,
            file_path: None,
            created_at: now_unix(),
        };
        let cancel = Arc::new(JobCancel::new());
        {
            let mut inner = lock_or_recover(&self.inner);
            inner.jobs.insert(0, job.clone());
            inner.cancels.insert(id, cancel.clone());
        }
        self.sink.emit(AppEvent::DownloadUpdated);
        self.spawn_job(job, cancel);
        Ok(id)
    }

    pub fn cancel(&self, id: i64) {
        let token = lock_or_recover(&self.inner).cancels.get(&id).cloned();
        if let Some(token) = token {
            token.cancel();
        }
    }

    /// Reintenta una descarga fallida o cancelada (con nuevos reintentos disponibles).
    pub fn retry(&self, id: i64) -> Result<(), String> {
        let (job, cancel) = {
            let mut inner = lock_or_recover(&self.inner);
            let cancel = Arc::new(JobCancel::new());
            let job = {
                let Some(job) = inner.jobs.iter_mut().find(|j| j.id == id) else {
                    return Err("La descarga ya no existe.".to_string());
                };
                if !job.can_retry() {
                    return Err("Solo se pueden reintentar descargas fallidas o canceladas.".to_string());
                }
                job.status = DownloadStatus::Queued;
                job.progress = 0.0;
                job.downloaded_bytes = 0;
                job.total_bytes = 0;
                job.speed_bps = 0.0;
                job.eta_secs = None;
                job.attempts = 0;
                job.error = None;
                job.file_path = None;
                job.clone()
            };
            inner.cancels.insert(id, cancel.clone());
            (job, cancel)
        };
        self.sink.emit(AppEvent::DownloadUpdated);
        self.spawn_job(job, cancel);
        Ok(())
    }

    /// Elimina una descarga ya finalizada de la lista.
    pub fn remove(&self, id: i64) -> bool {
        let mut inner = lock_or_recover(&self.inner);
        let Some(pos) = inner.jobs.iter().position(|j| j.id == id) else {
            return false;
        };
        if inner.jobs[pos].is_active() {
            return false;
        }
        inner.jobs.remove(pos);
        inner.cancels.remove(&id);
        drop(inner);
        self.sink.emit(AppEvent::DownloadUpdated);
        true
    }

    pub fn clear_finished(&self) {
        let mut inner = lock_or_recover(&self.inner);
        let before = inner.jobs.len();
        inner.jobs.retain(|j| j.is_active());
        let removed: Vec<i64> = inner
            .cancels
            .keys()
            .copied()
            .filter(|id| !inner.jobs.iter().any(|j| j.id == *id))
            .collect();
        for id in removed {
            inner.cancels.remove(&id);
        }
        let changed = inner.jobs.len() != before;
        drop(inner);
        if changed {
            self.sink.emit(AppEvent::DownloadUpdated);
        }
    }

    pub fn cancel_all(&self) {
        let tokens: Vec<Arc<JobCancel>> = lock_or_recover(&self.inner)
            .cancels
            .values()
            .cloned()
            .collect();
        for token in tokens {
            token.cancel();
        }
    }

    fn spawn_job(&self, job: DownloadJob, cancel: Arc<JobCancel>) {
        let mgr = self.clone();
        self.rt.spawn(async move {
            mgr.run_job(job, cancel).await;
        });
    }

    fn mutate(&self, id: i64, f: impl FnOnce(&mut DownloadJob)) {
        let changed = {
            let mut inner = lock_or_recover(&self.inner);
            match inner.jobs.iter_mut().find(|j| j.id == id) {
                Some(job) => {
                    f(job);
                    true
                }
                None => false,
            }
        };
        if changed {
            self.sink.emit(AppEvent::DownloadUpdated);
        }
    }

    fn forget_cancel(&self, id: i64) {
        lock_or_recover(&self.inner).cancels.remove(&id);
    }

    fn finish_cancelled(&self, id: i64) {
        self.mutate(id, |j| {
            j.status = DownloadStatus::Cancelled;
            j.speed_bps = 0.0;
            j.eta_secs = None;
            j.error = None;
        });
        self.forget_cancel(id);
    }

    fn finish_failed(&self, id: i64, message: String) {
        self.mutate(id, |j| {
            j.status = DownloadStatus::Failed(message.clone());
            j.speed_bps = 0.0;
            j.eta_secs = None;
            j.error = Some(message);
        });
        self.forget_cancel(id);
    }

    async fn run_job(self, job: DownloadJob, cancel: Arc<JobCancel>) {
        let id = job.id;
        // 1) Esperar turno (concurrencia limitada) o cancelación mientras está en cola.
        let permit = {
            let sem = self.semaphore.clone();
            tokio::select! {
                biased;
                _ = wait_cancelled(&cancel) => {
                    self.finish_cancelled(id);
                    return;
                }
                p = sem.acquire_owned() => match p {
                    Ok(p) => p,
                    Err(_) => {
                        self.finish_failed(id, "La cola de descargas se cerró.".to_string());
                        return;
                    }
                }
            }
        };
        let _permit = permit;
        if cancel.is_cancelled() {
            self.finish_cancelled(id);
            return;
        }

        let tools = self.tools_snapshot();
        let Some(yt_dlp) = tools.yt_dlp.clone() else {
            self.finish_failed(
                id,
                "yt-dlp no está instalado o no se detectó.".to_string(),
            );
            return;
        };
        let Some(ffmpeg) = tools.ffmpeg.clone() else {
            self.finish_failed(
                id,
                "ffmpeg no está instalado o no se detectó.".to_string(),
            );
            return;
        };
        let out_dir = lock_or_recover(&self.library_dir).clone();
        if let Err(e) = std::fs::create_dir_all(&out_dir) {
            self.finish_failed(
                id,
                format!("No se pudo crear la carpeta de biblioteca {}: {e}", out_dir.display()),
            );
            return;
        }

        let mut last_error = String::from("Error desconocido");
        for attempt in 1..=job.max_attempts.max(1) {
            if cancel.is_cancelled() {
                self.finish_cancelled(id);
                return;
            }
            self.mutate(id, |j| {
                j.status = DownloadStatus::Running;
                j.attempts = attempt;
                j.error = None;
                j.speed_bps = 0.0;
                j.eta_secs = None;
            });

            let meta_file = self
                .paths
                .tmp_dir
                .join(format!("vx-meta-{}-{}.txt", id, attempt));
            let _ = std::fs::remove_file(&meta_file);

            let result = self
                .run_attempt(&job, &yt_dlp, Some(ffmpeg.as_path()), &out_dir, &meta_file, &cancel)
                .await;
            let _ = std::fs::remove_file(&meta_file);

            match result {
                AttemptResult::Completed(mut outcome) => {
                    let title = clean_title(&outcome.raw_title);
                    let path_clone = outcome.path.clone();
                    let mut final_total = 0u64;
                    self.mutate(id, |j| {
                        final_total = j.total_bytes;
                        j.status = DownloadStatus::Completed;
                        j.progress = 1.0;
                        j.speed_bps = 0.0;
                        j.eta_secs = Some(0);
                        j.error = None;
                        j.file_path = Some(path_clone);
                        if !title.is_empty() {
                            j.display_title = title.clone();
                        }
                        if j.total_bytes > 0 {
                            j.downloaded_bytes = j.total_bytes;
                        }
                    });
                    outcome.total_bytes = final_total;
                    self.forget_cancel(id);
                    self.sink.emit(AppEvent::DownloadCompleted {
                        job_id: id,
                        target: job.target.clone(),
                        title: outcome.raw_title.clone(),
                        outcome: Ok(outcome),
                        auto_play: job.auto_play,
                    });
                    return;
                }
                AttemptResult::Cancelled => {
                    self.finish_cancelled(id);
                    return;
                }
                AttemptResult::Failed(err) => {
                    last_error = err;
                    log::warn!(
                        "Descarga {} falló (intento {}/{}): {}",
                        id,
                        attempt,
                        job.max_attempts,
                        last_error
                    );
                    if attempt < job.max_attempts {
                        self.mutate(id, |j| {
                            j.status = DownloadStatus::Queued;
                            j.speed_bps = 0.0;
                            j.eta_secs = None;
                            j.error = Some(format!(
                                "Reintentando ({}/{}): {}",
                                attempt + 1,
                                j.max_attempts,
                                last_error
                            ));
                        });
                        let backoff = Duration::from_millis(1200 * attempt as u64);
                        tokio::select! {
                            _ = wait_cancelled(&cancel) => {
                                self.finish_cancelled(id);
                                return;
                            }
                            _ = tokio::time::sleep(backoff) => {}
                        }
                    }
                }
            }
        }

        let message = last_error.clone();
        self.finish_failed(id, message.clone());
        self.sink.emit(AppEvent::DownloadCompleted {
            job_id: id,
            target: job.target.clone(),
            title: job.display_title.clone(),
            outcome: Err(message),
            auto_play: false,
        });
    }

    fn apply_progress(&self, job_id: i64, fields: &str) {
        let parts: Vec<&str> = fields.split('|').collect();
        if parts.len() < 5 {
            return;
        }
        let downloaded = parse_num(parts[0]).unwrap_or(0.0).max(0.0) as u64;
        let total_exact = parse_num(parts[1]).unwrap_or(0.0).max(0.0) as u64;
        let total_est = parse_num(parts[2]).unwrap_or(0.0).max(0.0) as u64;
        let speed = parse_num(parts[3]).unwrap_or(0.0).max(0.0);
        let eta = parse_num(parts[4]).filter(|v| *v >= 0.0).map(|v| v.round() as u64);
        let title: String = parts[5..].join("|");
        let total = if total_exact > 0 { total_exact } else { total_est };
        let progress = if total > 0 {
            (downloaded as f32 / total as f32).clamp(0.0, 0.995)
        } else {
            0.0
        };
        self.mutate(job_id, |j| {
            if j.status != DownloadStatus::Running {
                return;
            }
            j.progress = progress;
            j.downloaded_bytes = downloaded;
            if total > 0 {
                j.total_bytes = total;
            }
            j.speed_bps = speed;
            j.eta_secs = eta;
            let clean = clean_title(title.trim());
            if !clean.is_empty() && (j.display_title == j.target || j.display_title.starts_with("Buscando:")) {
                j.display_title = clean;
            }
        });
    }

    async fn run_attempt(
        &self,
        job: &DownloadJob,
        yt_dlp: &Path,
        ffmpeg: Option<&Path>,
        out_dir: &Path,
        meta_file: &Path,
        cancel: &JobCancel,
    ) -> AttemptResult {
        let mut cmd = tokio_command(yt_dlp);
        cmd.arg("--no-config")
            .arg("--no-playlist")
            .arg("--newline")
            .arg("--no-colors")
            .arg("--windows-filenames")
            .arg("--trim-filenames")
            .arg("120")
            .arg("--no-simulate")
            .arg("--no-mtime")
            .arg("--write-thumbnail")
            .arg("--progress-template")
            .arg("download:VXPROG|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s|%(info.title)s")
            .arg("--print-to-file")
            .arg("after_move:filepath")
            .arg(meta_file)
            .arg("--print-to-file")
            .arg("after_move:VXTITLE|%(title)s")
            .arg(meta_file)
            .arg("--print-to-file")
            .arg("after_move:VXARTIST|%(artist)s|%(creator)s|%(uploader)s")
            .arg(meta_file)
            .arg("--print-to-file")
            .arg("after_move:VXALBUM|%(album)s|%(duration)s|%(thumbnail)s|%(id)s")
            .arg(meta_file)
            .arg("-P")
            .arg(out_dir)
            .arg("-o")
            .arg("%(title)s [%(id)s].%(ext)s");

        if let Some(ffmpeg) = ffmpeg {
            if let Some(dir) = ffmpeg.parent() {
                cmd.arg("--ffmpeg-location").arg(dir);
            }
        }
        match job.preset {
            QualityPreset::AudioMp3 => {
                cmd.arg("-x")
                    .arg("--audio-format")
                    .arg("mp3")
                    .arg("--audio-quality")
                    .arg("0");
            }
            QualityPreset::AudioM4a => {
                cmd.arg("-f")
                    .arg("bestaudio[ext=m4a]/bestaudio")
                    .arg("-x")
                    .arg("--audio-format")
                    .arg("m4a")
                    .arg("--audio-quality")
                    .arg("0");
            }
            QualityPreset::Video1080 => {
                cmd.arg("-f")
                    .arg("bestvideo[height<=1080][ext=mp4]+bestaudio[ext=m4a]/best[height<=1080][ext=mp4]/best[height<=1080]/best")
                    .arg("--merge-output-format")
                    .arg("mp4");
            }
            QualityPreset::Video720 => {
                cmd.arg("-f")
                    .arg("bestvideo[height<=720][ext=mp4]+bestaudio[ext=m4a]/best[height<=720][ext=mp4]/best[height<=720]/best")
                    .arg("--merge-output-format")
                    .arg("mp4");
            }
            QualityPreset::VideoBest => {
                cmd.arg("-f")
                    .arg("bestvideo+bestaudio/best")
                    .arg("--merge-output-format")
                    .arg("mkv");
            }
        }

        let target = job.target.trim();
        let is_url = target.starts_with("http://") || target.starts_with("https://");
        let spec = if is_url {
            target.to_string()
        } else {
            format!("ytsearch1:{target}")
        };
        // `--` evita que un objetivo que empiece por `-` se interprete como opción.
        cmd.arg("--").arg(&spec);
        cmd.stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null())
            .kill_on_drop(true);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => return AttemptResult::Failed(format!("No se pudo iniciar yt-dlp: {e}")),
        };

        let (tx, mut rx) = mpsc::unbounded_channel::<LineMsg>();
        if let Some(stdout) = child.stdout.take() {
            let tx_out = tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                loop {
                    match lines.next_line().await {
                        Ok(Some(line)) => {
                            if tx_out.send(LineMsg::Stdout(line)).is_err() {
                                break;
                            }
                        }
                        Ok(None) | Err(_) => break,
                    }
                }
            });
        }
        if let Some(stderr) = child.stderr.take() {
            let tx_err = tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                loop {
                    match lines.next_line().await {
                        Ok(Some(line)) => {
                            if tx_err.send(LineMsg::Stderr(line)).is_err() {
                                break;
                            }
                        }
                        Ok(None) | Err(_) => break,
                    }
                }
            });
        }
        drop(tx);

        let mut stderr_tail: VecDeque<String> = VecDeque::new();
        let status = loop {
            tokio::select! {
                biased;
                _ = wait_cancelled(cancel) => {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    return AttemptResult::Cancelled;
                }
                msg = rx.recv() => {
                    match msg {
                        Some(LineMsg::Stdout(line)) => {
                            if let Some(fields) = line.strip_prefix("VXPROG|") {
                                self.apply_progress(job.id, fields);
                            } else if !line.trim().is_empty() {
                                log::debug!("yt-dlp[{}]: {line}", job.id);
                            }
                        }
                        Some(LineMsg::Stderr(line)) => {
                            let trimmed = line.trim();
                            if !trimmed.is_empty() {
                                log::debug!("yt-dlp[{}] err: {trimmed}", job.id);
                                if stderr_tail.len() >= 6 {
                                    stderr_tail.pop_front();
                                }
                                stderr_tail.push_back(trimmed.to_string());
                            }
                        }
                        None => {
                            match child.wait().await {
                                Ok(st) => break st,
                                Err(e) => {
                                    return AttemptResult::Failed(format!("Esperando a yt-dlp: {e}"));
                                }
                            }
                        }
                    }
                }
            }
        };
        if cancel.is_cancelled() {
            return AttemptResult::Cancelled;
        }
        if !status.success() {
            let tail = stderr_tail
                .iter()
                .rev()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" · ");
            let msg = if tail.is_empty() {
                format!("yt-dlp terminó con {status}")
            } else {
                format!("yt-dlp terminó con {status}: {}", truncate_chars(&tail, 360))
            };
            return AttemptResult::Failed(msg);
        }

        match parse_meta_file(meta_file, out_dir, &job.display_title, job.preset) {
            Ok(outcome) => AttemptResult::Completed(outcome),
            Err(e) => AttemptResult::Failed(e),
        }
    }
}

enum LineMsg {
    Stdout(String),
    Stderr(String),
}

enum AttemptResult {
    Completed(DownloadOutcome),
    Failed(String),
    Cancelled,
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn parse_num(raw: &str) -> Option<f64> {
    let t = raw.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("NA") || t.eq_ignore_ascii_case("None") || t.eq_ignore_ascii_case("null") {
        return None;
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn yt_field(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("NA") || t.eq_ignore_ascii_case("None") || t.eq_ignore_ascii_case("null") {
        None
    } else {
        Some(t.to_string())
    }
}

/// Lee el archivo de metadatos que escribe yt-dlp con `--print-to-file`.
fn parse_meta_file(
    meta_file: &Path,
    out_dir: &Path,
    fallback_title: &str,
    preset: QualityPreset,
) -> Result<DownloadOutcome, String> {
    let raw = std::fs::read_to_string(meta_file)
        .map_err(|e| format!("No se pudo leer la salida de metadatos de yt-dlp: {e}"))?;
    let mut file_path: Option<PathBuf> = None;
    let mut title = String::new();
    let mut uploader = String::new();
    let mut album = String::new();
    let mut duration_secs = 0.0_f64;
    let mut youtube_id: Option<String> = None;

    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("VXTITLE|") {
            title = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("VXARTIST|") {
            for part in rest.split('|') {
                if let Some(v) = yt_field(part) {
                    uploader = v;
                    break;
                }
            }
        } else if let Some(rest) = line.strip_prefix("VXALBUM|") {
            let parts: Vec<&str> = rest.split('|').collect();
            album = parts.first().and_then(|s| yt_field(s)).unwrap_or_default();
            duration_secs = parts
                .get(1)
                .and_then(|s| parse_num(s))
                .filter(|d| *d > 0.0)
                .unwrap_or(0.0);
            youtube_id = parts.get(3).and_then(|s| yt_field(s));
        } else if !line.starts_with("VX") && file_path.is_none() {
            file_path = Some(PathBuf::from(line));
        }
    }

    let mut path = file_path.ok_or_else(|| {
        "yt-dlp terminó pero no informó del archivo descargado (¿la URL es válida?).".to_string()
    })?;
    if !path.is_absolute() {
        path = out_dir.join(path);
    }
    if !path.is_file() {
        return Err(format!(
            "yt-dlp informó del archivo {}, pero no existe en disco.",
            path.display()
        ));
    }

    // Miniatura sidecar: mismo stem que el archivo descargado, extensión de imagen.
    let mut thumbnail: Option<PathBuf> = None;
    if let (Some(parent), Some(stem)) = (path.parent(), path.file_stem()) {
        let stem_str = stem.to_string_lossy();
        for ext in ["jpg", "jpeg", "png", "webp"] {
            let candidate = parent.join(format!("{stem_str}.{ext}"));
            if candidate.is_file() {
                thumbnail = Some(candidate);
                break;
            }
        }
    }

    let raw_title = if title.trim().is_empty() {
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| fallback_title.to_string());
        // Quita el sufijo " [id]" añadido por la plantilla de salida.
        match stem.rfind(" [") {
            Some(pos) if stem.ends_with(']') => stem[..pos].to_string(),
            _ => stem,
        }
    } else {
        title
    };

    Ok(DownloadOutcome {
        path,
        raw_title,
        uploader,
        album,
        duration_ms: (duration_secs * 1000.0).round().max(0.0) as i64,
        thumbnail,
        youtube_id,
        preset,
        total_bytes: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_num_handles_na_and_floats() {
        assert_eq!(parse_num("NA"), None);
        assert_eq!(parse_num("None"), None);
        assert_eq!(parse_num("2592784.55"), Some(2592784.55));
        assert_eq!(parse_num("12"), Some(12.0));
        assert_eq!(parse_num(""), None);
    }

    #[test]
    fn parses_metadata_file() {
        let dir = std::env::temp_dir().join(format!("vx-meta-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let media = dir.join("Me at the zoo [jNQXAC9IVRw].m4a");
        let thumb = dir.join("Me at the zoo [jNQXAC9IVRw].webp");
        let meta = dir.join("_meta.txt");
        let _ = std::fs::write(&media, b"fake");
        let _ = std::fs::write(&thumb, b"fake");
        let content = format!(
            "{}\nVXTITLE|Me at the zoo\nVXARTIST|NA|NA|jawed\nVXALBUM|NA|19|https://example.com/t.jpg|jNQXAC9IVRw\n",
            media.display()
        );
        let _ = std::fs::write(&meta, content);
        let outcome = parse_meta_file(&meta, &dir, "fallback", QualityPreset::AudioM4a).expect("meta");
        assert_eq!(outcome.raw_title, "Me at the zoo");
        assert_eq!(outcome.uploader, "jawed");
        assert_eq!(outcome.duration_ms, 19_000);
        assert_eq!(outcome.youtube_id.as_deref(), Some("jNQXAC9IVRw"));
        assert_eq!(outcome.thumbnail.as_deref(), Some(thumb.as_path()));
        assert_eq!(outcome.path, media);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn job_status_helpers() {
        let mut job = DownloadJob {
            id: 1,
            target: "x".into(),
            display_title: "x".into(),
            preset: QualityPreset::AudioMp3,
            auto_play: false,
            status: DownloadStatus::Queued,
            progress: 0.5,
            downloaded_bytes: 0,
            total_bytes: 0,
            speed_bps: 0.0,
            eta_secs: None,
            attempts: 0,
            max_attempts: 3,
            error: None,
            file_path: None,
            created_at: 0,
        };
        assert!(job.is_active());
        assert!(!job.can_retry());
        job.status = DownloadStatus::Failed("x".into());
        assert!(job.is_finished());
        assert!(job.can_retry());
        job.status = DownloadStatus::Completed;
        assert_eq!(job.progress_fraction(), 1.0);
    }
}
