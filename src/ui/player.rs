//! Escenario del reproductor (video / portada / letras a pantalla completa) y barra de
//! controles inferior con scrubber, marcadores, transporte, repetición y volumen.

use crate::app::VortexApp;
use crate::model::{PlayerAction, RightTab, StageMode, Track};
use crate::ui::theme::*;
use crate::ui::widgets::*;
use crate::ui::lyrics_panel;
use crate::util::{fmt_time, fmt_time_ms};
use eframe::egui::{
    Align2, Color32, Context, CursorIcon, FontId, Painter, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};

// ===================================================================================
// Escenario
// ===================================================================================

pub fn stage(app: &mut VortexApp, ctx: &Context, ui: &mut Ui) {
    let rect = ui.max_rect();
    let p = ui.painter().clone();
    p.rect_filled(rect, CR0, STAGE_BG);
    draw_grid(&p, rect);

    let Some(track) = app.current_track.clone() else {
        empty_stage(app, ctx, ui, rect, &p);
        return;
    };

    let content = rect.shrink2(Vec2::new(18.0, 14.0));
    match app.stage_mode {
        StageMode::Video => draw_video_stage(app, ctx, content, &track, &p),
        StageMode::Cover => draw_cover_stage(app, ctx, content, &track, &p),
        StageMode::Lyrics => {
            p.rect_filled(content, CR0, BG_DEEP);
            p.rect_stroke(content, CR0, Stroke::new(1.5_f32, LINE_DIM), StrokeKind::Inside);
            lyrics_panel::stage_lyrics(app, ctx, ui, content.shrink(10.0));
        }
    }

    draw_floating(app, ctx, ui, rect, &p, &track);
}

fn draw_grid(p: &Painter, rect: Rect) {
    let step = 56.0;
    let mut x = rect.left() + step;
    while x < rect.right() {
        p.vline(x, rect.y_range(), Stroke::new(1.0_f32, GRID));
        x += step;
    }
    let mut y = rect.top() + step;
    while y < rect.bottom() {
        p.hline(rect.x_range(), y, Stroke::new(1.0_f32, GRID));
        y += step;
    }
}

fn draw_cover_placeholder(p: &Painter, rect: Rect, track: &Track) {
    p.rect_filled(rect, CR0, PANEL_HI);
    // patrón diagonal sutil
    let step = 22.0;
    let mut x = rect.left() - rect.height();
    while x < rect.right() {
        p.line_segment(
            [
                Pos2::new(x, rect.bottom()),
                Pos2::new(x + rect.height(), rect.top()),
            ],
            Stroke::new(1.0_f32, PANEL_HOVER),
        );
        x += step;
    }
    let side = rect.width().min(rect.height());
    let initials = initials_of(&track.title);
    draw_text(
        p,
        rect,
        &initials,
        display((side * 0.32).clamp(26.0, 140.0)),
        LINE_DIM,
        Align2::CENTER_CENTER,
    );
    let tag_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 10.0, rect.bottom() - 24.0),
        Pos2::new(rect.right() - 10.0, rect.bottom() - 6.0),
    );
    draw_text(
        p,
        tag_rect,
        "SIN PORTADA",
        mono(10.5),
        DIM,
        Align2::LEFT_CENTER,
    );
}

fn initials_of(title: &str) -> String {
    let mut out = String::new();
    for word in title.split_whitespace() {
        if let Some(c) = word.chars().find(|c| c.is_alphanumeric()) {
            out.extend(c.to_uppercase());
            if out.chars().count() >= 2 {
                break;
            }
        }
    }
    if out.is_empty() {
        "V//S".to_string()
    } else {
        out
    }
}

fn empty_stage(app: &mut VortexApp, _ctx: &Context, ui: &mut Ui, rect: Rect, p: &Painter) {
    if rect.width() < 220.0 || rect.height() < 160.0 {
        return;
    }
    let col_w = (rect.width() - 80.0).clamp(260.0, 560.0);
    let x = rect.center().x - col_w / 2.0;
    let mut y = (rect.top() + rect.height() * 0.15).max(rect.top() + 18.0);

    p.text(
        Pos2::new(x, y),
        Align2::LEFT_CENTER,
        "REPRODUCTOR DE VIDEO Y MÚSICA · 100% RUST",
        mono(11.0),
        LIME,
    );
    y += 46.0;
    let w1 = measure_display(p, "VORTEX", 52.0);
    let w2 = measure_display(p, "//", 52.0);
    p.text(Pos2::new(x, y), Align2::LEFT_TOP, "VORTEX", display(52.0), TEXT);
    p.text(Pos2::new(x + w1, y), Align2::LEFT_TOP, "//", display(52.0), LIME);
    p.text(
        Pos2::new(x + w1 + w2, y),
        Align2::LEFT_TOP,
        "SYNC",
        display(52.0),
        CORAL,
    );
    y += 68.0;

    let desc = "Motor nativo egui/eframe con mpv + ffmpeg, descargas de YouTube con yt-dlp y letras sincronizadas desde LRCLIB. Sin Electron, sin navegador, sin humo.";
    let h = wrapped_height(p, desc, body(14.0), MUTED, col_w);
    draw_wrapped(
        p,
        Rect::from_min_size(Pos2::new(x, y), Vec2::new(col_w, h)),
        desc,
        body(14.0),
        MUTED,
        Align2::LEFT_TOP,
    );
    y += h + 20.0;

    let bw1 = btn_label_width(ui, "DESCARGAR DE YOUTUBE", 12.5).max(210.0);
    let b1 = Rect::from_min_size(Pos2::new(x, y), Vec2::new(bw1, 38.0));
    let bw2 = btn_label_width(ui, "ABRIR AJUSTES", 12.5);
    let b2 = Rect::from_min_size(
        Pos2::new((b1.right() + 12.0).min(rect.right() - 16.0 - bw2), y),
        Vec2::new(bw2, 38.0),
    );
    if btn_at(ui, b1, "DESCARGAR DE YOUTUBE", BtnKind::Primary, true, false, 12.5).clicked() {
        app.right_tab = RightTab::Downloads;
    }
    if btn_at(ui, b2, "ABRIR AJUSTES", BtnKind::Secondary, true, false, 12.5).clicked() {
        app.settings_open = true;
    }
    y += 38.0 + 24.0;

    let cards = [
        (
            "01",
            "BIBLIOTECA",
            "Suelta archivos de audio o video en la ventana, o descarga desde YouTube.",
        ),
        (
            "02",
            "LETRAS",
            "LRCLIB sincroniza la letra; ajusta el offset y pulsa una línea para saltar.",
        ),
        (
            "03",
            "PERFILES",
            "Ultra Low, Balanced o Brutal GPU: controla FPS, video, sombras y cachés.",
        ),
    ];
    let gap = 10.0;
    let cw = ((col_w - gap * 2.0) / 3.0).max(90.0);
    let card_h = 108.0;
    if y + card_h < rect.bottom() - 26.0 {
        for (i, (num, title, body_txt)) in cards.iter().enumerate() {
            let cx = x + i as f32 * (cw + gap);
            let card = Rect::from_min_size(Pos2::new(cx, y), Vec2::new(cw, card_h));
            paint_card(p, card, PANEL, Stroke::new(1.5_f32, LINE_DIM), Some(BLACK));
            p.text(
                Pos2::new(card.left() + 10.0, card.top() + 8.0),
                Align2::LEFT_TOP,
                *num,
                display(18.0),
                LIME,
            );
            p.text(
                Pos2::new(card.left() + 10.0, card.top() + 34.0),
                Align2::LEFT_TOP,
                *title,
                display(12.0),
                TEXT,
            );
            let inner = Rect::from_min_max(
                Pos2::new(card.left() + 10.0, card.top() + 52.0),
                Pos2::new(card.right() - 8.0, card.bottom() - 4.0),
            );
            draw_wrapped(p, inner, body_txt, body(11.0), MUTED, Align2::LEFT_TOP);
        }
        y += card_h + 16.0;
    }

    if y < rect.bottom() - 10.0 {
        let status = if !app.tools.can_play() {
            "[!] mpv no detectado: instálalo y pulsa REFRESCAR en Ajustes para reproducir."
        } else if !app.tools.can_download() {
            "Faltan yt-dlp y/o ffmpeg: revisa Ajustes > Herramientas externas."
        } else {
            "Todo listo. Elige una pista de la biblioteca para empezar."
        };
        let color = if app.tools.can_play() && app.tools.can_download() {
            MUTED
        } else {
            CORAL
        };
        p.text(Pos2::new(x, y), Align2::LEFT_CENTER, status, body(12.0), color);
    }
}

fn draw_cover_stage(
    app: &mut VortexApp,
    ctx: &Context,
    content: Rect,
    track: &Track,
    p: &Painter,
) {
    let cap_h = 64.0;
    let art_area = Rect::from_min_max(
        content.min,
        Pos2::new(content.right(), (content.bottom() - cap_h - 10.0).max(content.top() + 90.0)),
    );
    let side = (art_area.width().min(art_area.height()) * 0.9).clamp(96.0, 600.0);
    let sq = Rect::from_center_size(art_area.center(), Vec2::splat(side));

    if shadows_enabled() {
        p.rect_filled(sq.translate(Vec2::new(10.0, 10.0)), CR0, CORAL);
    }
    p.rect_filled(sq, CR0, PANEL);
    let inner = sq.shrink(6.0);
    if let Some(tex) = app.full_tex(ctx, track) {
        draw_image(p, inner, tex.id, tex.size, ImgFit::Cover);
    } else {
        draw_cover_placeholder(p, inner, track);
    }
    p.rect_stroke(sq, CR0, Stroke::new(3.0_f32, LINE), StrokeKind::Inside);

    // Etiqueta de esquina sobre la portada
    let mode_badge = if track.has_video { "VIDEO + AUDIO" } else { "PORTADA" };
    let b_rect = draw_badge(
        p,
        Pos2::new(sq.left() + 14.0, sq.top() + 14.0),
        mode_badge,
        BLACK,
        LIME,
        10.5,
    );
    if shadows_enabled() {
        let _ = b_rect;
    }

    // Pie editorial con título / artista
    let cap = Rect::from_min_max(
        Pos2::new(content.left() + 4.0, art_area.bottom() + 8.0),
        Pos2::new(content.right() - 4.0, content.bottom()),
    );
    paint_card(p, cap, BG_DEEP, Stroke::new(1.5_f32, LINE_DIM), Some(BLACK));
    let pad = cap.shrink2(Vec2::new(14.0, 8.0));
    let dur_txt = format!(
        "{} / {}",
        fmt_time(app.display_position()),
        fmt_time(app.total_duration())
    );
    let dur_w = measure_body(p, &dur_txt, 12.0) + 12.0;
    draw_text(
        p,
        Rect::from_min_max(
            Pos2::new(pad.right() - dur_w, pad.top()),
            Pos2::new(pad.right(), pad.top() + 20.0),
        ),
        &dur_txt,
        mono(12.0),
        MUTED,
        Align2::RIGHT_CENTER,
    );
    let text_w = (pad.width() - dur_w - 12.0).max(60.0);
    draw_text(
        p,
        Rect::from_min_size(pad.min, Vec2::new(text_w, 27.0)),
        &track.title,
        display(22.0),
        TEXT,
        Align2::LEFT_CENTER,
    );
    let sub = format!("{} · {}", track.artist_display(), track.album_display());
    draw_text(
        p,
        Rect::from_min_size(Pos2::new(pad.left(), pad.top() + 28.0), Vec2::new(text_w, 18.0)),
        &sub,
        body(13.0),
        MUTED,
        Align2::LEFT_CENTER,
    );
}

fn draw_video_stage(app: &mut VortexApp, ctx: &Context, content: Rect, track: &Track, p: &Painter) {
    let frame = content;
    if !track.has_video {
        // Pista solo audio en modo VIDEO: mostramos la portada con aviso.
        p.rect_filled(frame, CR0, STAGE_BG);
        let side = (frame.width().min(frame.height()) * 0.6).clamp(96.0, 420.0);
        let sq = Rect::from_center_size(frame.center() - Vec2::new(0.0, 16.0), Vec2::splat(side));
        if shadows_enabled() {
            p.rect_filled(sq.translate(Vec2::new(8.0, 8.0)), CR0, CYAN);
        }
        if let Some(tex) = app.full_tex(ctx, track) {
            draw_image(p, sq, tex.id, tex.size, ImgFit::Cover);
        } else {
            draw_cover_placeholder(p, sq, track);
        }
        p.rect_stroke(sq, CR0, Stroke::new(2.5_f32, LINE), StrokeKind::Inside);
        draw_badge(
            p,
            Pos2::new(sq.left(), (sq.bottom() + 12.0).min(frame.bottom() - 24.0)),
            "SOLO AUDIO · SIN PISTA DE VIDEO",
            BLACK,
            LIME,
            11.0,
        );
        p.rect_stroke(frame, CR0, Stroke::new(1.5_f32, LINE_DIM), StrokeKind::Inside);
        return;
    }

    p.rect_filled(frame, CR0, BLACK);

    if let Some(tex) = app.video_tex.as_ref() {
        let img_rect = frame.shrink2(Vec2::new(8.0, 8.0));
        draw_image(p, img_rect, tex.id(), tex.size(), ImgFit::Contain);
        p.rect_stroke(frame, CR0, Stroke::new(2.0_f32, LINE), StrokeKind::Inside);
        let info = match app.video.as_ref() {
            Some(v) => format!(
                "{}x{} @ {}FPS · {}",
                v.width,
                v.height,
                v.fps,
                app.config.profile.label()
            ),
            None => String::new(),
        };
        if !info.is_empty() {
            draw_badge(
                p,
                Pos2::new(frame.left() + 12.0, frame.bottom() - 28.0),
                &info,
                TEXT,
                BLACK,
                10.0,
            );
        }
    } else if let Some(err) = app.video_error.clone() {
        p.rect_filled(frame, CR0, STAGE_BG);
        p.rect_stroke(frame, CR0, Stroke::new(1.5_f32, LINE_DIM), StrokeKind::Inside);
        let bw = (frame.width() - 60.0).clamp(200.0, 540.0);
        let box_r = Rect::from_center_size(frame.center(), Vec2::new(bw, 124.0));
        paint_card(p, box_r, PANEL, Stroke::new(2.0_f32, CORAL), Some(BLACK));
        draw_text(
            p,
            Rect::from_min_size(box_r.min + Vec2::new(14.0, 10.0), Vec2::new(bw - 28.0, 26.0)),
            "NO SE PUEDE REPRODUCIR EL VIDEO",
            display(14.0),
            CORAL,
            Align2::LEFT_CENTER,
        );
        draw_wrapped(
            p,
            Rect::from_min_max(
                box_r.min + Vec2::new(14.0, 42.0),
                box_r.max - Vec2::new(14.0, 12.0),
            ),
            &err,
            body(12.5),
            TEXT,
            Align2::LEFT_TOP,
        );
    } else {
        p.rect_filled(frame, CR0, STAGE_BG);
        p.rect_stroke(frame, CR0, Stroke::new(1.5_f32, LINE_DIM), StrokeKind::Inside);
        let t = ctx.input(|i| i.time);
        let pulse = 0.5 + 0.5 * ((t * 3.0).sin() as f32);
        let alpha = (90.0 + 130.0 * pulse).clamp(0.0, 255.0) as u8;
        let col = Color32::from_rgba_unmultiplied(0xD7, 0xFF, 0x3F, alpha);
        draw_text(
            p,
            Rect::from_center_size(frame.center(), Vec2::new(frame.width() - 40.0, 40.0)),
            "PREPARANDO VIDEO…",
            display(22.0),
            col,
            Align2::CENTER_CENTER,
        );
        let sub = if app.tools.ffmpeg.is_none() {
            "ffmpeg no detectado · abre Ajustes"
        } else if app.snapshot.paused {
            "en pausa · pulsa PLAY para arrancar el reloj"
        } else {
            "decodificando con ffmpeg · reloj mpv"
        };
        draw_text(
            p,
            Rect::from_center_size(
                frame.center() + Vec2::new(0.0, 30.0),
                Vec2::new(frame.width() - 40.0, 20.0),
            ),
            sub,
            mono(11.0),
            MUTED,
            Align2::CENTER_CENTER,
        );
    }
}

fn draw_floating(
    app: &mut VortexApp,
    _ctx: &Context,
    ui: &mut Ui,
    rect: Rect,
    p: &Painter,
    _track: &Track,
) {
    // ---- Chips de modo (arriba a la derecha)
    let h = 30.0;
    let y = rect.top() + 12.0;
    let mut right = rect.right() - 14.0;

    let full_label = if app.fullscreen {
        "SALIR FULL"
    } else {
        "PANTALLA COMPLETA"
    };
    let w_full = btn_label_width(ui, full_label, 11.0);
    let full_rect = Rect::from_min_size(Pos2::new(right - w_full, y), Vec2::new(w_full, h));
    right -= w_full + 6.0;
    if btn_at(
        ui,
        full_rect,
        full_label,
        BtnKind::Secondary,
        true,
        app.fullscreen,
        11.0,
    )
    .clicked()
    {
        app.toggle_fullscreen(ui.ctx());
    }

    let modes = [
        (StageMode::Lyrics, "LETRAS"),
        (StageMode::Cover, "PORTADA"),
        (StageMode::Video, "VIDEO"),
    ];
    for (mode, label) in modes {
        let w = btn_label_width(ui, label, 11.0).max(62.0);
        let r = Rect::from_min_size(Pos2::new(right - w, y), Vec2::new(w, h));
        right -= w + 6.0;
        let selected = app.stage_mode == mode;
        if btn_at(ui, r, label, BtnKind::Ghost, true, selected, 11.0).clicked() {
            app.set_stage_mode(mode, ui.ctx());
        }
    }

    // ---- Chip de estado (arriba a la izquierda)
    let (label, accent) = if app.current_track_id.is_none() {
        ("DETENIDO", DIM)
    } else if let Some(_e) = app.snapshot.error.as_ref().filter(|_| !app.snapshot.connected) {
        ("SIN MOTOR · mpv", CORAL)
    } else if app.snapshot.eof {
        ("FIN DE PISTA", CYAN)
    } else if app.snapshot.idle {
        ("DETENIDO", MUTED)
    } else if app.snapshot.paused {
        ("EN PAUSA", CYAN)
    } else {
        ("EN REPRODUCCIÓN", LIME)
    };
    let text_w = p.layout_no_wrap(label.to_string(), mono(10.5), TEXT).size().x;
    let chip = Rect::from_min_size(
        Pos2::new(rect.left() + 14.0, y),
        Vec2::new(text_w + 34.0, 26.0),
    );
    p.rect_filled(chip, CR0, BG_DEEP);
    p.rect_stroke(chip, CR0, Stroke::new(1.5_f32, accent), StrokeKind::Inside);
    p.circle_filled(Pos2::new(chip.left() + 12.0, chip.center().y), 4.0, accent);
    p.text(
        Pos2::new(chip.left() + 22.0, chip.center().y),
        Align2::LEFT_CENTER,
        label,
        mono(10.5),
        accent,
    );
}

// ===================================================================================
// Barra de controles
// ===================================================================================

pub fn controls(app: &mut VortexApp, ctx: &Context, ui: &mut Ui) {
    let rect = ui.max_rect();
    let p = ui.painter().clone();
    p.rect_filled(rect, CR0, PANEL);
    p.hline(rect.x_range(), rect.top() + 1.0, Stroke::new(2.0_f32, LINE));

    let pad_x = 18.0;
    let has_track = app.current_track_id.is_some();
    let total = app.total_duration();
    let display_pos = app.display_position();

    // ---------------------------------------------------------------- fila 1: scrubber
    let row1_y = rect.top() + 12.0;
    let row1_h = 30.0;
    let time_w = 62.0;
    let cur_rect = Rect::from_min_size(Pos2::new(rect.left() + pad_x, row1_y), Vec2::new(time_w, row1_h));
    let tot_rect = Rect::from_min_size(
        Pos2::new(rect.right() - pad_x - time_w, row1_y),
        Vec2::new(time_w, row1_h),
    );
    p.text(
        cur_rect.left_center(),
        Align2::LEFT_CENTER,
        fmt_time(display_pos),
        display(17.0),
        if has_track { TEXT } else { DIM },
    );
    p.text(
        tot_rect.center(),
        Align2::CENTER_CENTER,
        fmt_time(total),
        mono(12.5),
        MUTED,
    );
    let bar = Rect::from_min_max(
        Pos2::new(cur_rect.right() + 10.0, row1_y + 3.0),
        Pos2::new(tot_rect.left() - 10.0, row1_y + row1_h - 3.0),
    );
    if bar.width() > 40.0 {
        scrubber(app, ctx, ui, bar, total, has_track, &p);
    }

    // ---------------------------------------------------------------- fila 2: transporte
    let row2_y = rect.top() + 52.0;
    let center_y = row2_y + 25.0;

    let prev_w = 72.0;
    let play_w = 122.0;
    let next_w = 72.0;
    let gap = 10.0;
    let transport_w = prev_w + play_w + next_w + gap * 2.0;
    let cx = rect.center().x;
    let prev_rect = Rect::from_min_size(
        Pos2::new(cx - transport_w / 2.0, center_y - 18.0),
        Vec2::new(prev_w, 36.0),
    );
    let play_rect = Rect::from_min_size(
        Pos2::new(prev_rect.right() + gap, center_y - 23.0),
        Vec2::new(play_w, 46.0),
    );
    let next_rect = Rect::from_min_size(
        Pos2::new(play_rect.right() + gap, center_y - 18.0),
        Vec2::new(next_w, 36.0),
    );

    let playing_visual = app.snapshot.is_playing()
        || (!app.snapshot.paused && !app.snapshot.idle && !app.snapshot.eof && has_track);
    let play_label = if playing_visual { "PAUSA" } else { "PLAY" };

    let mut action: Option<PlayerAction> = None;
    if btn_at(ui, prev_rect, "ANTERIOR", BtnKind::Secondary, true, false, 11.5).clicked() {
        action = Some(PlayerAction::Prev);
    }
    if btn_at(ui, play_rect, play_label, BtnKind::Primary, true, false, 15.0).clicked() {
        action = Some(PlayerAction::TogglePlay);
    }
    if btn_at(ui, next_rect, "SIGUIENTE", BtnKind::Secondary, true, false, 11.5).clicked() {
        action = Some(PlayerAction::Next);
    }

    // ---- metadatos (izquierda)
    let meta_left = rect.left() + pad_x;
    let meta_right = (prev_rect.left() - 14.0).max(meta_left + 60.0);
    let meta_w = meta_right - meta_left;
    if let Some(track) = app.current_track.clone() {
        draw_text(
            &p,
            Rect::from_min_size(Pos2::new(meta_left, row2_y + 2.0), Vec2::new(meta_w, 26.0)),
            &track.title,
            display(17.0),
            TEXT,
            Align2::LEFT_CENTER,
        );
        let (sub, sub_color) = match app.snapshot.error.as_ref() {
            Some(e) if !app.snapshot.connected => (e.clone(), CORAL),
            _ => (
                format!(
                    "{} · {} · {}",
                    track.artist_display(),
                    track.album_display(),
                    if track.has_video { "VIDEO" } else { "AUDIO" }
                ),
                MUTED,
            ),
        };
        draw_text(
            &p,
            Rect::from_min_size(Pos2::new(meta_left, row2_y + 28.0), Vec2::new(meta_w, 18.0)),
            &sub,
            body(12.0),
            sub_color,
            Align2::LEFT_CENTER,
        );
    } else {
        draw_text(
            &p,
            Rect::from_min_size(Pos2::new(meta_left, row2_y + 2.0), Vec2::new(meta_w, 26.0)),
            "Sin pista seleccionada",
            display(16.0),
            MUTED,
            Align2::LEFT_CENTER,
        );
        draw_text(
            &p,
            Rect::from_min_size(Pos2::new(meta_left, row2_y + 28.0), Vec2::new(meta_w, 18.0)),
            "Elige algo en la biblioteca o descarga de YouTube",
            body(12.0),
            DIM,
            Align2::LEFT_CENTER,
        );
    }

    // ---- extras (derecha): volumen, repetición, marca
    let mut right = rect.right() - pad_x;
    let slider_rect = Rect::from_min_size(Pos2::new(right - 96.0, center_y - 8.0), Vec2::new(96.0, 16.0));
    let vol_label_rect = Rect::from_min_size(
        Pos2::new(slider_rect.left() - 54.0, center_y - 10.0),
        Vec2::new(48.0, 20.0),
    );
    p.text(
        vol_label_rect.center(),
        Align2::CENTER_CENTER,
        format!("VOL {}", app.volume),
        mono(10.5),
        MUTED,
    );
    // (el slider se interactúa después de pintar su etiqueta)
    let vol_change = slider_h(ui, slider_rect, app.volume as f32 / 100.0, LIME);
    right = vol_label_rect.left() - 12.0;

    let rep_label = app.repeat.label();
    let w_rep = btn_label_width(ui, rep_label, 11.0).max(78.0);
    let rep_rect = Rect::from_min_size(Pos2::new(right - w_rep, center_y - 17.0), Vec2::new(w_rep, 34.0));
    right = rep_rect.left() - 8.0;

    let w_mark = btn_label_width(ui, "MARCA", 11.0).max(74.0);
    let mark_rect = Rect::from_min_size(Pos2::new(right - w_mark, center_y - 17.0), Vec2::new(w_mark, 34.0));

    if btn_at(ui, mark_rect, "MARCA", BtnKind::Ghost, has_track, false, 11.0)
        .on_hover_text("Añadir marcador en la posición actual (B)")
        .clicked()
    {
        action = Some(PlayerAction::AddMarker);
    }
    if btn_at(
        ui,
        rep_rect,
        rep_label,
        BtnKind::Secondary,
        true,
        app.repeat != crate::model::RepeatMode::Off,
        11.0,
    )
    .on_hover_text("Modo de repetición: Off → All → One")
    .clicked()
    {
        action = Some(PlayerAction::ToggleRepeat);
    }

    // ---- línea de ayuda / atajos
    let hint_y = rect.bottom() - 17.0;
    p.hline(
        rect.left() + pad_x..=rect.right() - pad_x,
        row2_y + 48.0,
        Stroke::new(1.0_f32, GRID),
    );
    let hint = "ESPACIO play/pausa · ←/→ ±5s · MAYÚS+←/→ anterior/siguiente · ↑/↓ volumen · V modo · 1/2/3 vista · M mini · H foco · B marca · F11 pantalla completa";
    draw_text(
        &p,
        Rect::from_min_max(
            Pos2::new(rect.left() + pad_x, hint_y - 9.0),
            Pos2::new(rect.right() - pad_x, hint_y + 9.0),
        ),
        hint,
        mono(10.0),
        DIM,
        Align2::LEFT_CENTER,
    );

    if let Some(v) = vol_change {
        app.set_volume(v * 100.0);
    }
    if let Some(a) = action {
        app.handle_action(a, ctx);
    }
}

// ===================================================================================
// Scrubber con marcadores
// ===================================================================================

fn scrubber(
    app: &mut VortexApp,
    ctx: &Context,
    ui: &mut Ui,
    bar: Rect,
    total: f64,
    enabled: bool,
    p: &Painter,
) {
    let track = Rect::from_center_size(bar.center(), Vec2::new(bar.width(), 14.0));
    p.rect_filled(track, CR0, BG_DEEP);
    p.rect_stroke(track, CR0, Stroke::new(1.5_f32, LINE_DIM), StrokeKind::Inside);

    let id = ui.make_persistent_id("vx_scrubber");
    let sense = if enabled { Sense::click_and_drag() } else { Sense::hover() };
    let resp = ui.interact(bar, id, sense).on_hover_cursor(if enabled {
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

    // Interacción: arrastrar para previsualizar, soltar para hacer seek.
    if enabled {
        let mut scrub = app.scrub_drag;
        if let Some(pos) = resp.interact_pointer_pos() {
            if resp.is_pointer_button_down_on() {
                scrub = Some(x_to_time(pos.x));
            }
        }
        if resp.clicked() {
            let target = resp
                .interact_pointer_pos()
                .map(|pos| x_to_time(pos.x))
                .or(scrub);
            app.scrub_drag = None;
            if let Some(t) = target {
                app.seek_to(t, ctx);
            }
        } else if resp.drag_stopped() {
            let target = scrub.take();
            app.scrub_drag = None;
            if let Some(t) = target {
                app.seek_to(t, ctx);
            }
        } else {
            app.scrub_drag = scrub;
        }
    }

    let pos_now = app.scrub_drag.unwrap_or(app.snapshot.position);
    let frac = if total > 0.0 {
        (pos_now / total).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let frac_x = |f: f32| track.left() + track.width() * f.clamp(0.0, 1.0);

    // Relleno de progreso
    if frac > 0.0 {
        let fill = Rect::from_min_max(track.min, Pos2::new(frac_x(frac), track.max.y));
        p.rect_filled(fill, CR0, if app.scrub_drag.is_some() { LIME_HOVER } else { LIME });
    }
    // Marcadores
    let hover_x = if enabled && resp.hovered() {
        resp.hover_pos().map(|q| q.x)
    } else {
        None
    };
    let mut marker_hover_label: Option<String> = None;
    for m in &app.markers {
        if total <= 0.0 {
            break;
        }
        let mf = (m.time_ms.max(0) as f64 / 1000.0 / total).clamp(0.0, 1.0) as f32;
        let mx = frac_x(mf);
        p.vline(
            mx,
            (track.top() - 4.0)..=(track.bottom() + 4.0),
            Stroke::new(2.0_f32, CORAL),
        );
        if let Some(hx) = hover_x {
            if (hx - mx).abs() < 7.0 {
                let label = if m.label.trim().is_empty() {
                    format!("MARCA {}", fmt_time_ms(m.time_ms))
                } else {
                    format!("{} · {}", m.label, fmt_time_ms(m.time_ms))
                };
                marker_hover_label = Some(label);
            }
        }
    }
    // Borde encima del relleno
    p.rect_stroke(track, CR0, Stroke::new(1.5_f32, LINE_DIM), StrokeKind::Inside);

    // Cabezal
    let hx = frac_x(frac);
    let head = Rect::from_center_size(Pos2::new(hx, track.center().y), Vec2::new(4.0, track.height() + 10.0));
    p.rect_filled(head, CR0, LINE);
    if app.scrub_drag.is_some() {
        p.circle_filled(Pos2::new(hx, track.center().y), 7.0, LIME);
        p.circle_stroke(
            Pos2::new(hx, track.center().y),
            7.0,
            Stroke::new(2.0_f32, BLACK),
        );
    }

    // Línea de hover + tooltip
    if let Some(hxp) = hover_x {
        let clamped = hxp.clamp(track.left(), track.right());
        p.vline(
            clamped,
            (track.top() - 2.0)..=(track.bottom() + 2.0),
            Stroke::new(1.0_f32, CYAN),
        );
        let tip = if let Some(label) = marker_hover_label {
            label
        } else {
            fmt_time(x_to_time(hxp))
        };
        let width = measure_body(p, &tip, 10.5) + 16.0;
        let tx = (clamped - width / 2.0).clamp(track.left(), (track.right() - width).max(track.left()));
        let tip_rect = Rect::from_min_size(Pos2::new(tx, track.top() - 21.0), Vec2::new(width, 18.0));
        p.rect_filled(tip_rect, CR0, LINE);
        draw_text(p, tip_rect, &tip, body(10.5), BLACK, Align2::CENTER_CENTER);
    }
}

// Reexport para que otros módulos usen el mismo tipo de fuente si lo necesitan.
#[allow(dead_code)]
pub(crate) fn stage_font(size: f32) -> FontId {
    display(size)
}
