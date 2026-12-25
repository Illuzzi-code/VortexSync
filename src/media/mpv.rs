//! Motor de reproducción de audio y reloj maestro usando `mpv` vía IPC JSON.
//!
//! mpv se lanza sin ventana ni video (`--vid=no`): reproduce el audio y mantiene el reloj
//! (posición, duración, pausa, EOF). El video lo decodifica `ffmpeg` por separado.

use crate::media::tools::tokio_command;
use crate::util::lock_or_recover;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::Child;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

#[derive(Clone, Debug)]
pub struct PlaybackSnapshot {
    pub connected: bool,
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub idle: bool,
    pub eof: bool,
    pub volume: f64,
    pub error: Option<String>,
    pub epoch: u64,
}

impl Default for PlaybackSnapshot {
    fn default() -> Self {
        Self {
            connected: false,
            position: 0.0,
            duration: 0.0,
            paused: false,
            idle: true,
            eof: false,
            volume: 80.0,
            error: None,
            epoch: 0,
        }
    }
}

impl PlaybackSnapshot {
    /// ¿Está sonando algo de verdad? (conectado, sin pausa, sin EOF, sin idle)
    pub fn is_playing(&self) -> bool {
        self.connected && !self.paused && !self.eof && !self.idle
    }
}

pub type SharedPlayback = Arc<Mutex<PlaybackSnapshot>>;

#[derive(Debug)]
enum PlayerCmd {
    Load { path: String },
    SetPause(bool),
    Seek(f64),
    SetVolume(f64),
    Stop,
    Quit,
}

/// Controlador síncrono del reproductor; los comandos viajan a una tarea tokio.
pub struct Player {
    tx: Option<UnboundedSender<PlayerCmd>>,
    shared: SharedPlayback,
    mpv_path: Option<PathBuf>,
    rt: tokio::runtime::Handle,
    volume: f64,
    epoch: u64,
}

impl Player {
    pub fn new(mpv_path: Option<PathBuf>, rt: tokio::runtime::Handle, volume: u8) -> Self {
        let mut shared = PlaybackSnapshot::default();
        shared.volume = volume as f64;
        Self {
            tx: None,
            shared: Arc::new(Mutex::new(shared)),
            mpv_path,
            rt,
            volume: volume as f64,
            epoch: 0,
        }
    }

    pub fn set_tool(&mut self, mpv_path: Option<PathBuf>) {
        self.mpv_path = mpv_path;
    }

    pub fn snapshot(&self) -> PlaybackSnapshot {
        lock_or_recover(&self.shared).clone()
    }

    pub fn shared(&self) -> SharedPlayback {
        self.shared.clone()
    }

    pub fn has_mpv(&self) -> bool {
        self.mpv_path.is_some()
    }

    fn ensure_started(&mut self) -> Result<(), String> {
        if self.tx.is_some() {
            return Ok(());
        }
        let mpv = self.mpv_path.clone().ok_or_else(|| {
            "mpv no está instalado o no se encontró en PATH. Instálalo y pulsa REFRESCAR en Ajustes."
                .to_string()
        })?;
        let (tx, rx) = mpsc::unbounded_channel();
        let shared = self.shared.clone();
        let pipe = new_ipc_path();
        let volume = self.volume;
        self.rt
            .spawn(run_mpv(mpv, pipe, rx, shared, volume));
        self.tx = Some(tx);
        Ok(())
    }

    /// Carga un archivo (o URL soportada por mpv) y empieza a reproducirlo desde 0.
    pub fn load(&mut self, path: &Path) -> Result<(), String> {
        self.epoch = self.epoch.wrapping_add(1);
        let epoch = self.epoch;
        let path_str = path.to_string_lossy().into_owned();
        {
            let mut st = lock_or_recover(&self.shared);
            st.position = 0.0;
            st.duration = 0.0;
            st.paused = false;
            st.eof = false;
            st.idle = false;
            st.error = None;
            st.epoch = epoch;
        }
        for attempt in 0..2 {
            {
                let st = lock_or_recover(&self.shared);
                // Si la sesión anterior murió (error + desconectado), descartamos el canal.
                if self.tx.is_some() && !st.connected && st.error.is_some() {
                    self.tx = None;
                }
            }
            if let Err(e) = self.ensure_started() {
                let mut st = lock_or_recover(&self.shared);
                st.idle = true;
                st.connected = false;
                st.eof = false;
                st.error = Some(e.clone());
                return Err(e);
            }
            let sent = self
                .tx
                .as_ref()
                .map(|tx| tx.send(PlayerCmd::Load { path: path_str.clone() }).is_ok())
                .unwrap_or(false);
            if sent {
                return Ok(());
            }
            self.tx = None;
            if attempt == 0 {
                let mut st = lock_or_recover(&self.shared);
                st.connected = false;
                st.error = None;
            }
        }
        {
            let mut st = lock_or_recover(&self.shared);
            st.idle = true;
            st.connected = false;
            st.eof = false;
            st.error = Some("no se pudo comunicar con mpv".to_string());
        }
        Err("no se pudo comunicar con mpv".to_string())
    }

    fn send(&self, cmd: PlayerCmd) -> bool {
        self.tx.as_ref().map(|tx| tx.send(cmd).is_ok()).unwrap_or(false)
    }

    pub fn set_paused(&mut self, paused: bool) {
        if self.send(PlayerCmd::SetPause(paused)) {
            lock_or_recover(&self.shared).paused = paused;
        }
    }

    pub fn seek(&mut self, position_secs: f64) {
        let pos = if position_secs.is_finite() {
            position_secs.max(0.0)
        } else {
            0.0
        };
        {
            // Actualización optimista para que el scrubber no rebote mientras mpv responde.
            let mut st = lock_or_recover(&self.shared);
            st.position = pos;
            st.eof = false;
            st.paused = false;
        }
        let _ = self.send(PlayerCmd::Seek(pos));
    }

    pub fn set_volume(&mut self, volume: u8) {
        let v = volume.min(100) as f64;
        self.volume = v;
        {
            let mut st = lock_or_recover(&self.shared);
            st.volume = v;
        }
        let _ = self.send(PlayerCmd::SetVolume(v));
    }

    pub fn stop(&self) {
        let _ = self.send(PlayerCmd::Stop);
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(PlayerCmd::Quit);
        }
    }
}

static IPC_COUNTER: AtomicU64 = AtomicU64::new(0);

fn new_ipc_path() -> String {
    let n = IPC_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    #[cfg(windows)]
    {
        format!(r"\\.\pipe\vortexsync-mpv-{pid}-{n}")
    }
    #[cfg(unix)]
    {
        let p = std::env::temp_dir().join(format!("vortexsync-mpv-{pid}-{n}.sock"));
        p.to_string_lossy().into_owned()
    }
}

async fn run_mpv(
    mpv_path: PathBuf,
    pipe_path: String,
    rx: UnboundedReceiver<PlayerCmd>,
    shared: SharedPlayback,
    initial_volume: f64,
) {
    #[cfg(unix)]
    let _ = std::fs::remove_file(&pipe_path);

    let mut cmd = tokio_command(&mpv_path);
    cmd.args([
        "--no-config",
        "--no-terminal",
        "--idle=yes",
        "--keep-open=yes",
        "--force-window=no",
        "--vid=no",
        "--audio-display=no",
        "--osc=no",
        "--osd-level=0",
    ])
    // mpv exige la forma `--opción=valor` para `--input-ipc-server` (con espacio falla).
    .arg(format!("--input-ipc-server={pipe_path}"))
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::piped())
    .kill_on_drop(true);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            lock_or_recover(&shared).error = Some(format!("No se pudo iniciar mpv: {e}"));
            return;
        }
    };

    // Drenamos stderr en segundo plano para diagnosticar fallos y evitar bloquear la tubería.
    let stderr_tail: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    if let Some(stderr) = child.stderr.take() {
        let tail = stderr_tail.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                log::debug!("mpv: {line}");
                if !line.trim().is_empty() {
                    *lock_or_recover(&tail) = Some(line);
                }
            }
        });
    }

    match wait_for_ipc(&pipe_path, &mut child).await {
        Ok(stream) => {
            session_loop(stream, child, rx, shared.clone(), initial_volume).await;
        }
        Err(e) => {
            let _ = child.kill().await;
            let detail = lock_or_recover(&stderr_tail)
                .clone()
                .map(|s| format!(" · {s}"))
                .unwrap_or_default();
            let mut st = lock_or_recover(&shared);
            st.connected = false;
            st.idle = true;
            st.error = Some(format!("No se pudo conectar al IPC de mpv: {e}{detail}"));
        }
    }

    #[cfg(unix)]
    let _ = std::fs::remove_file(&pipe_path);
}

#[cfg(windows)]
async fn wait_for_ipc(
    pipe: &str,
    child: &mut Child,
) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    loop {
        match tokio::net::windows::named_pipe::ClientOptions::new().open(pipe) {
            Ok(client) => return Ok(client),
            Err(e) => {
                if let Ok(Some(status)) = child.try_wait() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::BrokenPipe,
                        format!("mpv terminó antes de abrir el IPC ({status})"),
                    ));
                }
                if tokio::time::Instant::now() >= deadline {
                    return Err(e);
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }
}

#[cfg(unix)]
async fn wait_for_ipc(pipe: &str, child: &mut Child) -> std::io::Result<tokio::net::UnixStream> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    loop {
        match tokio::net::UnixStream::connect(pipe).await {
            Ok(stream) => return Ok(stream),
            Err(e) => {
                if let Ok(Some(status)) = child.try_wait() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::BrokenPipe,
                        format!("mpv terminó antes de abrir el IPC ({status})"),
                    ));
                }
                if tokio::time::Instant::now() >= deadline {
                    return Err(e);
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }
}

async fn write_json_line<W: AsyncWrite + Unpin>(writer: &mut W, line: &str) -> std::io::Result<()> {
    writer.write_all(line.as_bytes()).await?;
    writer.write_all(b"\n").await?;
    writer.flush().await
}

async fn session_loop<S>(
    stream: S,
    mut child: Child,
    mut rx: UnboundedReceiver<PlayerCmd>,
    shared: SharedPlayback,
    initial_volume: f64,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (read_half, mut write_half) = tokio::io::split(stream);

    // Observadores de propiedades (ids 1..6).
    let observes: [(u32, &str); 6] = [
        (1, "time-pos"),
        (2, "duration"),
        (3, "pause"),
        (4, "eof-reached"),
        (5, "idle-active"),
        (6, "volume"),
    ];
    for (id, prop) in observes {
        let line = json!({ "command": ["observe_property", id, prop] }).to_string();
        if write_json_line(&mut write_half, &line).await.is_err() {
            return;
        }
    }
    let vol_line = json!({ "command": ["set_property", "volume", initial_volume] }).to_string();
    let _ = write_json_line(&mut write_half, &vol_line).await;
    {
        let mut st = lock_or_recover(&shared);
        st.connected = true;
        st.volume = initial_volume;
        st.error = None;
    }

    let writer = tokio::spawn(async move {
        let mut quit_after_loop = true;
        while let Some(cmd) = rx.recv().await {
            match cmd {
                PlayerCmd::Load { path } => {
                    let load = json!({ "command": ["loadfile", path, "replace"] }).to_string();
                    if write_json_line(&mut write_half, &load).await.is_err() {
                        break;
                    }
                    let unpause = json!({ "command": ["set_property", "pause", false] }).to_string();
                    if write_json_line(&mut write_half, &unpause).await.is_err() {
                        break;
                    }
                }
                PlayerCmd::SetPause(paused) => {
                    let line = json!({ "command": ["set_property", "pause", paused] }).to_string();
                    if write_json_line(&mut write_half, &line).await.is_err() {
                        break;
                    }
                }
                PlayerCmd::Seek(pos) => {
                    let line = json!({ "command": ["seek", pos, "absolute+exact"] }).to_string();
                    if write_json_line(&mut write_half, &line).await.is_err() {
                        break;
                    }
                }
                PlayerCmd::SetVolume(v) => {
                    let line = json!({ "command": ["set_property", "volume", v] }).to_string();
                    if write_json_line(&mut write_half, &line).await.is_err() {
                        break;
                    }
                }
                PlayerCmd::Stop => {
                    let line = json!({ "command": ["stop"] }).to_string();
                    if write_json_line(&mut write_half, &line).await.is_err() {
                        break;
                    }
                }
                PlayerCmd::Quit => {
                    quit_after_loop = true;
                    break;
                }
            }
        }
        if quit_after_loop {
            let _ = write_json_line(&mut write_half, r#"{"command":["quit"]}"#).await;
        }
    });

    let mut reader = BufReader::new(read_half);
    let mut line = String::new();
    loop {
        tokio::select! {
            res = reader.read_line(&mut line) => {
                match res {
                    Ok(0) => break,
                    Ok(_) => {
                        handle_ipc_line(&line, &shared);
                        line.clear();
                    }
                    Err(_) => break,
                }
            }
            _ = child.wait() => break,
        }
    }

    writer.abort();
    let mut st = lock_or_recover(&shared);
    st.connected = false;
    st.idle = true;
    if st.error.is_none() {
        st.error = Some("La sesión de mpv terminó inesperadamente.".to_string());
    }
}

fn handle_ipc_line(line: &str, shared: &SharedPlayback) {
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return;
    };
    if value.get("event").and_then(Value::as_str) != Some("property-change") {
        return;
    }
    let name = value.get("name").and_then(Value::as_str).unwrap_or("");
    let data = value.get("data");
    let mut st = lock_or_recover(shared);
    match name {
        "time-pos" => {
            if let Some(t) = data.and_then(Value::as_f64) {
                st.position = t.max(0.0);
            }
        }
        "duration" => {
            if let Some(d) = data.and_then(Value::as_f64) {
                if d > 0.0 {
                    st.duration = d;
                }
            }
        }
        "pause" => {
            if let Some(b) = data.and_then(Value::as_bool) {
                st.paused = b;
            }
        }
        "eof-reached" => {
            if let Some(b) = data.and_then(Value::as_bool) {
                st.eof = b;
            }
        }
        "idle-active" => {
            if let Some(b) = data.and_then(Value::as_bool) {
                st.idle = b;
            }
        }
        "volume" => {
            if let Some(v) = data.and_then(Value::as_f64) {
                st.volume = v;
            }
        }
        _ => {}
    }
}

// Evita warnings de imports no usados en plataformas sin Unix (AsyncReadExt se usa en UnixStream).
#[allow(dead_code)]
fn _assert_traits() {
    fn assert_read<T: AsyncRead + Unpin>() {}
    assert_read::<tokio::io::Empty>();
    let _ = AsyncReadExt::read(&mut tokio::io::empty(), &mut []);
}
