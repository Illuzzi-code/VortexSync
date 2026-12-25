//! Pipeline de video: `ffmpeg` decodifica frames RGBA a baja resolución y un hilo propio
//! los entrega con backpressure guiado por el reloj de mpv (sin buffering infinito).

use crate::media::tools::hidden_command;
use crate::util::lock_or_recover;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Frame {
    pub pts_secs: f64,
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

struct Shared {
    target_ms: AtomicU64,
    paused: AtomicBool,
    stop: AtomicBool,
    finished: AtomicBool,
    latest: Mutex<Option<Frame>>,
    child: Mutex<Option<Child>>,
}

pub struct VideoSession {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

impl VideoSession {
    /// Arranca una sesión de decodificación desde `start_secs`.
    pub fn start(
        ffmpeg: &Path,
        media: &Path,
        start_secs: f64,
        width: u32,
        height: u32,
        fps: u32,
        paused: bool,
    ) -> Result<Self, String> {
        let w = (width.max(64) / 2) * 2;
        let h = (height.max(36) / 2) * 2;
        let fps = fps.clamp(5, 60);
        let start = if start_secs.is_finite() {
            start_secs.max(0.0)
        } else {
            0.0
        };

        let vf = format!(
            "scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=black,format=rgba"
        );
        let mut cmd = hidden_command(ffmpeg);
        cmd.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-ss",
            &format!("{start:.3}"),
            "-i",
        ])
        .arg(media)
        .args([
            "-an",
            "-sn",
            "-dn",
            "-vf",
            &vf,
            "-r",
            &fps.to_string(),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("no se pudo iniciar ffmpeg: {e}"))?;
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            return Err("ffmpeg no expuso stdout".to_string());
        };

        let shared = Arc::new(Shared {
            target_ms: AtomicU64::new((start * 1000.0) as u64),
            paused: AtomicBool::new(paused),
            stop: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            latest: Mutex::new(None),
            child: Mutex::new(Some(child)),
        });

        let thread_shared = shared.clone();
        let name = format!("vortex-video-{w}x{h}");
        let thread = std::thread::Builder::new()
            .name(name)
            .spawn(move || {
                decode_loop(stdout, thread_shared.clone(), start, w, h, fps);
                let mut slot = lock_or_recover(&thread_shared.child);
                if let Some(mut c) = slot.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                thread_shared.finished.store(true, Ordering::Relaxed);
            })
            .map_err(|e| format!("no se pudo crear el hilo de video: {e}"))?;

        Ok(Self {
            shared,
            thread: Some(thread),
            width: w,
            height: h,
            fps,
        })
    }

    /// Actualiza el reloj objetivo y el estado de pausa (lo llama la UI cada frame).
    pub fn set_clock(&self, position_secs: f64, paused: bool) {
        let ms = (position_secs.max(0.0) * 1000.0) as u64;
        self.shared.target_ms.store(ms, Ordering::Relaxed);
        self.shared.paused.store(paused, Ordering::Relaxed);
    }

    /// Retira el último frame disponible, si lo hay.
    pub fn take_latest(&self) -> Option<Frame> {
        lock_or_recover(&self.shared.latest).take()
    }

    /// `false` cuando ffmpeg terminó (EOF o error).
    pub fn is_alive(&self) -> bool {
        !self.shared.finished.load(Ordering::Relaxed)
    }
}

impl Drop for VideoSession {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        // Matar ffmpeg primero desbloquea cualquier lectura pendiente del hilo.
        {
            let mut slot = lock_or_recover(&self.shared.child);
            if let Some(child) = slot.as_mut() {
                let _ = child.kill();
            }
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

fn read_full<R: Read>(reader: &mut R, buf: &mut [u8]) -> std::io::Result<bool> {
    let mut offset = 0usize;
    while offset < buf.len() {
        match reader.read(&mut buf[offset..]) {
            Ok(0) => return Ok(false),
            Ok(n) => offset += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

fn decode_loop<R: Read>(
    mut stdout: R,
    shared: Arc<Shared>,
    start_secs: f64,
    width: u32,
    height: u32,
    fps: u32,
) {
    let frame_bytes = (width as usize) * (height as usize) * 4;
    let frame_dur = 1.0 / fps as f64;
    let mut buf = vec![0u8; frame_bytes];
    let mut index: u64 = 0;
    // Pequeño margen de anticipación para que el frame llegue a tiempo al siguiente repintado.
    let lead = 0.045_f64;

    'outer: loop {
        if shared.stop.load(Ordering::Relaxed) {
            break;
        }

        // 1) Esperar (con backpressure) hasta que el frame `index` toque mostrarse.
        loop {
            if shared.stop.load(Ordering::Relaxed) {
                break 'outer;
            }
            let target = shared.target_ms.load(Ordering::Relaxed) as f64 / 1000.0;
            let pts = start_secs + index as f64 * frame_dur;
            if pts <= target + lead {
                break;
            }
            let paused_now = shared.paused.load(Ordering::Relaxed);
            let wait_ms = if paused_now {
                10
            } else {
                (((pts - target - lead) * 1000.0).clamp(1.0, 12.0)) as u64
            };
            std::thread::sleep(Duration::from_millis(wait_ms));
        }

        // 2) Leer un frame completo del pipe.
        match read_full(&mut stdout, &mut buf) {
            Ok(true) => {}
            Ok(false) => break,
            Err(_) => break,
        }
        let pts = start_secs + index as f64 * frame_dur;
        index += 1;

        let target = shared.target_ms.load(Ordering::Relaxed) as f64 / 1000.0;
        let paused_now = shared.paused.load(Ordering::Relaxed);

        // 3) Descartar frames atrasados (p. ej. tras un tirón) sin entregarlos.
        if !paused_now && pts + 0.20 < target {
            continue;
        }
        // Mientras está en pausa sólo entregamos el frame que corresponde al objetivo.
        if paused_now && pts > target + 0.12 && index > 1 {
            continue;
        }

        let frame = Frame {
            pts_secs: pts,
            width: width as usize,
            height: height as usize,
            rgba: buf.clone(),
        };
        *lock_or_recover(&shared.latest) = Some(frame);
    }
}
