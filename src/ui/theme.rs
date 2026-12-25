//! Tema visual neo-brutalista oscuro de VortexSync: paleta, tipografías y estilos base.

use crate::config::PerformanceProfile;
use eframe::egui::{
    self, Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke,
    TextStyle,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Sombras duras activas (se desactivan en el perfil Ultra Low).
pub static HARD_SHADOWS: AtomicBool = AtomicBool::new(true);

pub fn set_shadows_enabled(enabled: bool) {
    HARD_SHADOWS.store(enabled, Ordering::Relaxed);
}

pub fn shadows_enabled() -> bool {
    HARD_SHADOWS.load(Ordering::Relaxed)
}

pub const BG: Color32 = Color32::from_rgb(0x0B, 0x0B, 0x0F);
pub const BG_DEEP: Color32 = Color32::from_rgb(0x07, 0x07, 0x0A);
pub const PANEL: Color32 = Color32::from_rgb(0x13, 0x13, 0x18);
pub const PANEL_HI: Color32 = Color32::from_rgb(0x1B, 0x1B, 0x23);
pub const PANEL_HOVER: Color32 = Color32::from_rgb(0x25, 0x25, 0x30);
pub const STAGE_BG: Color32 = Color32::from_rgb(0x0E, 0x0E, 0x13);
pub const LINE: Color32 = Color32::from_rgb(0xF4, 0xF1, 0xE8);
pub const TEXT: Color32 = Color32::from_rgb(0xF4, 0xF1, 0xE8);
pub const MUTED: Color32 = Color32::from_rgb(0x9A, 0x98, 0xA6);
pub const DIM: Color32 = Color32::from_rgb(0x5E, 0x5C, 0x6B);
pub const LINE_DIM: Color32 = Color32::from_rgb(0x3A, 0x3A, 0x46);
pub const GRID: Color32 = Color32::from_rgb(0x17, 0x17, 0x1F);

pub const LIME: Color32 = Color32::from_rgb(0xD7, 0xFF, 0x3F);
pub const LIME_HOVER: Color32 = Color32::from_rgb(0xE6, 0xFF, 0x80);
pub const CORAL: Color32 = Color32::from_rgb(0xFF, 0x4D, 0x3D);
pub const CORAL_HOVER: Color32 = Color32::from_rgb(0xFF, 0x77, 0x6A);
pub const CYAN: Color32 = Color32::from_rgb(0x45, 0xE0, 0xFF);
pub const MAGENTA: Color32 = Color32::from_rgb(0xFF, 0x6B, 0xD6);
pub const BLACK: Color32 = Color32::from_rgb(0x05, 0x05, 0x07);

pub const CR0: CornerRadius = CornerRadius::same(0);
pub const CR2: CornerRadius = CornerRadius::same(2);

pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(Arc::from("display")))
}

pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

fn display_font_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if cfg!(windows) {
        let windir = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let fonts = windir.join("Fonts");
        for name in ["impact.ttf", "bahnschrift.ttf", "arialbd.ttf", "segoeuib.ttf"] {
            out.push(fonts.join(name));
        }
    } else if cfg!(target_os = "macos") {
        for p in [
            "/System/Library/Fonts/Supplemental/Impact.ttf",
            "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
            "/Library/Fonts/Arial Bold.ttf",
            "/System/Library/Fonts/Helvetica.ttc",
        ] {
            out.push(PathBuf::from(p));
        }
    } else {
        for p in [
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation2/LiberationSans-Bold.ttf",
            "/usr/share/fonts/ubuntu/Ubuntu-B.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
        ] {
            out.push(PathBuf::from(p));
        }
    }
    out
}

/// Aplica los ajustes de estilo dependientes del perfil (sombras duras y animaciones).
pub fn apply_profile(ctx: &Context, profile: PerformanceProfile) {
    set_shadows_enabled(profile.hard_shadows());
    ctx.all_styles_mut(|style| {
        style.animation_time = if profile.animations() { 0.07 } else { 0.0 };
    });
}

/// Marco estándar de los diálogos modales.
pub fn modal_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(2.0_f32, LINE))
        .corner_radius(CR0)
        .inner_margin(egui::Margin::same(20))
}

/// Registra las fuentes (tipografía display del sistema con fallback) y aplica el estilo oscuro.
pub fn install(ctx: &Context, profile: PerformanceProfile) {
    let mut fonts = FontDefinitions::default();
    let mut display_chain: Vec<String> = Vec::new();
    for candidate in display_font_candidates() {
        if let Ok(bytes) = std::fs::read(&candidate) {
            if bytes.len() > 1024 {
                fonts.font_data.insert(
                    "vx_display".to_owned(),
                    Arc::new(FontData::from_owned(bytes)),
                );
                display_chain.push("vx_display".to_owned());
                log::info!("Fuente display cargada: {}", candidate.display());
                break;
            }
        }
    }
    let proportional = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    display_chain.extend(proportional);
    fonts
        .families
        .insert(FontFamily::Name(Arc::from("display")), display_chain);
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|style| {
        style.text_styles.insert(TextStyle::Body, body(14.5));
        style.text_styles.insert(TextStyle::Button, display(13.0));
        style.text_styles.insert(TextStyle::Small, body(11.5));
        style.text_styles.insert(TextStyle::Heading, display(24.0));
        style.text_styles.insert(TextStyle::Monospace, mono(13.0));
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(10.0, 6.0);
        style.animation_time = if profile.animations() { 0.07 } else { 0.0 };

        let mut v = egui::Visuals::dark();
        v.panel_fill = BG;
        v.window_fill = PANEL;
        v.window_stroke = Stroke::new(2.0_f32, LINE);
        v.extreme_bg_color = BG_DEEP;
        v.faint_bg_color = PANEL_HI;
        v.code_bg_color = BG_DEEP;
        v.hyperlink_color = CYAN;
        v.warn_fg_color = LIME;
        v.error_fg_color = CORAL;
        v.selection.bg_fill = LIME;
        v.selection.stroke = Stroke::new(1.0_f32, BLACK);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE_DIM);
        v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
        v.widgets.inactive.bg_fill = PANEL_HI;
        v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, LIME);
        v.widgets.hovered.bg_fill = PANEL_HOVER;
        v.widgets.active.fg_stroke = Stroke::new(1.0_f32, BLACK);
        v.widgets.active.bg_fill = LIME;
        style.visuals = v;
    });
}
