//! Barra superior: marca, estado de herramientas externas, perfil activo y accesos rápidos.

use crate::app::VortexApp;
use crate::ui::theme::*;
use crate::ui::widgets::*;
use eframe::egui::{
    self, Align2, Context, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2,
};

pub fn show(app: &mut VortexApp, ctx: &Context, ui: &mut Ui) {
    let rect = ui.max_rect();
    let p = ui.painter().clone();
    p.hline(rect.x_range(), rect.bottom() - 1.0, Stroke::new(2.0_f32, LINE));

    // ---------------------------------------------------------------- logo + marca
    let x0 = rect.left() + 14.0;
    let logo_rect = Rect::from_min_size(Pos2::new(x0, rect.center().y - 15.0), Vec2::new(40.0, 30.0));
    if shadows_enabled() {
        p.rect_filled(logo_rect.translate(Vec2::new(3.0, 3.0)), CR0, CORAL);
    }
    p.rect_filled(logo_rect, CR0, LIME);
    p.rect_stroke(logo_rect, CR0, Stroke::new(2.0_f32, BLACK), StrokeKind::Inside);
    draw_text(
        &p,
        logo_rect,
        "V//S",
        display(15.0),
        BLACK,
        Align2::CENTER_CENTER,
    );

    let title_x = logo_rect.right() + 10.0;
    let y_mid = rect.center().y;
    let w_vortex = measure_display(&p, "VORTEX", 21.0);
    p.text(
        Pos2::new(title_x, y_mid),
        Align2::LEFT_CENTER,
        "VORTEX",
        display(21.0),
        TEXT,
    );
    let sync_x = title_x + w_vortex + 1.0;
    let w_sync = measure_display(&p, "SYNC", 21.0);
    p.text(
        Pos2::new(sync_x, y_mid),
        Align2::LEFT_CENTER,
        "SYNC",
        display(21.0),
        LIME,
    );

    // ---------------------------------------------------------------- botones derecha
    let mut action: Option<TopAction> = None;
    let btn_h = 32.0;
    let btn_y = rect.center().y - btn_h / 2.0;
    let mut right = rect.right() - 14.0;

    let w_mini = btn_label_width(ui, "MINI", 12.5);
    let mini_rect = Rect::from_min_size(Pos2::new(right - w_mini, btn_y), Vec2::new(w_mini, btn_h));
    right -= w_mini + 8.0;
    if btn_at(ui, mini_rect, "MINI", BtnKind::Secondary, true, false, 12.5).clicked() {
        action = Some(TopAction::Mini);
    }

    let w_set = btn_label_width(ui, "AJUSTES", 12.5);
    let set_rect = Rect::from_min_size(Pos2::new(right - w_set, btn_y), Vec2::new(w_set, btn_h));
    right -= w_set + 8.0;
    if btn_at(ui, set_rect, "AJUSTES", BtnKind::Secondary, true, app.settings_open, 12.5).clicked()
    {
        action = Some(TopAction::Settings);
    }

    let profile_label = format!("PERFIL {}", app.config.profile.label());
    let w_prof = btn_label_width(ui, &profile_label, 12.5);
    let prof_rect =
        Rect::from_min_size(Pos2::new(right - w_prof, btn_y), Vec2::new(w_prof, btn_h));
    right -= w_prof + 16.0;
    if btn_at(
        ui,
        prof_rect,
        &profile_label,
        BtnKind::Cyan,
        true,
        false,
        12.5,
    )
    .on_hover_text("Clic para ciclar el perfil de rendimiento (Ultra Low / Balanced / Brutal GPU)")
    .clicked()
    {
        action = Some(TopAction::CycleProfile);
    }

    // ---------------------------------------------------------------- chips de herramientas
    let tools_info: [(&str, bool, &str); 3] = [
        ("YT-DLP", app.tools.yt_dlp.is_some(), "yt-dlp"),
        ("FFMPEG", app.tools.ffmpeg.is_some(), "ffmpeg"),
        ("MPV", app.tools.mpv.is_some(), "mpv"),
    ];
    let chip_font = mono(10.5);
    let mut chip_rects: Vec<(Rect, &str, bool, &str)> = Vec::new();
    let mut chip_right = right - 6.0;
    for (label, ok, full) in tools_info.iter().rev() {
        let text_w = p.layout_no_wrap((*label).to_string(), chip_font.clone(), TEXT).size().x;
        let w = 8.0 + 7.0 + 6.0 + text_w + 8.0;
        let r = Rect::from_min_size(Pos2::new(chip_right - w, rect.center().y - 12.0), Vec2::new(w, 24.0));
        chip_rects.push((r, *label, *ok, *full));
        chip_right -= w + 6.0;
    }
    chip_rects.reverse();
    let mut open_settings = false;
    for (r, label, ok, full) in &chip_rects {
        let accent = if *ok { LIME } else { CORAL };
        p.rect_filled(*r, CR0, PANEL_HI);
        p.rect_stroke(*r, CR0, Stroke::new(1.0_f32, accent), StrokeKind::Inside);
        p.circle_filled(Pos2::new(r.left() + 11.0, r.center().y), 3.5, accent);
        p.text(
            Pos2::new(r.left() + 19.0, r.center().y),
            Align2::LEFT_CENTER,
            *label,
            chip_font.clone(),
            if *ok { TEXT } else { CORAL },
        );
        let resp = ui
            .interact(*r, ui.make_persistent_id(("vx_tool_chip", *label)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!(
                "{full}: {} · clic para abrir Ajustes",
                if *ok { "detectado" } else { "no detectado" }
            ));
        if resp.clicked() {
            open_settings = true;
        }
    }

    // ---------------------------------------------------------------- tagline (si cabe)
    let left_limit = sync_x + w_sync + 18.0;
    if let Some((first_chip, _, _, _)) = chip_rects.first() {
        let avail = first_chip.left() - 14.0 - left_limit;
        if avail > 150.0 {
            let tag = "REPRODUCTOR LOCAL · YOUTUBE · LETRAS SINCRONIZADAS";
            let tag_rect = Rect::from_min_max(
                Pos2::new(left_limit, rect.top() + 8.0),
                Pos2::new(left_limit + avail, rect.bottom() - 8.0),
            );
            draw_text(&p, tag_rect, tag, mono(10.5), DIM, Align2::LEFT_CENTER);
        }
    }

    match action {
        Some(TopAction::Mini) => app.set_mini_mode(true, ctx),
        Some(TopAction::Settings) => app.settings_open = !app.settings_open,
        Some(TopAction::CycleProfile) => {
            let next = app.config.profile.next();
            app.set_profile(next, ctx);
        }
        None => {}
    }
    if open_settings {
        app.settings_open = true;
    }
}

enum TopAction {
    Mini,
    Settings,
    CycleProfile,
}
