//! Búsqueda en YouTube (yt-dlp) y miniaturas de los resultados.
//!
//! La búsqueda se ejecuta con `yt-dlp --flat-playlist --dump-json ytsearchN:<consulta>` en un
//! proceso hijo sin consola; cada línea JSON se convierte en un `YoutubeResult`. Las miniaturas
//! se descargan con `reqwest`, se decodifican con `image`, se guardan en caché
//! (`cache/thumbs/yt-<id>.jpg`) y se envían a la UI como RGBA listo para subir a textura.

use crate::config::AppPaths;
use crate::events::{AppEvent, EventSink};
use crate::media::tools::tokio_command;
use crate::util::stable_hash;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

/// Número de resultados que se piden a YouTube en cada búsqueda.
pub const SEARCH_LIMIT: usize = 8;

const SEARCH_TIMEOUT: Duration = Duration::from_secs(45);
const MAX_THUMB_BYTES: usize = 8 * 1024 * 1024;
const THUMB_MAX_WIDTH: u32 = 640;

/// Resultado de una búsqueda en YouTube (datos de `yt-dlp --flat-playlist --dump-json`).
#[derive(Clone, Debug, PartialEq)]
pub struct YoutubeResult {
    pub id: String,
    pub title: String,
    pub uploader: String,
    pub duration_secs: Option<f64>,
    pub view_count: Option<u64>,
    pub url: String,
    pub thumbnail_url: String,
    pub is_live: bool,
}

/// Imagen de miniatura ya decodificada (RGBA8 sin premultiplicar), lista para egui.
#[derive(Clone, Debug)]
pub struct ThumbImage {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// Los identificadores de vídeo de YouTube son 11 caracteres `[A-Za-z0-9_-]`; esto descarta
/// listas de reproducción, canales u otros elementos que no se pueden descargar como vídeo.
fn is_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn parse_optional_u64(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::Number(n) => n.as_u64().or_else(|| {
            n.as_f64()
                .filter(|f| f.is_finite() && *f >= 0.0)
                .map(|f| f.round() as u64)
        }),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

/// Elige la miniatura más adecuada (la más cercana a 480 px de ancho) o la de por defecto.
fn pick_thumbnail_url(id: &str, thumbs: Option<&Value>) -> String {
    let mut best: Option<(i64, String)> = None;
    if let Some(items) = thumbs.and_then(Value::as_array) {
        for item in items {
            let Some(url) = item.get("url").and_then(Value::as_str).map(str::trim) else {
                continue;
            };
            if !(url.starts_with("https://") || url.starts_with("http://")) {
                continue;
            }
            let width = item.get("width").and_then(Value::as_i64).unwrap_or(0);
            let score = if width > 0 { (width - 480).abs() } else { 900 };
            if best.as_ref().map(|(s, _)| score < *s).unwrap_or(true) {
                best = Some((score, url.to_string()));
            }
        }
    }
    match best {
        Some((_, url)) => url,
        None => format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg"),
    }
}

/// Convierte una entrada JSON de `yt-dlp` en un resultado; devuelve `None` si no es un vídeo.
pub fn parse_entry(value: &Value) -> Option<YoutubeResult> {
    let id = value.get("id").and_then(Value::as_str)?.trim();
    if !is_video_id(id) {
        return None;
    }
    let title = value
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or(id)
        .to_string();
    let uploader = ["uploader", "channel", "creator"]
        .iter()
        .find_map(|key| {
            value
                .get(*key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("")
        .to_string();
    let duration_secs = value
        .get("duration")
        .and_then(Value::as_f64)
        .or_else(|| {
            value
                .get("duration")
                .and_then(Value::as_str)
                .and_then(|s| s.trim().parse::<f64>().ok())
        })
        .filter(|d| d.is_finite() && *d > 0.0);
    let view_count = parse_optional_u64(value.get("view_count"));
    let live_status = value
        .get("live_status")
        .and_then(Value::as_str)
        .unwrap_or("");
    let is_live = matches!(live_status, "is_live" | "is_upcoming" | "post_live")
        || value
            .get("is_live")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    let thumbnail_url = pick_thumbnail_url(id, value.get("thumbnails"));
    Some(YoutubeResult {
        id: id.to_string(),
        title,
        uploader,
        duration_secs,
        view_count,
        url: format!("https://www.youtube.com/watch?v={id}"),
        thumbnail_url,
        is_live,
    })
}

/// Parsea la salida de `yt-dlp --flat-playlist --dump-json` (un objeto JSON por línea).
pub fn parse_search_output(stdout: &str) -> Vec<YoutubeResult> {
    let mut out: Vec<YoutubeResult> = Vec::new();
    for line in stdout.lines() {
        let line = line.trim();
        if line.is_empty() || !line.starts_with('{') {
            continue;
        }
        if let Ok(value) = serde_json::from_str::<Value>(line) {
            if let Some(result) = parse_entry(&value) {
                if out.iter().any(|r| r.id == result.id) {
                    continue;
                }
                out.push(result);
            }
        }
    }
    out
}

fn tail_of_stderr(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let start = lines.len().saturating_sub(3);
    let joined = lines[start..].join(" · ");
    crate::util::ellipsize(&joined, 360)
}

/// Ejecuta la búsqueda real con `yt-dlp` (sin shell) y devuelve los resultados ya parseados.
pub async fn run_search(
    yt_dlp: &Path,
    query: &str,
    limit: usize,
) -> Result<Vec<YoutubeResult>, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("Escribe qué quieres buscar en YouTube.".to_string());
    }
    let limit = limit.clamp(1, 20);
    let spec = format!("ytsearch{limit}:{query}");
    let mut cmd = tokio_command(yt_dlp);
    cmd.arg("--no-config")
        .arg("--flat-playlist")
        .arg("--dump-json")
        .arg("--no-warnings")
        .arg("--no-colors")
        .arg("--socket-timeout")
        .arg("15")
        .arg("--")
        .arg(&spec)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let child = cmd
        .spawn()
        .map_err(|e| format!("No se pudo iniciar yt-dlp: {e}"))?;
    let output = match tokio::time::timeout(SEARCH_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(e)) => return Err(format!("Error esperando a yt-dlp: {e}")),
        Err(_) => {
            return Err("La búsqueda en YouTube tardó demasiado (tiempo agotado).".to_string());
        }
    };
    if !output.status.success() {
        let tail = tail_of_stderr(&output.stderr);
        return Err(if tail.is_empty() {
            format!("yt-dlp terminó con {}", output.status)
        } else {
            format!("No se pudo buscar en YouTube: {tail}")
        });
    }
    Ok(parse_search_output(&String::from_utf8_lossy(&output.stdout)))
}

/// Lanza una búsqueda en segundo plano; emite `AppEvent::YoutubeSearchFinished`.
/// El `AbortHandle` devuelto permite cancelar la búsqueda anterior (mata el proceso hijo).
pub fn spawn_search(
    rt: &tokio::runtime::Handle,
    yt_dlp: PathBuf,
    request_id: u64,
    query: String,
    limit: usize,
    sink: EventSink,
) -> tokio::task::AbortHandle {
    let handle = rt.spawn(async move {
        let result = run_search(&yt_dlp, &query, limit).await;
        sink.emit(AppEvent::YoutubeSearchFinished {
            request_id,
            query,
            result,
        });
    });
    handle.abort_handle()
}

// ------------------------------------------------------------------ miniaturas

/// Clave de textura/caché en memoria para la miniatura de un vídeo.
pub fn thumb_key(video_id: &str) -> String {
    format!("yt:{video_id}")
}

/// Identificador seguro para usar como nombre de archivo (solo ASCII alfanumérico, `-`, `_`).
pub fn safe_thumb_id(video_id: &str) -> String {
    let clean: String = video_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(48)
        .collect();
    if clean.is_empty() {
        format!("{:016x}", stable_hash(video_id))
    } else {
        clean
    }
}

/// Ruta de la miniatura en caché de disco para un vídeo de YouTube.
pub fn thumb_cache_path(paths: &AppPaths, video_id: &str) -> PathBuf {
    paths
        .thumbs_dir
        .join(format!("yt-{}.jpg", safe_thumb_id(video_id)))
}

fn fit_thumb(img: &image::DynamicImage, max_width: u32) -> image::DynamicImage {
    let (w, h) = (img.width(), img.height());
    if w <= max_width || w == 0 || h == 0 {
        return img.clone();
    }
    let nh = ((h as f64 * max_width as f64 / w as f64).round() as u32).max(1);
    img.resize_exact(max_width, nh, image::imageops::FilterType::Triangle)
}

fn save_thumb_cache(img: &image::DynamicImage, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("creando {}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension(format!("part-{}.jpg", std::process::id()));
    let rgb = image::DynamicImage::ImageRgb8(img.to_rgb8());
    rgb.save(&tmp)
        .map_err(|e| format!("guardando {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("renombrando {}: {e}", path.display())
    })
}

async fn download_image(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("descargando miniatura: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("la miniatura respondió HTTP {}", status.as_u16()));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("leyendo miniatura: {e}"))?;
    if bytes.is_empty() {
        return Err("miniatura vacía".to_string());
    }
    if bytes.len() > MAX_THUMB_BYTES {
        return Err("miniatura demasiado grande".to_string());
    }
    Ok(bytes.to_vec())
}

fn thumb_from_image(img: image::DynamicImage) -> ThumbImage {
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    ThumbImage {
        width: w as usize,
        height: h as usize,
        rgba: rgba.into_raw(),
    }
}

/// Decodifica una miniatura ya cacheada en disco (no vuelve a escribirla).
fn decode_cached_thumb(bytes: Vec<u8>) -> Result<ThumbImage, String> {
    let img = image::load_from_memory(&bytes).map_err(|_| "caché de miniatura inválida".to_string())?;
    Ok(thumb_from_image(fit_thumb(&img, THUMB_MAX_WIDTH)))
}

/// Decodifica una miniatura descargada y la guarda en la caché de disco.
fn decode_and_cache_thumb(bytes: Vec<u8>, cache_path: &Path) -> Result<ThumbImage, String> {
    let img = image::load_from_memory(&bytes).map_err(|_| "la imagen recibida no es válida".to_string())?;
    let img = fit_thumb(&img, THUMB_MAX_WIDTH);
    if let Err(e) = save_thumb_cache(&img, cache_path) {
        log::debug!("No se pudo guardar la miniatura en caché: {e}");
    }
    Ok(thumb_from_image(img))
}

async fn fetch_thumb(
    client: &reqwest::Client,
    cache_path: &Path,
    video_id: &str,
    url: &str,
) -> Result<ThumbImage, String> {
    // 1) Caché en disco: evita volver a descargar miniaturas ya vistas.
    if let Ok(bytes) = tokio::fs::read(cache_path).await {
        if let Ok(Ok(img)) = tokio::task::spawn_blocking(move || decode_cached_thumb(bytes)).await {
            return Ok(img);
        }
    }

    // 2) Red: se prueban la URL elegida y la miniatura por defecto como respaldo.
    let fallback = format!("https://i.ytimg.com/vi/{video_id}/mqdefault.jpg");
    let mut candidates: Vec<&str> = Vec::new();
    if url.starts_with("https://") || url.starts_with("http://") {
        candidates.push(url);
    }
    if url != fallback {
        candidates.push(&fallback);
    }
    let mut last_error = String::from("URL de miniatura inválida");
    for candidate in candidates {
        let bytes = match download_image(client, candidate).await {
            Ok(b) => b,
            Err(e) => {
                last_error = e;
                continue;
            }
        };
        let path = cache_path.to_path_buf();
        match tokio::task::spawn_blocking(move || decode_and_cache_thumb(bytes, &path)).await {
            Ok(Ok(img)) => return Ok(img),
            Ok(Err(e)) => {
                last_error = e;
            }
            Err(e) => {
                last_error = format!("decodificando miniatura: {e}");
            }
        }
    }
    Err(last_error)
}

/// Lanza en segundo plano la descarga de una miniatura; emite `AppEvent::YoutubeThumb`.
pub fn spawn_fetch_thumb(
    rt: &tokio::runtime::Handle,
    client: reqwest::Client,
    paths: AppPaths,
    video_id: String,
    url: String,
    sink: EventSink,
) {
    rt.spawn(async move {
        let key = thumb_key(&video_id);
        let cache_path = thumb_cache_path(&paths, &video_id);
        let result = fetch_thumb(&client, &cache_path, &video_id, &url).await;
        sink.emit(AppEvent::YoutubeThumb { key, result });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_flat_search_entries_and_skips_noise() {
        let good = json!({
            "_type": "url",
            "ie_key": "Youtube",
            "id": "5NV6Rdv1a3I",
            "title": "Daft Punk - Get Lucky (Official Audio)",
            "duration": 249,
            "uploader": "Daft Punk",
            "channel": "Daft Punk",
            "view_count": 890391393,
            "live_status": null,
            "url": "https://www.youtube.com/watch?v=5NV6Rdv1a3I",
            "thumbnails": [
                {"url": "https://i.ytimg.com/vi/5NV6Rdv1a3I/hq720.jpg?small", "width": 360, "height": 202},
                {"url": "https://i.ytimg.com/vi/5NV6Rdv1a3I/hq720.jpg?large", "width": 720, "height": 404}
            ]
        });
        let playlist = json!({"id": "PL1234567890abcdef", "title": "Una lista"});
        let duplicate = good.clone();
        let stdout = format!("{good}\n\nno es json\n{playlist}\n{duplicate}\n");
        let results = parse_search_output(&stdout);
        assert_eq!(results.len(), 1);
        let r = &results[0];
        assert_eq!(r.id, "5NV6Rdv1a3I");
        assert_eq!(r.title, "Daft Punk - Get Lucky (Official Audio)");
        assert_eq!(r.uploader, "Daft Punk");
        assert_eq!(r.duration_secs, Some(249.0));
        assert_eq!(r.view_count, Some(890391393));
        assert_eq!(r.url, "https://www.youtube.com/watch?v=5NV6Rdv1a3I");
        // La miniatura de 360 px está más cerca de 480 que la de 720.
        assert_eq!(
            r.thumbnail_url,
            "https://i.ytimg.com/vi/5NV6Rdv1a3I/hq720.jpg?small"
        );
        assert!(!r.is_live);
    }

    #[test]
    fn parse_entry_handles_live_channel_fallback_and_defaults() {
        let live = json!({
            "id": "rFZHOHl-L8A",
            "title": "",
            "channel": "Lofi Girl",
            "live_status": "is_live",
            "duration": null,
            "view_count": null
        });
        let r = parse_entry(&live).expect("entrada válida");
        assert_eq!(r.title, "rFZHOHl-L8A");
        assert_eq!(r.uploader, "Lofi Girl");
        assert_eq!(r.duration_secs, None);
        assert_eq!(r.view_count, None);
        assert!(r.is_live);
        assert_eq!(r.url, "https://www.youtube.com/watch?v=rFZHOHl-L8A");
        assert_eq!(
            r.thumbnail_url,
            "https://i.ytimg.com/vi/rFZHOHl-L8A/mqdefault.jpg"
        );

        let string_duration = json!({
            "id": "BaW_jenozKc",
            "title": "YouTube test video",
            "duration": "19.5",
            "view_count": "12345",
            "is_live": true
        });
        let r = parse_entry(&string_duration).expect("entrada válida");
        assert_eq!(r.duration_secs, Some(19.5));
        assert_eq!(r.view_count, Some(12345));
        assert!(r.is_live);
        assert_eq!(r.uploader, "");

        assert!(parse_entry(&json!({"title": "sin id"})).is_none());
        assert!(parse_entry(&json!({"id": "PL1234567890abcdef"})).is_none());
    }

    #[test]
    fn thumb_ids_and_keys_are_safe() {
        assert_eq!(thumb_key("jNQXAC9IVRw"), "yt:jNQXAC9IVRw");
        assert_eq!(safe_thumb_id("jNQXAC9IVRw"), "jNQXAC9IVRw");
        assert_eq!(safe_thumb_id("../../x y"), "xy");
        assert_eq!(safe_thumb_id("..."), format!("{:016x}", stable_hash("...")));
    }
}
