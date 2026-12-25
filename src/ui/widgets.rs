//! Widgets y helpers de pintura propios (estilo neo-brutalista, sin dependencias externas).

use crate::ui::theme::*;
use eframe::egui::epaint::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Galley, Margin, Painter, Pos2, Rect,
    Response, RichText, Sense, Stroke, StrokeKind, TextureId, Ui, Vec2,
};
use std::sync::Arc;

// ------------------------------------------------------------------ superficies

pub fn paint_panel(p: &Painter, rect: Rect, fill: Color32, border: Option<Stroke>) {
    p.rect_filled(rect, CR0, fill);
    if let Some(stroke) = border {
        p.rect_stroke(rect, CR0, stroke, StrokeKind::Inside);
    }
}

/// Tarjeta con borde definido y sombra dura opcional (offset en px).
pub fn paint_card(p: &Painter, rect: Rect, fill: Color32, border: Stroke, shadow: Option<Color32>) {
    if let Some(color) = shadow {
        if shadows_enabled() {
            p.rect_filled(rect.translate(Vec2::new(4.0, 4.0)), CR0, color);
        }
    }
    p.rect_filled(rect, CR0, fill);
    p.rect_stroke(rect, CR0, border, StrokeKind::Inside);
}

/// Reserva una fila de altura fija a todo el ancho disponible y devuelve su rect.
pub fn row_rect(ui: &mut Ui, height: f32) -> Rect {
    let w = ui.available_width();
    let (_, rect) = ui.allocate_space(Vec2::new(w, height));
    rect
}

/// Etiqueta de texto en flujo normal (ocupa exactamente el tamaño del texto).
pub fn label(ui: &mut Ui, text: &str, font: FontId, color: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, color);
    let size = galley.size();
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().galley(rect.min, galley, color);
    response
}

/// Etiqueta con ancho flexible que se ajusta al espacio restante (con elipsis).
pub fn fill_label(ui: &mut Ui, text: &str, font: FontId, color: Color32, height: f32) -> Rect {
    let w = ui.available_width().max(0.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height), Sense::hover());
    draw_text(ui.painter(), rect, text, font, color, Align2::LEFT_CENTER);
    rect
}

/// Separador horizontal de 1px que ocupa el ancho disponible.
pub fn separator(ui: &mut Ui, color: Color32) -> Rect {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, CR0, color);
    rect
}

// ------------------------------------------------------------------ texto

pub fn galley_elided(p: &Painter, text: &str, font: FontId, color: Color32, max_width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    job.wrap = TextWrapping {
        max_width: max_width.max(1.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    job.append(
        text,
        0.0,
        TextFormat {
            font_id: font,
            color,
            ..Default::default()
        },
    );
    p.layout_job(job)
}

pub fn galley_wrapped(p: &Painter, text: &str, font: FontId, color: Color32, max_width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    job.wrap = TextWrapping {
        max_width: max_width.max(1.0),
        max_rows: usize::MAX,
        break_anywhere: false,
        overflow_character: None,
    };
    job.append(
        text,
        0.0,
        TextFormat {
            font_id: font,
            color,
            ..Default::default()
        },
    );
    p.layout_job(job)
}

/// Como `galley_wrapped`, pero limitado a `max_rows` líneas con elipsis al final.
pub fn galley_wrapped_rows(
    p: &Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
    max_rows: usize,
) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    job.wrap = TextWrapping {
        max_width: max_width.max(1.0),
        max_rows: max_rows.max(1),
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    job.append(
        text,
        0.0,
        TextFormat {
            font_id: font,
            color,
            ..Default::default()
        },
    );
    p.layout_job(job)
}

/// Dibuja una línea de texto con elipsis dentro de `rect`, alineada con `align`.
pub fn draw_text(
    p: &Painter,
    rect: Rect,
    text: &str,
    font: FontId,
    color: Color32,
    align: Align2,
) -> Rect {
    let galley = galley_elided(p, text, font, color, rect.width());
    let target = align.align_size_within_rect(galley.size(), rect);
    p.galley(target.min, galley, color);
    target
}

/// Dibuja texto envuelto dentro de `rect` (ancho máximo = rect.width()).
/// Devuelve el rect ocupado por el texto.
pub fn draw_wrapped(
    p: &Painter,
    rect: Rect,
    text: &str,
    font: FontId,
    color: Color32,
    align: Align2,
) -> Rect {
    let galley = galley_wrapped(p, text, font, color, rect.width());
    let target = align.align_size_within_rect(galley.size(), rect);
    p.galley(target.min, galley, color);
    target
}

/// Alto que ocuparía un texto envuelto al ancho dado.
pub fn wrapped_height(p: &Painter, text: &str, font: FontId, color: Color32, max_width: f32) -> f32 {
    galley_wrapped(p, text, font, color, max_width).size().y
}

pub fn draw_badge(p: &Painter, pos: Pos2, text: &str, fg: Color32, bg: Color32, font_size: f32) -> Rect {
    if text.is_empty() {
        return Rect::from_min_size(pos, Vec2::ZERO);
    }
    let galley = p.layout_no_wrap(text.to_string(), display(font_size), fg);
    let size = Vec2::new(galley.size().x + 10.0, galley.size().y + 5.0);
    let rect = Rect::from_min_size(pos, size);
    p.rect_filled(rect, CR0, bg);
    p.galley(pos + Vec2::new(5.0, 2.5), galley, fg);
    rect
}

pub fn draw_progress(p: &Painter, rect: Rect, fraction: f32, fill: Color32, bg: Color32, border: Option<Stroke>) {
    let f = if fraction.is_finite() { fraction.clamp(0.0, 1.0) } else { 0.0 };
    p.rect_filled(rect, CR0, bg);
    if f > 0.0 {
        let w = (rect.width() * f).max(1.0);
        let bar = Rect::from_min_size(rect.min, Vec2::new(w, rect.height()));
        p.rect_filled(bar, CR0, fill);
    }
    if let Some(stroke) = border {
        p.rect_stroke(rect, CR0, stroke, StrokeKind::Inside);
    }
}

// ------------------------------------------------------------------ botones

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BtnKind {
    Primary,
    Secondary,
    Ghost,
    Danger,
    Cyan,
}

const BTN_H: f32 = 32.0;
const BTN_FONT: f32 = 12.5;

pub fn btn_label_width(ui: &Ui, label: &str, font_size: f32) -> f32 {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), display(font_size), TEXT);
    galley.size().x + 26.0
}

/// Botón en flujo normal (ocupa espacio en el layout actual).
pub fn btn(ui: &mut Ui, label: &str, kind: BtnKind, enabled: bool) -> Response {
    btn_with(ui, label, kind, enabled, false, BTN_H, BTN_FONT)
}

/// Botón con estado `selected` (se pinta como primario si está seleccionado).
pub fn btn_selected(ui: &mut Ui, label: &str, kind: BtnKind, enabled: bool, selected: bool) -> Response {
    btn_with(ui, label, kind, enabled, selected, BTN_H, BTN_FONT)
}

pub fn btn_with(
    ui: &mut Ui,
    label: &str,
    kind: BtnKind,
    enabled: bool,
    selected: bool,
    height: f32,
    font_size: f32,
) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), display(font_size), TEXT);
    let width = (galley.size().x + 26.0).max(height);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), sense);
    let response = response.on_hover_cursor(if enabled { CursorIcon::PointingHand } else { CursorIcon::Default });
    paint_button(
        ui.painter(),
        rect,
        label,
        kind,
        enabled,
        selected,
        response.hovered(),
        response.is_pointer_button_down_on(),
        font_size,
    );
    response
}

/// Botón en un rectángulo absoluto (para layouts manuales / overlays).
pub fn btn_at(
    ui: &mut Ui,
    rect: Rect,
    label: &str,
    kind: BtnKind,
    enabled: bool,
    selected: bool,
    font_size: f32,
) -> Response {
    let id = ui.make_persistent_id(("vx_btn_at", label, rect.min.x.to_bits(), rect.min.y.to_bits()));
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, id, sense);
    let response = response.on_hover_cursor(if enabled { CursorIcon::PointingHand } else { CursorIcon::Default });
    paint_button(
        ui.painter(),
        rect,
        label,
        kind,
        enabled,
        selected,
        response.hovered(),
        response.is_pointer_button_down_on(),
        font_size,
    );
    response
}

#[allow(clippy::too_many_arguments)]
fn paint_button(
    p: &Painter,
    rect: Rect,
    label: &str,
    kind: BtnKind,
    enabled: bool,
    selected: bool,
    hovered: bool,
    pressed: bool,
    font_size: f32,
) {
    let fill;
    let fg;
    let border;
    let mut shadow: Option<Color32> = None;

    if !enabled {
        fill = PANEL;
        fg = DIM;
        border = Stroke::new(1.0_f32, LINE_DIM);
    } else if kind == BtnKind::Primary || (selected && matches!(kind, BtnKind::Secondary | BtnKind::Ghost)) {
        fill = if hovered { LIME_HOVER } else { LIME };
        fg = BLACK;
        border = Stroke::new(2.0_f32, BLACK);
        shadow = Some(CORAL);
    } else {
        match kind {
            BtnKind::Secondary => {
                fill = if hovered { PANEL_HOVER } else { PANEL_HI };
                fg = if hovered { LIME } else { TEXT };
                border = Stroke::new(2.0_f32, if hovered { LIME } else { LINE });
            }
            BtnKind::Ghost => {
                fill = if hovered { PANEL_HI } else { PANEL };
                fg = if hovered { LIME } else { MUTED };
                border = Stroke::new(1.0_f32, if hovered { LIME } else { LINE_DIM });
            }
            BtnKind::Danger => {
                fill = if hovered { CORAL_HOVER } else { CORAL };
                fg = BLACK;
                border = Stroke::new(2.0_f32, BLACK);
                shadow = Some(LINE_DIM);
            }
            BtnKind::Cyan => {
                fill = CYAN;
                fg = BLACK;
                border = Stroke::new(2.0_f32, BLACK);
                shadow = Some(LINE_DIM);
            }
            BtnKind::Primary => {
                fill = if hovered { LIME_HOVER } else { LIME };
                fg = BLACK;
                border = Stroke::new(2.0_f32, BLACK);
            }
        }
    }
    let offset = if pressed { 1.0 } else { 3.0 };
    if let Some(color) = shadow {
        if !pressed && shadows_enabled() {
            p.rect_filled(rect.translate(Vec2::new(offset, offset)), CR0, color);
        }
    }
    p.rect_filled(rect, CR0, fill);
    p.rect_stroke(rect, CR0, border, StrokeKind::Inside);
    let shift = if pressed { Vec2::new(1.0, 1.0) } else { Vec2::ZERO };
    draw_text(
        p,
        rect.translate(shift),
        label,
        display(font_size),
        fg,
        Align2::CENTER_CENTER,
    );
}

// ------------------------------------------------------------------ sliders

/// Slider horizontal mínimo, sin decoración de egui. Devuelve `Some(valor)` (0..=1)
/// cuando el usuario lo mueve en este frame.
pub fn slider_h(ui: &mut Ui, rect: Rect, value: f32, color: Color32) -> Option<f32> {
    let id = ui.make_persistent_id(("vx_slider", rect.min.x.to_bits(), rect.min.y.to_bits()));
    let resp = ui
        .interact(rect.expand2(Vec2::new(4.0, 6.0)), id, Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::PointingHand);
    let v = if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let p = ui.painter();
    let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), 5.0));
    p.rect_filled(track, CR0, BG_DEEP);
    p.rect_stroke(track, CR0, Stroke::new(1.0_f32, LINE_DIM), StrokeKind::Inside);
    let fx = track.left() + track.width() * v;
    if v > 0.0 {
        let fill = Rect::from_min_max(
            track.min,
            Pos2::new(fx.max(track.left() + 1.0), track.max.y),
        );
        p.rect_filled(fill, CR0, color);
    }
    let knob = Rect::from_center_size(Pos2::new(fx, track.center().y), Vec2::new(8.0, 16.0));
    if shadows_enabled() {
        p.rect_filled(knob.translate(Vec2::new(2.0, 2.0)), CR0, CORAL);
    }
    p.rect_filled(knob, CR0, LINE);
    p.rect_stroke(knob, CR0, Stroke::new(1.5_f32, BLACK), StrokeKind::Inside);

    if resp.is_pointer_button_down_on() || resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let nv = ((pos.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0);
            if (nv - v).abs() > 0.0005 || resp.clicked() {
                return Some(nv);
            }
        }
    }
    None
}

// ------------------------------------------------------------------ inputs de texto

pub fn text_input(ui: &mut Ui, width: f32, state: &mut String, hint: &str, height: f32, font_size: f32) -> Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    text_input_at(ui, rect, state, hint, font_size)
}

pub fn text_input_at(ui: &mut Ui, rect: Rect, state: &mut String, hint: &str, font_size: f32) -> Response {
    let focused = ui.memory(|m| m.has_focus(ui.make_persistent_id(("vx_input", rect.min.x.to_bits(), rect.min.y.to_bits()))));
    let p = ui.painter();
    p.rect_filled(rect, CR0, BG_DEEP);
    p.rect_stroke(rect, CR0, Stroke::new(1.5_f32, LINE_DIM), StrokeKind::Inside);
    let _ = focused;

    let inner = rect.shrink2(Vec2::new(9.0, 5.0));
    let response = ui.put(
        inner,
        egui::TextEdit::singleline(state)
            .frame(false)
            .desired_width(inner.width())
            .hint_text(RichText::new(hint).color(DIM).font(body(font_size)))
            .font(body(font_size))
            .text_color(TEXT)
            .margin(Margin::same(0))
            .vertical_align(egui::Align::Center),
    );
    if response.has_focus() {
        ui.painter()
            .rect_stroke(rect, CR0, Stroke::new(2.0_f32, LIME), StrokeKind::Inside);
    } else if response.hovered() {
        ui.painter()
            .rect_stroke(rect, CR0, Stroke::new(1.5_f32, LINE), StrokeKind::Inside);
    }
    response
}

// ------------------------------------------------------------------ imágenes

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImgFit {
    /// Rellena el rectángulo recortando el excedente (ideal para miniaturas cuadradas).
    Cover,
    /// Encaja toda la imagen dentro del rectángulo sin recortar.
    Contain,
}

pub fn draw_image(p: &Painter, rect: Rect, tex: TextureId, tex_size: [usize; 2], fit: ImgFit) {
    let tw = tex_size[0].max(1) as f32;
    let th = tex_size[1].max(1) as f32;
    let full_uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
    match fit {
        ImgFit::Cover => {
            let target_aspect = (rect.width() / rect.height().max(1.0)).max(0.01);
            let img_aspect = tw / th;
            let uv = if img_aspect > target_aspect {
                let frac = (target_aspect / img_aspect).clamp(0.01, 1.0);
                let u0 = (1.0 - frac) * 0.5;
                Rect::from_min_max(Pos2::new(u0, 0.0), Pos2::new(u0 + frac, 1.0))
            } else {
                let frac = (img_aspect / target_aspect).clamp(0.01, 1.0);
                let v0 = (1.0 - frac) * 0.5;
                Rect::from_min_max(Pos2::new(0.0, v0), Pos2::new(1.0, v0 + frac))
            };
            p.image(tex, rect, uv, Color32::WHITE);
        }
        ImgFit::Contain => {
            let target_aspect = (rect.width() / rect.height().max(1.0)).max(0.01);
            let img_aspect = tw / th;
            let fit_rect = if img_aspect > target_aspect {
                Rect::from_center_size(rect.center(), Vec2::new(rect.width(), rect.width() / img_aspect))
            } else {
                Rect::from_center_size(rect.center(), Vec2::new(rect.height() * img_aspect, rect.height()))
            };
            p.image(tex, fit_rect, full_uv, Color32::WHITE);
        }
    }
}

/// Mide el ancho de un texto en la fuente display (para layouts manuales).
pub fn measure_display(p: &Painter, text: &str, size: f32) -> f32 {
    p.layout_no_wrap(text.to_string(), display(size), TEXT).size().x
}

pub fn measure_body(p: &Painter, text: &str, size: f32) -> f32 {
    p.layout_no_wrap(text.to_string(), body(size), TEXT).size().x
}

/// Crea una `CornerRadius` nula reutilizable.
pub fn zero_radius() -> CornerRadius {
    CornerRadius::same(0)
}
