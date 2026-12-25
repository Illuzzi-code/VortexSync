//! Pruebas de humo con las herramientas reales instaladas (`yt-dlp`, `ffmpeg`, `ffprobe`, `mpv`).
//!
//! Están marcadas `#[ignore]` porque dependen del entorno local (herramientas instaladas,
//! dispositivo de audio) y la descarga además requiere Internet.
//!
//! Ejecutar con:
//! `cargo test --test tools_smoke -- --ignored --nocapture --test-threads=1`

use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use vortexsync::config::AppPaths;
use vortexsync::downloads::DownloadManager;
use vortexsync::events::{AppEvent, EventSink};
use vortexsync::media::mpv::Player;
use vortexsync::media::tools::ToolSet;
use vortexsync::media::video::VideoSession;
use vortexsync::model::QualityPreset;
use vortexsync::youtube;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vortexsync-smoke-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("crear directorio temporal");
    dir
}

fn run_tool(cmd: &mut Command) -> String {
    let label = format!("{cmd:?}");
    let out = cmd.output().expect("ejecutar herramienta externa");
    assert!(
        out.status.success(),
        "el comando falló ({label}): {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
#[ignore = "requiere yt-dlp, ffmpeg, ffprobe y mpv instalados"]
fn tools_detected_in_default_data_dir() {
    let paths = AppPaths::discover().expect("rutas de la aplicación");
    let tools = ToolSet::detect(&paths);
    println!("datos:      {}", paths.base.display());
    println!("biblioteca: {}", paths.default_library_dir.display());
    for (name, ok, path) in tools.status() {
        println!("  {name:<7} {} => {path}", if ok { "OK   " } else { "FALTA" });
        assert!(ok, "{name} no detectado por ToolSet::detect");
    }
    assert!(tools.can_download(), "faltan yt-dlp o ffmpeg");
    assert!(tools.can_play(), "falta mpv");
    assert!(tools.ffprobe.is_some(), "falta ffprobe");
}

#[test]
#[ignore = "requiere ffmpeg y mpv instalados y un dispositivo de audio"]
fn mpv_playback_and_ipc_end_to_end() {
    let paths = AppPaths::discover().expect("rutas");
    let tools = ToolSet::detect(&paths);
    let ffmpeg = tools.ffmpeg.clone().expect("ffmpeg detectado");
    let mpv = tools.mpv.clone().expect("mpv detectado");
    let dir = temp_dir("mpv");
    let tone = dir.join("tono.mp3");

    // Tono de 8 s codificado con el ffmpeg instalado (valida también el encoder mp3).
    run_tool(
        Command::new(&ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=8",
                "-c:a",
                "libmp3lame",
                "-b:a",
                "128k",
            ])
            .arg(&tone),
    );
    assert!(tone.is_file(), "no se generó el mp3 de prueba");

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .expect("runtime tokio");
    let mut player = Player::new(Some(mpv), rt.handle().clone(), 55);
    player.load(&tone).expect("cargar pista en mpv");

    // 1) Conexión IPC y avance real de la posición.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut snap = player.snapshot();
    while Instant::now() < deadline {
        snap = player.snapshot();
        if let Some(err) = &snap.error {
            panic!("mpv informó un error: {err}");
        }
        if snap.connected && snap.position >= 0.8 && snap.is_playing() {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    println!("reproduciendo: {snap:?}");
    assert!(snap.connected, "mpv no conectó por IPC: {snap:?}");
    assert!(snap.is_playing(), "no está reproduciendo: {snap:?}");
    assert!(snap.position >= 0.8, "la posición no avanza: {snap:?}");
    assert!(
        (snap.duration - 8.0).abs() < 1.5,
        "duración inesperada: {snap:?}"
    );
    assert!((snap.volume - 55.0).abs() < 0.01, "volumen inesperado: {snap:?}");

    // 2) Seek absoluto.
    player.seek(5.0);
    std::thread::sleep(Duration::from_millis(900));
    let after_seek = player.snapshot();
    println!("tras seek(5.0): {after_seek:?}");
    assert!(
        after_seek.position >= 5.3 && after_seek.position < 7.2,
        "seek inesperado: {after_seek:?}"
    );

    // 3) Pausa y reanudación.
    player.set_paused(true);
    std::thread::sleep(Duration::from_millis(450));
    let p1 = player.snapshot();
    std::thread::sleep(Duration::from_millis(600));
    let p2 = player.snapshot();
    println!("en pausa: {p1:?} -> {p2:?}");
    assert!(p2.paused, "no quedó en pausa: {p2:?}");
    assert!(
        (p1.position - p2.position).abs() < 0.08,
        "la posición cambió durante la pausa: {p1:?} -> {p2:?}"
    );
    player.set_paused(false);
    std::thread::sleep(Duration::from_millis(400));
    let resumed = player.snapshot();
    assert!(!resumed.paused, "no se reanudó: {resumed:?}");

    // 4) Volumen.
    player.set_volume(30);
    std::thread::sleep(Duration::from_millis(350));
    let vol = player.snapshot();
    println!("volumen ajustado: {vol:?}");
    assert!((vol.volume - 30.0).abs() < 0.01, "volumen no aplicado: {vol:?}");

    // 5) EOF (keep-open): saltar cerca del final y esperar eof-reached.
    player.seek(7.4);
    let deadline = Instant::now() + Duration::from_secs(6);
    let mut end_snap = player.snapshot();
    while Instant::now() < deadline {
        end_snap = player.snapshot();
        if end_snap.eof {
            break;
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    println!("fin de pista: {end_snap:?}");
    assert!(end_snap.eof, "no se detectó eof-reached: {end_snap:?}");

    player.stop();
    drop(player);
    std::thread::sleep(Duration::from_millis(250));
    let _ = std::fs::remove_dir_all(&dir);
    drop(rt);
}

#[test]
#[ignore = "requiere ffmpeg instalado"]
fn ffmpeg_video_pipeline_delivers_paced_frames() {
    let paths = AppPaths::discover().expect("rutas");
    let tools = ToolSet::detect(&paths);
    let ffmpeg = tools.ffmpeg.clone().expect("ffmpeg detectado");
    let dir = temp_dir("video");
    let clip = dir.join("clip.mp4");

    run_tool(
        Command::new(&ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=320x180:rate=24:duration=4",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=330:duration=4",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-shortest",
            ])
            .arg(&clip),
    );
    assert!(clip.is_file(), "no se generó el mp4 de prueba");

    // ffprobe también debe reconocer el archivo.
    let ffprobe = tools.ffprobe.clone().expect("ffprobe detectado");
    let probed = run_tool(
        Command::new(&ffprobe)
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height",
                "-of",
                "csv=p=0",
            ])
            .arg(&clip),
    );
    println!("ffprobe: {}", probed.trim());
    assert!(probed.contains("320") && probed.contains("180"), "ffprobe inesperado: {probed}");

    let session =
        VideoSession::start(&ffmpeg, &clip, 0.0, 320, 180, 24, false).expect("iniciar sesión de video");
    assert_eq!((session.width, session.height, session.fps), (320, 180, 24));

    // Reloj en 0.5 s: ffmpeg debe entregar frames con pts cercano a ese instante.
    session.set_clock(0.5, false);
    let deadline = Instant::now() + Duration::from_secs(6);
    let mut got = None;
    while Instant::now() < deadline {
        if let Some(frame) = session.take_latest() {
            if frame.pts_secs >= 0.40 {
                got = Some(frame);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    let frame = got.expect("no llegó ningún frame de video");
    println!(
        "frame recibido: {}x{} pts={:.3}s bytes={}",
        frame.width,
        frame.height,
        frame.pts_secs,
        frame.rgba.len()
    );
    assert_eq!(frame.width, 320);
    assert_eq!(frame.height, 180);
    assert_eq!(frame.rgba.len(), 320 * 180 * 4);
    assert!(frame.pts_secs >= 0.40 && frame.pts_secs < 1.2, "pts fuera de rango: {}", frame.pts_secs);
    // Debe haber píxeles opacos (alpha 255) y variedad de color (testsrc no es plano).
    assert!(frame.rgba.chunks_exact(4).all(|px| px[3] == 255), "alpha inesperado");
    let first = &frame.rgba[0..4];
    assert!(
        frame.rgba.chunks_exact(4).any(|px| px != first),
        "el frame es plano"
    );

    // Avanzar el reloj otros 0.5 s y comprobar que sigue entregando frames.
    session.set_clock(1.0, false);
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut advanced = None;
    while Instant::now() < deadline {
        if let Some(frame) = session.take_latest() {
            if frame.pts_secs >= 0.9 {
                advanced = Some(frame);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    let adv = advanced.expect("no llegó el frame tras avanzar el reloj");
    println!("frame avanzado: pts={:.3}s", adv.pts_secs);
    assert!(adv.pts_secs >= 0.90 && adv.pts_secs < 1.8, "pts inesperado: {}", adv.pts_secs);

    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "requiere yt-dlp, ffmpeg y acceso a Internet (YouTube)"]
fn youtube_download_pipeline_end_to_end() {
    let paths = AppPaths::discover().expect("rutas");
    let tools = ToolSet::detect(&paths);
    assert!(tools.can_download(), "faltan yt-dlp o ffmpeg");
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .expect("runtime tokio");
    let (tx, rx) = mpsc::channel::<AppEvent>();
    let sink = EventSink::new(&eframe::egui::Context::default(), tx);
    let lib_dir = temp_dir("ytdlp-library");
    let manager = DownloadManager::new(
        rt.handle().clone(),
        paths,
        tools,
        lib_dir.clone(),
        sink,
        1,
    );

    // Vídeo público corto y clásico («Me at the zoo», 19 s).
    let target = "https://www.youtube.com/watch?v=jNQXAC9IVRw";
    let job_id = manager
        .enqueue(target, QualityPreset::AudioMp3, false)
        .expect("encolar descarga");
    println!("descarga encolada: job {job_id} -> {target}");

    let deadline = Instant::now() + Duration::from_secs(180);
    let mut last_progress = 0.0f32;
    let result = loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            panic!("tiempo agotado esperando la descarga; último progreso: {last_progress:.2}");
        }
        match rx.recv_timeout(remaining.min(Duration::from_secs(5))) {
            Ok(AppEvent::DownloadUpdated) => {
                let snap = manager.snapshot();
                if let Some(job) = snap.iter().find(|j| j.id == job_id) {
                    if (job.progress - last_progress).abs() >= 0.2 || job.progress >= 1.0 {
                        last_progress = job.progress;
                        println!(
                            "  estado={:?} progreso={:.0}% intentos={} bytes={}",
                            job.status,
                            job.progress * 100.0,
                            job.attempts,
                            job.downloaded_bytes
                        );
                    }
                }
            }
            Ok(AppEvent::DownloadCompleted {
                job_id: done_id,
                title,
                outcome,
                ..
            }) if done_id == job_id => break (title, outcome),
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => panic!("canal de eventos cerrado"),
        }
    };

    let (title, outcome) = result;
    let outcome = outcome.unwrap_or_else(|e| panic!("la descarga falló: {e}"));
    println!("título:    {title}");
    println!("archivo:   {}", outcome.path.display());
    println!("tamaño:    {} bytes", outcome.total_bytes);
    println!("youtube:   {:?}", outcome.youtube_id);
    println!("miniatura: {:?}", outcome.thumbnail);

    assert!(outcome.path.is_file(), "el archivo descargado no existe");
    let ext = outcome
        .path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    assert_eq!(ext, "mp3", "extensión inesperada: {ext}");
    let size = std::fs::metadata(&outcome.path).expect("metadatos").len();
    assert!(size > 10_000, "archivo demasiado pequeño: {size} bytes");
    assert!(!title.trim().is_empty(), "título vacío");
    assert!(outcome.duration_ms > 5_000, "duración inesperada: {} ms", outcome.duration_ms);
    assert!(outcome.youtube_id.as_deref() == Some("jNQXAC9IVRw"));
    if let Some(thumb) = &outcome.thumbnail {
        assert!(thumb.is_file(), "miniatura inexistente: {}", thumb.display());
    }

    let _ = std::fs::remove_dir_all(&lib_dir);
    drop(rt);
}

#[test]
#[ignore = "requiere yt-dlp y acceso a Internet (YouTube)"]
fn youtube_search_and_thumbnail_pipeline_end_to_end() {
    let paths = AppPaths::discover().expect("rutas");
    let tools = ToolSet::detect(&paths);
    let yt_dlp = tools.yt_dlp.clone().expect("yt-dlp detectado");
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .expect("runtime tokio");
    let (tx, rx) = mpsc::channel::<AppEvent>();
    let sink = EventSink::new(&eframe::egui::Context::default(), tx);

    // 1) Búsqueda real en YouTube con yt-dlp (salida plana línea a línea).
    let results = rt
        .block_on(youtube::run_search(&yt_dlp, "daft punk get lucky", 5))
        .expect("búsqueda en YouTube");
    println!("resultados: {}", results.len());
    for (i, r) in results.iter().enumerate() {
        println!(
            "  [{}] id={} dur={:?} vistas={:?} live={} canal={}",
            i + 1,
            r.id,
            r.duration_secs,
            r.view_count,
            r.is_live,
            r.uploader
        );
        println!("      {} · miniatura: {}", r.title, r.thumbnail_url);
    }
    assert!(!results.is_empty(), "la búsqueda no devolvió resultados");
    for r in &results {
        assert_eq!(r.id.len(), 11, "id de vídeo inesperado: {}", r.id);
        assert!(!r.title.trim().is_empty(), "título vacío");
        assert!(r.url.contains(&r.id), "URL inesperada: {}", r.url);
        assert!(r.thumbnail_url.starts_with("https://"), "miniatura inválida: {}", r.thumbnail_url);
    }

    // 2) Descarga real de la miniatura del primer resultado y caché en disco.
    let dir = temp_dir("yt-search");
    let tmp_paths = AppPaths {
        base: dir.clone(),
        config_file: dir.join("config.json"),
        db_file: dir.join("library.db"),
        covers_dir: dir.join("covers"),
        thumbs_dir: dir.join("thumbs"),
        bin_dir: dir.join("bin"),
        tmp_dir: dir.join("tmp"),
        default_library_dir: dir.join("library"),
    };
    tmp_paths.ensure_dirs().expect("carpetas temporales");
    let client = reqwest::Client::builder()
        .user_agent("VortexSync/test")
        .timeout(Duration::from_secs(20))
        .build()
        .expect("cliente http");
    let first = results.first().expect("al menos un resultado").clone();
    let key = youtube::thumb_key(&first.id);
    youtube::spawn_fetch_thumb(
        rt.handle(),
        client.clone(),
        tmp_paths.clone(),
        first.id.clone(),
        first.thumbnail_url.clone(),
        sink.clone(),
    );
    let wait_thumb = |label: &str| -> vortexsync::youtube::ThumbImage {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(!remaining.is_zero(), "tiempo agotado esperando la miniatura ({label})");
            match rx.recv_timeout(remaining.min(Duration::from_secs(5))) {
                Ok(AppEvent::YoutubeThumb { key: k, result }) if k == key => {
                    return result.unwrap_or_else(|e| panic!("miniatura ({label}) falló: {e}"));
                }
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => panic!("canal de eventos cerrado"),
            }
        }
    };
    let image = wait_thumb("red");
    println!(
        "miniatura: {}x{} ({} bytes RGBA)",
        image.width,
        image.height,
        image.rgba.len()
    );
    assert!(image.width >= 100 && image.height >= 60, "miniatura demasiado pequeña");
    assert!(image.width <= 640, "la miniatura no se redimensionó: {}", image.width);
    assert_eq!(image.rgba.len(), image.width * image.height * 4);

    let cache = youtube::thumb_cache_path(&tmp_paths, &first.id);
    assert!(cache.is_file(), "la miniatura no se guardó en caché: {}", cache.display());
    assert!(std::fs::metadata(&cache).expect("metadatos").len() > 1_000);

    // 3) Una segunda petición debe salir de la caché en disco aunque la URL sea inválida.
    youtube::spawn_fetch_thumb(
        rt.handle(),
        client,
        tmp_paths.clone(),
        first.id.clone(),
        "https://invalid.local/no-existe.jpg".to_string(),
        sink,
    );
    let cached = wait_thumb("caché");
    assert_eq!((cached.width, cached.height), (image.width, image.height));

    let _ = std::fs::remove_dir_all(&dir);
    drop(rt);
}
