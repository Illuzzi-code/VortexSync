//! Detección y gestión controlada de herramientas externas (yt-dlp, ffmpeg, ffprobe, mpv).
//!
//! Todas las invocaciones se hacen con `Command::new(programa).args([...])`, nunca a través
//! de un shell, para evitar inyección de comandos.

use crate::config::AppPaths;
use crate::events::{AppEvent, EventSink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Nombre del ejecutable según la plataforma.
pub fn exe_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

/// Comando std oculto (sin consola en Windows).
pub fn hidden_command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.stdin(Stdio::null());
    cmd
}

/// Comando tokio oculto (sin consola en Windows).
pub fn tokio_command(program: &Path) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(program);
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.stdin(Stdio::null());
    cmd
}

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_file())
}

fn find_in_path(tool: &str) -> Option<PathBuf> {
    let exe = exe_name(tool);
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(&exe);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        if !tool.ends_with(".exe") {
            let alt = dir.join(format!("{tool}.cmd"));
            if alt.is_file() {
                return Some(alt);
            }
        }
    }
    None
}

fn detect_one(tool: &str, env_var: &str, bin_dir: &Path) -> Option<PathBuf> {
    if let Some(p) = env_path(env_var) {
        return Some(p);
    }
    let local = bin_dir.join(exe_name(tool));
    if local.is_file() {
        return Some(local);
    }
    find_in_path(tool)
}

#[derive(Clone, Debug, Default)]
pub struct ToolSet {
    pub yt_dlp: Option<PathBuf>,
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
    pub mpv: Option<PathBuf>,
}

impl ToolSet {
    pub fn detect(paths: &AppPaths) -> Self {
        let yt_dlp = detect_one("yt-dlp", "VORTEXSYNC_YTDLP", &paths.bin_dir);
        let ffmpeg = detect_one("ffmpeg", "VORTEXSYNC_FFMPEG", &paths.bin_dir);
        let mut ffprobe = env_path("VORTEXSYNC_FFPROBE");
        if ffprobe.is_none() {
            let local = paths.bin_dir.join(exe_name("ffprobe"));
            if local.is_file() {
                ffprobe = Some(local);
            } else if let Some(adjacent) = ffmpeg.as_ref().and_then(|f| f.parent()).map(|d| d.join(exe_name("ffprobe"))) {
                if adjacent.is_file() {
                    ffprobe = Some(adjacent);
                }
            }
        }
        if ffprobe.is_none() {
            ffprobe = find_in_path("ffprobe");
        }
        let mpv = detect_one("mpv", "VORTEXSYNC_MPV", &paths.bin_dir);
        Self {
            yt_dlp,
            ffmpeg,
            ffprobe,
            mpv,
        }
    }

    pub fn refresh(&mut self, paths: &AppPaths) {
        *self = Self::detect(paths);
    }

    /// (nombre, presente, ruta legible)
    pub fn status(&self) -> Vec<(&'static str, bool, String)> {
        let show = |p: &Option<PathBuf>| {
            p.as_ref()
                .map(|x| x.display().to_string())
                .unwrap_or_else(|| "no detectado".to_string())
        };
        vec![
            ("yt-dlp", self.yt_dlp.is_some(), show(&self.yt_dlp)),
            ("ffmpeg", self.ffmpeg.is_some(), show(&self.ffmpeg)),
            ("mpv", self.mpv.is_some(), show(&self.mpv)),
        ]
    }

    pub fn present_count(&self) -> usize {
        [
            self.yt_dlp.is_some(),
            self.ffmpeg.is_some(),
            self.mpv.is_some(),
        ]
        .into_iter()
        .filter(|b| *b)
        .count()
    }

    pub fn can_download(&self) -> bool {
        self.yt_dlp.is_some() && self.ffmpeg.is_some()
    }

    pub fn can_play(&self) -> bool {
        self.mpv.is_some()
    }
}

/// Descarga el binario oficial de yt-dlp en `<datos>/bin/` (gestión local controlada, sólo
/// se ejecuta cuando el usuario pulsa el botón en Ajustes).
pub fn install_ytdlp_local(rt: &tokio::runtime::Handle, paths: AppPaths, sink: EventSink) {
    rt.spawn(async move {
        let result = download_ytdlp(&paths).await;
        sink.emit(AppEvent::ToolInstallFinished {
            tool: "yt-dlp",
            result,
        });
    });
}

async fn download_ytdlp(paths: &AppPaths) -> Result<PathBuf, String> {
    let asset = if cfg!(target_os = "windows") {
        "yt-dlp.exe"
    } else if cfg!(target_os = "macos") {
        "yt-dlp_macos"
    } else if cfg!(target_arch = "aarch64") {
        "yt-dlp_linux_aarch64"
    } else {
        "yt-dlp_linux"
    };
    let url = format!("https://github.com/yt-dlp/yt-dlp/releases/latest/download/{asset}");
    let client = reqwest::Client::builder()
        .user_agent(concat!("VortexSync/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(180))
        .build()
        .map_err(|e| format!("cliente HTTP: {e}"))?;
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("descargando yt-dlp: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("GitHub respondió HTTP {}", resp.status().as_u16()));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("leyendo binario yt-dlp: {e}"))?;
    if bytes.len() < 100_000 {
        return Err("el binario descargado es demasiado pequeño o inválido".to_string());
    }
    std::fs::create_dir_all(&paths.bin_dir).map_err(|e| format!("creando {}: {e}", paths.bin_dir.display()))?;
    let final_path = paths.bin_dir.join(exe_name("yt-dlp"));
    let tmp_path = paths.bin_dir.join(format!("yt-dlp.download-{}", std::process::id()));
    std::fs::write(&tmp_path, &bytes).map_err(|e| format!("escribiendo yt-dlp: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o755));
    }
    std::fs::rename(&tmp_path, &final_path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        format!("instalando yt-dlp en {}: {e}", final_path.display())
    })?;
    Ok(final_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_name_has_platform_extension() {
        let n = exe_name("mpv");
        if cfg!(windows) {
            assert_eq!(n, "mpv.exe");
        } else {
            assert_eq!(n, "mpv");
        }
    }
}
