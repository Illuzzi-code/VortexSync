//! Mini-reproductor compacto (452×190, siempre encima): título, transporte, scrubber,
//! volumen, tiempos, repetición, marcador y botones para volver o cerrar.

use crate::app::VortexApp;
use crate::model::{PlayerAction, RepeatMode};
use crate::ui::theme::*;
use crate::ui::widgets::*;
use crate::util::fmt_time;
use eframe::egui::{
    self, Align2, Color32, Context, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2,
};

pub fn show(app: &mut VortexApp, ctx: &Context, ui: &mut Ui) {
    let rect = ui.max_rect();
    let p = ui.painter().clone();
    p.rect_filled(rect, CR0, PANEL);
    p.rect_stroke(rect, CR0, Stroke::new(2.0_f32, LINE), StrokeKind::Inside);
    p.rect_filled(
        Rect::from_min_size(
            rect.min + Vec2::new(2.0, 2.0),
            Vec2::new(4.0, (rect.height() - 4.0).max(0.0)),
        ),
        CR0,
        LIME,
    );

    let pad_l = rect.left() + 16.0;
    let pad_r = rect.right() - 10.0;
    let w = (pad_r - pad_l).max(120.0);
    let total = app.total_duration();
    let has_track = app.current_track_id.is_some();
    let pos_now = app.display_position();
    let mut action: Option<PlayerAction> = None;

    // ---------------------------------------------------------------- fila 1: pista + ABRIR
    let open_w = (measure_display(&p, "ABRIR", 11.0) + 26.0).max(64.0);
    let open_rect = Rect::from_min_size(
        Pos2::new(pad_r - open_w, rect.top() + 10.0),
        Vec2::new(open_w, 26.0),
    );
    if btn_at(ui, open_rect, "ABRIR", BtnKind::Secondary, true, false, 11.0)
        .on_hover_text("Volver a la ventana completa (M)")
        .clicked()
    {
        app.set_mini_mode(false, ctx);
    }

    let text_w = (open_rect.left() - 8.0 - pad_l).max(60.0);
    match app.current_track.as_ref() {
        Some(track) => {
            draw_text(
                &p,
                Rect::from_min_size(Pos2::new(pad_l, rect.top() + 6.0), Vec2::new(text_w, 20.0)),
                &track.title,
                display(14.0),
                TEXT,
                Align2::LEFT_CENTER,
            );
            let sub = format!("{} · {}", track.artist_display(), track.album_display());
            draw_text(
                &p,
                Rect::from_min_size(Pos2::new(pad_l, rect.top() + 25.0), Vec2::new(text_w, 15.0)),
                &sub,
                body(10.5),
                MUTED,
                Align2::LEFT_CENTER,
            );
        }
        None => {
            draw_text(
                &p,
                Rect::from_min_size(Pos2::new(pad_l, rect.top() + 6.0), Vec2::new(text_w, 20.0)),
                "VORTEXSYNC MINI",
                display(14.0),
                TEXT,
                Align2::LEFT_CENTER,
            );
            draw_text(
                &p,
                Rect::from_min_size(Pos2::new(pad_l, rect.top() + 25.0), Vec2::new(text_w, 15.0)),
                "Sin pista · pulsa PLAY para empezar",
                body(10.5),
                MUTED,
                Align2::LEFT_CENTER,
            );
        }
    }
    p.hline(pad_l..=pad_r, rect.top() + 46.0, Stroke::new(1.0_f32, LINE_DIM));

    // ---------------------------------------------------------------- fila 2: transporte + volumen
    let row2_y = rect.top() + 57.0;
    let playing_visual = app.snapshot.is_playing()
        || (!app.snapshot.paused && !app.snapshot.idle && !app.snapshot.eof && has_track);
    let play_label = if playing_visual { "PAUSA" } else { "PLAY" };

    let prev_rect = Rect::from_min_size(Pos2::new(pad_l, row2_y), Vec2::new(42.0, 32.0));
    let play_rect = Rect::from_min_size(
        Pos2::new(prev_rect.right() + 6.0, row2_y - 2.0),
        Vec2::new(104.0, 36.0),
    );
    let next_rect = Rect::from_min_size(
        Pos2::new(play_rect.right() + 6.0, row2_y),
        Vec2::new(42.0, 32.0),
    );
    if btn_at(ui, prev_rect, "|<", BtnKind::Secondary, true, false, 12.0)
        .on_hover_text("Pista anterior / reiniciar (Mayús+←)")
        .clicked()
    {
        action = Some(PlayerAction::Prev);
    }
    if btn_at(ui, play_rect, play_label, BtnKind::Primary, true, false, 13.5).clicked() {
        action = Some(PlayerAction::TogglePlay);
    }
    if btn_at(ui, next_rect, ">|", BtnKind::Secondary, true, false, 12.0)
        .on_hover_text("Pista siguiente (Mayús+→)")
        .clicked()
    {
        action = Some(PlayerAction::Next);
    }

    let plus_rect = Rect::from_min_size(
        Pos2::new(pad_r - 28.0, row2_y + 2.0),
        Vec2::new(28.0, 28.0),
    );
    let minus_rect = Rect::from_min_size(
        Pos2::new(plus_rect.left() - 4.0 - 28.0, row2_y + 2.0),
        Vec2::new(28.0, 28.0),
    );
    let vol_rect = Rect::from_min_max(
        Pos2::new(next_rect.right() + 8.0, row2_y),
        Pos2::new(minus_rect.left() - 6.0, row2_y + 32.0),
    );
    if vol_rect.width() > 28.0 {
        draw_text(
            &p,
            vol_rect,
            &format!("VOL {}", app.volume),
            mono(10.0),
            MUTED,
            Align2::CENTER_CENTER,
        );
        if btn_at(ui, minus_rect, "-", BtnKind::Ghost, true, false, 13.0)
            .on_hover_text("Bajar volumen (↓)")
            .clicked()
        {
            action = Some(PlayerAction::SetVolume(app.volume as f32 - 5.0));
        }
        if btn_at(ui, plus_rect, "+", BtnKind::Ghost, true, false, 13.0)
            .on_hover_text("Subir volumen (↑)")
            .clicked()
        {
            action = Some(PlayerAction::SetVolume(app.volume as f32 + 5.0));
        }
    }

    // ---------------------------------------------------------------- fila 3: scrubber
    let bar = Rect::from_min_size(Pos2::new(pad_l, rect.top() + 101.0), Vec2::new(w, 18.0));
    mini_scrubber(app, ctx, ui, bar, total, has_track, &p);

    // ---------------------------------------------------------------- fila 4: tiempos + estado
    let time_y = rect.top() + 123.0;
    draw_text(
        &p,
        Rect::from_min_size(Pos2::new(pad_l, time_y), Vec2::new(64.0, 18.0)),
        &fmt_time(pos_now),
        display(13.0),
        if has_track { TEXT } else { DIM },
        Align2::LEFT_CENTER,
    );
    draw_text(
        &p,
        Rect::from_min_size(Pos2::new(pad_r - 64.0, time_y), Vec2::new(64.0, 18.0)),
        &fmt_time(total),
        mono(10.5),
        MUTED,
        Align2::RIGHT_CENTER,
    );
    let (st_txt, st_col) = mini_status(app);
    draw_text(
        &p,
        Rect::from_min_size(
            Pos2::new(pad_l + 68.0, time_y),
            Vec2::new((w - 136.0).max(20.0), 18.0),
        ),
        st_txt,
        mono(9.0),
        st_col,
        Align2::CENTER_CENTER,
    );

    // ---------------------------------------------------------------- fila 5: repetición · marca · logo · cerrar
    let row5_y = (rect.bottom() - 36.0).max(time_y + 24.0);
    let rep_label = app.repeat.label();
    let rep_w = (measure_display(&p, rep_label, 10.0) + 26.0).max(74.0);
    let rep_rect = Rect::from_min_size(Pos2::new(pad_l, row5_y), Vec2::new(rep_w, 26.0));
    let mark_w = (measure_display(&p, "MARCA", 10.0) + 26.0).max(62.0);
    let mark_rect = Rect::from_min_size(
        Pos2::new(rep_rect.right() + 6.0, row5_y),
        Vec2::new(mark_w, 26.0),
    );
    let close_label = if app.mini_mode { "CERRAR" } else { "CERRAR" };
    let close_w = (measure_display(&p, close_label, 10.0) + 26.0).max(62.0);
    let close_rect = Rect::from_min_size(
        Pos2::new(pad_r - close_w, row5_y),
        Vec2::new(close_w, 26.0),
    );

    if btn_at(
        ui,
        rep_rect,
        rep_label,
        BtnKind::Secondary,
        true,
        app.repeat != RepeatMode::Off,
        10.0,
    )
    .on_hover_text("Repetición: Off → All → One")
    .clicked()
    {
        action = Some(PlayerAction::ToggleRepeat);
    }
    if btn_at(ui, mark_rect, "MARCA", BtnKind::Ghost, has_track, false, 10.0)
        .on_hover_text("Añadir marcador en la posición actual (B)")
        .clicked()
    {
        action = Some(PlayerAction::AddMarker);
    }
    if btn_at(ui, close_rect, close_label, BtnKind::Ghost, true, false, 10.0)
        .on_hover_text("Cerrar VortexSync")
        .clicked()
    {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    let gap_l = mark_rect.right() + 8.0;
    let gap_r = close_rect.left() - 8.0;
    if gap_r - gap_l > 52.0 {
        let logo_rect = Rect::from_center_size(
            Pos2::new((gap_l + gap_r) / 2.0, row5_y + 13.0),
            Vec2::new(40.0, 22.0),
        );
        if shadows_enabled() {
            p.rect_filled(logo_rect.translate(Vec2::new(2.0, 2.0)), CR0, CORAL);
        }
        p.rect_filled(logo_rect, CR0, LIME);
        p.rect_stroke(logo_rect, CR0, Stroke::new(1.5_f32, BLACK), StrokeKind::Inside);
        draw_text(&p, logo_rect, "V//S", display(10.5), BLACK, Align2::CENTER_CENTER);
    }

    if let Some(act) = action {
        app.handle_action(act, ctx);
    }
}

fn mini_status(app: &VortexApp) -> (&'static str, Color32) {
    if app.current_track_id.is_none() {
        return ("SIN PISTA", DIM);
    }
    if app.snapshot.error.is_some() && !app.snapshot.connected {
        return ("SIN MOTOR · mpv", CORAL);
    }
    if app.snapshot.eof {
        return ("FIN DE PISTA", CYAN);
    }
    if app.snapshot.idle {
        return ("DETENIDO", MUTED);
    }
    if app.snapshot.paused {
        return ("EN PAUSA", CYAN);
    }
    ("EN REPRODUCCIÓN", LIME)
}

fn mini_scrubber(
    app: &mut VortexApp,
    ctx: &Context,
    ui: &mut Ui,
    bar: Rect,
    total: f64,
    enabled: bool,
    p: &egui::Painter,
) {
    let track = Rect::from_center_size(bar.center(), Vec2::new(bar.width(), 8.0));
    p.rect_filled(track, CR0, BG_DEEP);
    p.rect_stroke(track, CR0, Stroke::new(1.0_f32, LINE_DIM), StrokeKind::Inside);

    let id = ui.make_persistent_id("vx_mini_scrubber");
    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let resp = ui
        .interact(bar, id, sense)
        .on_hover_cursor(if enabled {
            CursorIcon::PointingHand
        } else {
            CursorIcon::Default
        });

    let x_to_time = |x: f32| -> f64 {
        if total > 0.0 {
            (((x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0) as f64) * total
        } else {
            0.0
        }
    };

    if enabled && (resp.clicked() || resp.drag_stopped()) {
        if let Some(pos) = resp.interact_pointer_pos() {
            app.seek_to(x_to_time(pos.x), ctx);
        }
    }

    let pos_now = app.display_position();
    let frac = if total > 0.0 {
        (pos_now / total).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let fx = track.left() + track.width() * frac;
    if frac > 0.0 {
        let fill = Rect::from_min_max(
            track.min,
            Pos2::new(fx.max(track.left() + 1.0), track.max.y),
        );
        p.rect_filled(fill, CR0, if resp.is_pointer_button_down_on() { LIME_HOVER } else { LIME });
    }

    if total > 0.0 {
        for m in &app.markers {
            let mf = (m.time_ms.max(0) as f64 / 1000.0 / total).clamp(0.0, 1.0) as f32;
            let mx = track.left() + track.width() * mf;
            p.vline(
                mx,
                (track.top() - 3.0)..=(track.bottom() + 3.0),
                Stroke::new(2.0_f32, CORAL),
            );
        }
    }

    p.rect_stroke(track, CR0, Stroke::new(1.0_f32, LINE_DIM), StrokeKind::Inside);
    let head = Rect::from_center_size(Pos2::new(fx, track.center().y), Vec2::new(4.0, 18.0));
    p.rect_filled(head, CR0, LINE);
    p.rect_stroke(head, CR0, Stroke::new(1.0_f32, BLACK), StrokeKind::Inside);
}
