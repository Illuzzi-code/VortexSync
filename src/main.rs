//! VortexSync — punto de entrada: rutas, configuración, runtime tokio y ventana eframe
//! (glow con render por hardware y reintento automático en modo software).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use std::sync::Arc;
use vortexsync::app::VortexApp;
use vortexsync::config::{AppConfig, AppPaths, PerformanceProfile};

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let paths = match AppPaths::discover() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("VortexSync: no se pudieron preparar las rutas de datos: {e:#}");
            std::process::exit(1);
        }
    };

    let mut config = AppConfig::load(&paths);
    if let Ok(raw) = std::env::var("VORTEXSYNC_PROFILE") {
        if let Some(profile) = PerformanceProfile::parse_loose(&raw) {
            config.profile = profile;
        } else {
            log::warn!(
                "VORTEXSYNC_PROFILE='{raw}' no es válido (ultra | balanced | brutal); se usa {}",
                config.profile.label()
            );
        }
    }
    if let Some(dir) = std::env::var_os("VORTEXSYNC_LIBRARY_DIR") {
        if !dir.is_empty() {
            config.library_dir = std::path::PathBuf::from(dir);
            config.sanitize(&paths);
        }
    }

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(config.profile.async_workers().max(1))
        .thread_name("vortex-worker")
        .build()
    {
        Ok(rt) => Arc::new(rt),
        Err(e) => {
            eprintln!("VortexSync: no se pudo iniciar el runtime asíncrono: {e}");
            std::process::exit(1);
        }
    };
    let rt_handle = runtime.handle().clone();

    log::info!(
        "VortexSync {} · perfil {} · datos en {}",
        env!("CARGO_PKG_VERSION"),
        config.profile.label(),
        paths.base.display()
    );

    // Primer intento: render por hardware (glow). Si falla al crear la ventana/contexto,
    // reintentamos con render por software (HardwareAcceleration::Off).
    let mut result = run_with(
        config.clone(),
        paths.clone(),
        rt_handle.clone(),
        runtime.clone(),
        eframe::HardwareAcceleration::Preferred,
    );
    if result.is_err() {
        log::warn!("El render por hardware (glow) falló; reintentando en modo software…");
        result = run_with(
            config,
            paths,
            rt_handle,
            runtime,
            eframe::HardwareAcceleration::Off,
        );
    }

    if let Err(e) = result {
        eprintln!("VortexSync: error fatal al iniciar la interfaz: {e}");
        std::process::exit(1);
    }
}

fn run_with(
    config: AppConfig,
    paths: AppPaths,
    rt: tokio::runtime::Handle,
    runtime: Arc<tokio::runtime::Runtime>,
    hardware_acceleration: eframe::HardwareAcceleration,
) -> Result<(), eframe::Error> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("VortexSync")
            .with_app_id("vortexsync")
            .with_inner_size([1400.0, 880.0])
            .with_min_inner_size([980.0, 620.0])
            .with_icon(app_icon()),
        renderer: eframe::Renderer::Glow,
        hardware_acceleration,
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "VortexSync",
        options,
        Box::new(move |cc| {
            let app = VortexApp::new(cc, paths, config, rt, runtime)
                .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
            Ok(Box::new(app))
        }),
    )
}

/// Icono procedural 64×64: marco lima, fondo oscuro, una «V» bicolor y subrayado coral.
fn app_icon() -> egui::IconData {
    const N: usize = 64;
    let mut rgba = vec![0u8; N * N * 4];
    let put = |buf: &mut Vec<u8>, x: i32, y: i32, c: [u8; 4]| {
        if x >= 0 && y >= 0 && (x as usize) < N && (y as usize) < N {
            let i = (y as usize * N + x as usize) * 4;
            buf[i..i + 4].copy_from_slice(&c);
        }
    };
    let black = [0x05, 0x05, 0x07, 0xFF];
    let lime = [0xD7, 0xFF, 0x3F, 0xFF];
    let coral = [0xFF, 0x4D, 0x3D, 0xFF];
    let panel = [0x13, 0x13, 0x18, 0xFF];

    for y in 0..N as i32 {
        for x in 0..N as i32 {
            let edge = x < 3 || y < 3 || x >= N as i32 - 3 || y >= N as i32 - 3;
            let inner = x < 7 || y < 7 || x >= N as i32 - 7 || y >= N as i32 - 7;
            let c = if edge {
                lime
            } else if inner {
                black
            } else {
                panel
            };
            put(&mut rgba, x, y, c);
        }
    }

    // «V» gruesa con la base en coral.
    for y in 15..=44 {
        let t = (y - 15) as f32 / 29.0;
        let lx = (14.0 + t * 16.0).round() as i32;
        let rx = (50.0 - t * 16.0).round() as i32;
        let c = if y >= 38 { coral } else { lime };
        for dx in -3..=3 {
            for dy in -1..=1 {
                put(&mut rgba, lx + dx, y + dy, c);
                put(&mut rgba, rx + dx, y + dy, c);
            }
        }
    }
    // Subrayado coral.
    for x in 20..44 {
        put(&mut rgba, x, 50, coral);
        put(&mut rgba, x, 51, coral);
    }

    egui::IconData {
        rgba,
        width: N as u32,
        height: N as u32,
    }
}
