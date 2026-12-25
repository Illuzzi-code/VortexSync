//! Panel de letras (LRCLIB): letra sincronizada en tiempo real, offset manual, tamaño de
//! fuente, vista a pantalla completa en el escenario y modal de búsqueda manual.

use crate::app::VortexApp;
use crate::lyrics::{LrcDocument, LrclibRecord, LyricsOutcome, LyricsStatus};
use crate::ui::theme::*;
use crate::ui::widgets::*;
use eframe::egui::{
    self, Align2, Color32, Context, CursorIcon, Key, Layout, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};
use std::sync::Arc;

enum LyrAction {
    Refresh,
    Manual,
    Offset(i32),
    Font(f32),
    Seek(f64),
}

fn small_btn(
    ui: &mut Ui,
    label: &str,
    kind: BtnKind,
    enabled: bool,
    selected: bool,
) -> egui::Response {
    btn_with(ui, label, kind, enabled, selected, 27.0, 10.5)
}

fn status_line(outcome: Option<&LyricsOutcome>, loading: bool) -> (&'static str, Color32) {
    if loading && outcome.is_none() {
        return ("BUSCANDO EN LRCLIB…", CYAN);
    }
    match outcome.map(|o| o.status) {
        Some(LyricsStatus::Synced) => ("LETRA SINCRONIZADA", LIME),
        Some(LyricsStatus::Plain) => ("LETRA EN TEXTO PLANO", CYAN),
        Some(LyricsStatus::Instrumental) => ("INSTRUMENTAL", MAGENTA),
        Some(LyricsStatus::NotFound) => ("SIN LETRA EN LRCLIB", CORAL),
        Some(LyricsStatus::Error) => ("ERROR DE CONEXIÓN", CORAL),
        None => ("SIN LETRA", MUTED),
    }
}

fn fmt_dur_opt(d: Option<f64>) -> String {
    d.filter(|v| v.is_finite() && *v > 0.0)
        .map(crate::util::fmt_time)
        .unwrap_or_else(|| "--:--".to_string())
}

// ===================================================================================
// Panel derecho (pestaña LETRAS)
// ===================================================================================

pub fn show(app: &mut VortexApp, ctx: &Context, ui: &mut Ui) {
    let Some(track) = app.current_track.clone() else {
        no_track_state(ui);
        return;
    };
    let track_id = track.id;
    let has_state = app
        .lyrics
        .get(&track_id)
        .map(|s| s.outcome.is_some() || s.loading)
        .unwrap_or(false);
    if !has_state {
        app.ensure_lyrics(track_id, false);
    }
    let loading = app
        .lyrics
        .get(&track_id)
        .map(|s| s.loading)
        .unwrap_or(true);
    let from_cache = app
        .lyrics
        .get(&track_id)
        .map(|s| s.from_cache)
        .unwrap_or(false);
    let outcome = app.lyrics.get(&track_id).and_then(|s| s.outcome.clone());
    let offset = app.lyrics_offset(track_id);
    let font_size = app.config.lyrics_font_size;

    let mut action: Option<LyrAction> = None;

    // ---------------------------------------------------------------- estado / fuente
    let (status_txt, status_col) = status_line(outcome.as_ref(), loading);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(status_txt)
                .font(display(12.0))
                .color(status_col),
        );
        if loading && outcome.is_some() {
            ui.label(RichText::new("ACTUALIZANDO…").font(mono(9.0)).color(DIM));
        }
        if from_cache {
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new("CACHÉ LOCAL").font(mono(9.0)).color(DIM));
            });
        }
    });
    ui.add_space(1.0);
    if let Some(rec) = outcome.as_ref().and_then(|o| o.record.as_ref()) {
        let meta = format!(
            "LRCLIB · {} — {} · {}",
            rec.title(),
            rec.artist(),
            fmt_dur_opt(rec.duration)
        );
        fill_label(ui, &meta, body(11.5), MUTED, 17.0);
    } else {
        fill_label(
            ui,
            &format!("{} — {}", track.title, track.artist_display()),
            body(11.5),
            MUTED,
            17.0,
        );
    }

    // ---------------------------------------------------------------- botones de fuente
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
        if small_btn(ui, "ACTUALIZAR", BtnKind::Secondary, !loading, false)
            .on_hover_text("Volver a consultar LRCLIB (ignora la caché automática)")
            .clicked()
        {
            action = Some(LyrAction::Refresh);
        }
        if small_btn(ui, "BUSCAR…", BtnKind::Secondary, true, false)
            .on_hover_text("Buscar y elegir la letra manualmente en LRCLIB")
            .clicked()
        {
            action = Some(LyrAction::Manual);
        }
        if from_cache {
            ui.label(RichText::new("· guardada en SQLite").font(mono(9.0)).color(DIM));
        }
    });

    // ---------------------------------------------------------------- offset + tipografía
    let synced = outcome
        .as_ref()
        .map(|o| o.status == LyricsStatus::Synced)
        .unwrap_or(false);
    ui.add_space(3.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        if synced {
            ui.label(RichText::new("OFFSET").font(mono(9.0)).color(DIM));
            if small_btn(ui, "-50", BtnKind::Ghost, true, false)
                .on_hover_text("Adelantar la letra 50 ms (la letra aparece antes)")
                .clicked()
            {
                action = Some(LyrAction::Offset(-50));
            }
            ui.label(
                RichText::new(format!("{:+.0} ms", offset))
                    .font(mono(11.0))
                    .color(if offset == 0 { MUTED } else { LIME }),
            );
            if small_btn(ui, "+50", BtnKind::Ghost, true, false)
                .on_hover_text("Retrasar la letra 50 ms (la letra aparece después)")
                .clicked()
            {
                action = Some(LyrAction::Offset(50));
            }
            if offset != 0 && small_btn(ui, "RESET", BtnKind::Ghost, true, false).clicked() {
                action = Some(LyrAction::Offset(-offset));
            }
            ui.add_space(4.0);
        }
        ui.label(RichText::new("TAMAÑO").font(mono(9.0)).color(DIM));
        if small_btn(ui, "A-", BtnKind::Ghost, true, false)
            .on_hover_text("Reducir el tamaño de letra")
            .clicked()
        {
            action = Some(LyrAction::Font(-1.0));
        }
        ui.label(
            RichText::new(format!("{:.0}", font_size))
                .font(mono(11.0))
                .color(MUTED),
        );
        if small_btn(ui, "A+", BtnKind::Ghost, true, false)
            .on_hover_text("Aumentar el tamaño de letra")
            .clicked()
        {
            action = Some(LyrAction::Font(1.0));
        }
    });

    ui.add_space(4.0);
    separator(ui, LINE_DIM);
    ui.add_space(6.0);

    // ---------------------------------------------------------------- cuerpo
    match outcome.as_ref() {
        Some(o) => match o.status {
            LyricsStatus::Synced => {
                body_synced(app, ui, track_id, o, offset, font_size, &mut action);
            }
            LyricsStatus::Plain => body_plain(ui, track_id, &o.plain_lines, font_size),
            LyricsStatus::Instrumental => info_state(
                ui,
                "INSTRUMENTAL",
                MAGENTA,
                "LRCLIB marca esta pista como instrumental: no hay letra que mostrar.",
                true,
                &mut action,
            ),
            LyricsStatus::NotFound => info_state(
                ui,
                "SIN LETRA",
                CORAL,
                "No se encontró letra para esta pista en LRCLIB. Prueba a buscarla manualmente con otro título o artista.",
                true,
                &mut action,
            ),
            LyricsStatus::Error => {
                let msg = o
                    .error
                    .clone()
                    .unwrap_or_else(|| "Error desconocido consultando LRCLIB.".to_string());
                let detail = format!("{msg}\nComprueba tu conexión o inténtalo de nuevo.");
                info_state(ui, "NO SE PUDO CONSULTAR LRCLIB", CORAL, &detail, true, &mut action);
            }
        },
        None => {
            if loading {
                loading_state(ui, "Buscando letra en LRCLIB…");
            } else {
                loading_state(ui, "Sin letra cargada para esta pista.");
            }
        }
    }

    // ---------------------------------------------------------------- acciones diferidas
    if let Some(act) = action {
        match act {
            LyrAction::Refresh => {
                app.lyrics_follow = None;
                app.ensure_lyrics(track_id, true);
            }
            LyrAction::Manual => app.open_manual_search(Some(track_id)),
            LyrAction::Offset(d) => {
                app.adjust_lyrics_offset(track_id, d);
                app.lyrics_follow = None;
            }
            LyrAction::Font(d) => app.adjust_lyrics_font(d),
            LyrAction::Seek(t) => app.seek_to(t, ctx),
        }
    }
}

fn no_track_state(ui: &mut Ui) {
    ui.add_space(26.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new("LETRAS SINCRONIZADAS").font(display(18.0)).color(MUTED));
    });
    ui.add_space(6.0);
    ui.vertical_centered(|ui| {
        ui.add(
            egui::Label::new(
                RichText::new("Reproduce una pista y VortexSync buscará su letra en LRCLIB. Si existe versión sincronizada se resalta la línea activa en tiempo real; si no, se muestra el texto plano.")
                    .font(body(12.5))
                    .color(MUTED),
            )
            .wrap(),
        );
    });
    ui.add_space(10.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new("CACHÉ SQLITE · OFFSET MANUAL ±ms · BÚSQUEDA MANUAL").font(mono(9.5)).color(DIM));
    });
}

fn loading_state(ui: &mut Ui, msg: &str) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new("···").font(display(26.0)).color(LIME));
        ui.add_space(2.0);
        ui.label(RichText::new(msg).font(body(12.5)).color(MUTED));
        ui.add_space(2.0);
        ui.label(
            RichText::new("la caché local acelera las siguientes reproducciones")
                .font(mono(9.0))
                .color(DIM),
        );
    });
}

fn info_state(
    ui: &mut Ui,
    title: &str,
    color: Color32,
    body_txt: &str,
    show_actions: bool,
    action: &mut Option<LyrAction>,
) {
    ui.add_space(18.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(title).font(display(18.0)).color(color));
        ui.add_space(6.0);
        ui.add(
            egui::Label::new(
                RichText::new(body_txt)
                    .font(body(12.5))
                    .color(MUTED),
            )
            .wrap(),
        );
    });
    if show_actions {
        ui.add_space(12.0);
        ui.vertical_centered(|ui| {
            if btn_with(ui, "BUSCAR LETRA MANUAL", BtnKind::Primary, true, false, 32.0, 11.0).clicked()
            {
                *action = Some(LyrAction::Manual);
            }
            if btn_with(ui, "REINTENTAR EN LRCLIB", BtnKind::Secondary, true, false, 30.0, 10.5)
                .clicked()
            {
                *action = Some(LyrAction::Refresh);
            }
        });
    }
}

fn body_synced(
    app: &mut VortexApp,
    ui: &mut Ui,
    track_id: i64,
    outcome: &LyricsOutcome,
    offset: i32,
    font_size: f32,
    action: &mut Option<LyrAction>,
) {
    let doc = &outcome.document;
    let n = doc.lines.len();
    if n == 0 {
        loading_state(ui, "La letra sincronizada está vacía.");
        return;
    }
    let pos = app.display_position();
    let active = doc.active_line(pos, offset as i64);

    let row_h = (font_size * 2.35).max(44.0);
    let spacing_y = ui.spacing().item_spacing.y;
    let stride = row_h + spacing_y;
    let view_h = ui.available_height().max(100.0);

    // Auto-scroll cuando cambia la línea activa (o al cambiar de pista/offset).
    let follow_key = active.unwrap_or(usize::MAX);
    let mut scroll_override: Option<f32> = None;
    if app.lyrics_follow != Some((track_id, follow_key)) {
        app.lyrics_follow = Some((track_id, follow_key));
        scroll_override = Some(match active {
            Some(a) => (a as f32 * stride - view_h * 0.36).max(0.0),
            None => 0.0,
        });
    }

    if n > 0 && active.is_none() {
        // Antes de la primera línea: pista visual de que la letra está lista.
        fill_label(ui, "· · ·  esperando la primera línea  · · ·", mono(9.5), DIM, 16.0);
        ui.add_space(2.0);
    }

    let mut area = egui::ScrollArea::vertical()
        .id_salt("vx-lyrics-scroll")
        .auto_shrink([false, false])
        .max_height(view_h);
    if let Some(off) = scroll_override {
        area = area.vertical_scroll_offset(off);
    }
    area.show_rows(ui, row_h, n, |ui, range| {
        for i in range {
            let Some(line) = doc.lines.get(i) else {
                continue;
            };
            let w = ui.available_width().max(80.0);
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::click());
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            let hovered = resp.hovered();
            let is_active = active == Some(i);
            let near = active.map(|a| i.abs_diff(a) <= 1).unwrap_or(false);

            let p = ui.painter().clone();
            let row_bg = rect.shrink2(Vec2::new(0.0, 2.0));
            if is_active {
                p.rect_filled(row_bg, CR0, PANEL_HI);
                p.rect_filled(
                    Rect::from_min_size(row_bg.min, Vec2::new(3.0, row_bg.height())),
                    CR0,
                    LIME,
                );
                p.rect_stroke(row_bg, CR0, Stroke::new(1.0_f32, LINE_DIM), StrokeKind::Inside);
            } else if hovered {
                p.rect_filled(row_bg, CR0, Color32::from_rgb(0x1E, 0x1E, 0x28));
            }

            let color = if is_active {
                LIME
            } else if hovered || near {
                TEXT
            } else {
                MUTED
            };
            let font = if is_active {
                display((font_size + 2.5).max(15.0))
            } else {
                body(font_size)
            };
            let text_w = (row_bg.width() - 28.0).max(40.0);
            let clip = ui.clip_rect().intersect(row_bg);
            let clipped_p = p.with_clip_rect(clip);
            let galley = galley_wrapped(&clipped_p, &line.text, font, color, text_w);
            let gx = row_bg.center().x - galley.size().x / 2.0;
            let gy = row_bg.center().y - galley.size().y / 2.0;
            clipped_p.galley(Pos2::new(gx, gy), galley, color);

            if resp.clicked() {
                if let Some(t) = doc.seek_time_secs(i, offset as i64) {
                    *action = Some(LyrAction::Seek(t));
                }
            }
        }
    });
}

fn body_plain(ui: &mut Ui, track_id: i64, lines: &[String], font_size: f32) {
    if lines.is_empty() {
        loading_state(ui, "La letra no tiene texto.");
        return;
    }
    let view_h = ui.available_height().max(100.0);
    egui::ScrollArea::vertical()
        .id_salt(("vx-plain-scroll", track_id))
        .auto_shrink([false, false])
        .max_height(view_h)
        .show(ui, |ui| {
            ui.add_space(4.0);
            for line in lines {
                if line.trim().is_empty() {
                    ui.add_space(font_size * 0.7);
                    continue;
                }
                ui.vertical_centered(|ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(line)
                                .font(body(font_size))
                                .color(TEXT),
                        )
                        .wrap(),
                    );
                });
            }
            ui.add_space(8.0);
        });
}

// ===================================================================================
// Escenario: letras a pantalla completa (tecla 3)
// ===================================================================================

pub fn stage_lyrics(app: &mut VortexApp, ctx: &Context, ui: &mut Ui, rect: Rect) {
    let Some(track) = app.current_track.clone() else {
        return;
    };
    let track_id = track.id;
    let has_state = app
        .lyrics
        .get(&track_id)
        .map(|s| s.outcome.is_some() || s.loading)
        .unwrap_or(false);
    if !has_state {
        app.ensure_lyrics(track_id, false);
    }
    let loading = app
        .lyrics
        .get(&track_id)
        .map(|s| s.loading)
        .unwrap_or(false);
    let outcome = app.lyrics.get(&track_id).and_then(|s| s.outcome.clone());
    let offset = app.lyrics_offset(track_id);
    let font_size = app.config.lyrics_font_size;

    if rect.width() < 160.0 || rect.height() < 120.0 {
        return;
    }
    let p = ui.painter().clone();
    let inner_w = rect.width();

    // ---------------------------------------------------------------- cabecera editorial
    let head_y = rect.top() + 2.0;
    let status_txt = status_line(outcome.as_ref(), loading).0;
    let label = format!("LETRA EN GRANDE · {status_txt}");
    draw_text(
        &p,
        Rect::from_min_size(Pos2::new(rect.left() + 6.0, head_y), Vec2::new(inner_w - 12.0, 15.0)),
        &label,
        mono(10.0),
        LIME,
        Align2::LEFT_CENTER,
    );
    draw_text(
        &p,
        Rect::from_min_size(
            Pos2::new(rect.left() + 6.0, head_y + 18.0),
            Vec2::new(inner_w - 12.0, 28.0),
        ),
        &track.title,
        display(24.0),
        TEXT,
        Align2::LEFT_CENTER,
    );
    let sub = format!(
        "{} · {} · offset {:+.0} ms",
        track.artist_display(),
        track.album_display(),
        offset
    );
    draw_text(
        &p,
        Rect::from_min_size(
            Pos2::new(rect.left() + 6.0, head_y + 47.0),
            Vec2::new(inner_w - 12.0, 18.0),
        ),
        &sub,
        body(12.5),
        MUTED,
        Align2::LEFT_CENTER,
    );
    p.hline(
        (rect.left() + 6.0)..=(rect.right() - 6.0),
        rect.top() + 72.0,
        Stroke::new(1.0_f32, LINE_DIM),
    );

    let body_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 6.0, rect.top() + 80.0),
        Pos2::new(rect.right() - 6.0, rect.bottom() - 24.0),
    );
    if body_rect.height() < 60.0 {
        return;
    }

    let mut seek_req: Option<f64> = None;
    let mut open_manual = false;
    let mut do_refresh = false;

    match outcome.as_ref() {
        Some(o) if o.status == LyricsStatus::Synced => {
            let active = o.document.active_line(app.display_position(), offset as i64);
            seek_req = stage_synced(ui, &o.document, body_rect, active, offset, font_size);
        }
        Some(o) if o.status == LyricsStatus::Plain => {
            stage_plain(ui, track_id, &o.plain_lines, font_size, body_rect);
        }
        Some(o) if o.status == LyricsStatus::Instrumental => {
            let mut child = stage_child(ui, body_rect);
            child.add_space((body_rect.height() * 0.18).clamp(4.0, 70.0));
            child.label(RichText::new("INSTRUMENTAL").font(display(34.0)).color(MAGENTA));
            child.add_space(6.0);
            child.add(
                egui::Label::new(
                    RichText::new("LRCLIB marca esta pista como instrumental: no hay letra que mostrar.")
                        .font(body(14.0))
                        .color(MUTED),
                )
                .wrap(),
            );
        }
        Some(o) if o.status == LyricsStatus::NotFound => {
            let mut child = stage_child(ui, body_rect);
            child.add_space((body_rect.height() * 0.14).clamp(4.0, 60.0));
            child.label(RichText::new("SIN LETRA EN LRCLIB").font(display(30.0)).color(CORAL));
            child.add_space(6.0);
            child.add(
                egui::Label::new(
                    RichText::new("No se encontró letra para esta pista. Puedes buscarla manualmente con otro título o artista, o volver a intentarlo.")
                        .font(body(13.5))
                        .color(MUTED),
                )
                .wrap(),
            );
            child.add_space(14.0);
            if btn_with(&mut child, "BUSCAR LETRA MANUAL", BtnKind::Primary, true, false, 34.0, 12.0)
                .clicked()
            {
                open_manual = true;
            }
            child.add_space(4.0);
            if btn_with(&mut child, "REINTENTAR EN LRCLIB", BtnKind::Secondary, true, false, 32.0, 11.0)
                .clicked()
            {
                do_refresh = true;
            }
        }
        Some(o) if o.status == LyricsStatus::Error => {
            let msg = o
                .error
                .clone()
                .unwrap_or_else(|| "Error desconocido consultando LRCLIB.".to_string());
            let mut child = stage_child(ui, body_rect);
            child.add_space((body_rect.height() * 0.14).clamp(4.0, 60.0));
            child.label(RichText::new("LRCLIB NO RESPONDE").font(display(30.0)).color(CORAL));
            child.add_space(6.0);
            child.add(
                egui::Label::new(
                    RichText::new(format!("{msg}\nComprueba tu conexión a Internet o vuelve a intentarlo."))
                        .font(body(13.5))
                        .color(MUTED),
                )
                .wrap(),
            );
            child.add_space(14.0);
            if btn_with(&mut child, "REINTENTAR EN LRCLIB", BtnKind::Primary, true, false, 34.0, 12.0)
                .clicked()
            {
                do_refresh = true;
            }
            child.add_space(4.0);
            if btn_with(&mut child, "BUSCAR LETRA MANUAL", BtnKind::Secondary, true, false, 32.0, 11.0)
                .clicked()
            {
                open_manual = true;
            }
        }
        _ => {
            let mut child = stage_child(ui, body_rect);
            child.add_space((body_rect.height() * 0.22).clamp(4.0, 80.0));
            if loading {
                child.label(RichText::new("BUSCANDO LETRA…").font(display(32.0)).color(CYAN));
                child.add_space(6.0);
                child.add(
                    egui::Label::new(
                        RichText::new("Consultando LRCLIB (o la caché local de SQLite)…")
                            .font(body(14.0))
                            .color(MUTED),
                    )
                    .wrap(),
                );
            } else {
                child.label(RichText::new("SIN LETRA").font(display(32.0)).color(MUTED));
                child.add_space(6.0);
                child.add(
                    egui::Label::new(
                        RichText::new("No hay letra cargada para esta pista.")
                            .font(body(14.0))
                            .color(MUTED),
                    )
                    .wrap(),
                );
                child.add_space(12.0);
                if btn_with(&mut child, "REINTENTAR EN LRCLIB", BtnKind::Secondary, true, false, 32.0, 11.0)
                    .clicked()
                {
                    do_refresh = true;
                }
            }
        }
    }

    // Pie con pista de interacción.
    if outcome
        .as_ref()
        .map(|o| o.status == LyricsStatus::Synced)
        .unwrap_or(false)
    {
        draw_text(
            &p,
            Rect::from_min_size(
                Pos2::new(rect.left() + 6.0, rect.bottom() - 18.0),
                Vec2::new(inner_w - 12.0, 16.0),
            ),
            "CLIC EN CUALQUIER LÍNEA PARA SALTAR · EL OFFSET SE AJUSTA EN EL PANEL LETRAS",
            mono(9.0),
            DIM,
            Align2::LEFT_CENTER,
        );
    }

    if let Some(t) = seek_req {
        app.seek_to(t, ctx);
    }
    if open_manual {
        app.open_manual_search(Some(track_id));
    }
    if do_refresh {
        app.lyrics_follow = None;
        app.ensure_lyrics(track_id, true);
    }
}

fn stage_child<'a>(ui: &'a mut Ui, body_rect: Rect) -> Ui {
    let clip = body_rect.intersect(ui.clip_rect());
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body_rect)
            .layout(Layout::top_down(egui::Align::Center)),
    );
    child.set_clip_rect(clip);
    child
}

fn stage_plain(ui: &mut Ui, track_id: i64, lines: &[String], font_size: f32, body_rect: Rect) {
    if lines.is_empty() {
        return;
    }
    let clip = body_rect.intersect(ui.clip_rect());
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body_rect)
            .layout(Layout::top_down(egui::Align::Center)),
    );
    child.set_clip_rect(clip);
    let text_size = (font_size * 1.12).clamp(16.0, 28.0);
    egui::ScrollArea::vertical()
        .id_salt(("vx-stage-plain", track_id))
        .auto_shrink([false, false])
        .max_height(body_rect.height())
        .show(&mut child, |ui| {
            ui.add_space(4.0);
            for line in lines {
                if line.trim().is_empty() {
                    ui.add_space(text_size * 0.7);
                    continue;
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(line)
                            .font(body(text_size))
                            .color(TEXT),
                    )
                    .wrap(),
                );
                ui.add_space(3.0);
            }
            ui.add_space(6.0);
        });
}

fn stage_synced(
    ui: &mut Ui,
    doc: &LrcDocument,
    body_rect: Rect,
    active: Option<usize>,
    offset: i32,
    font_size: f32,
) -> Option<f64> {
    let n = doc.lines.len();
    if n == 0 {
        return None;
    }
    let p = ui.painter().clone();
    let max_w = (body_rect.width() * 0.86).clamp(220.0, 1040.0);
    let (start, end) = match active {
        Some(a) => (a.saturating_sub(2), (a + 4).min(n)),
        None => (0, 5.min(n)),
    };

    let mut rows: Vec<(usize, bool, Arc<egui::Galley>, f32)> = Vec::new();
    let mut total_h = 0.0f32;
    for i in start..end {
        let Some(line) = doc.lines.get(i) else {
            continue;
        };
        let is_active = active == Some(i);
        let is_neighbor = active
            .map(|a| i == a + 1 || i + 1 == a)
            .unwrap_or(i == 0);
        let font = if is_active {
            display((font_size * 1.55).clamp(25.0, 48.0))
        } else if is_neighbor {
            body((font_size * 1.12).clamp(17.0, 27.0))
        } else {
            body((font_size * 0.98).clamp(15.0, 23.0))
        };
        let color = if is_active {
            LIME
        } else if active.map(|a| i > a).unwrap_or(true) {
            MUTED
        } else {
            TEXT
        };
        let galley = galley_wrapped(&p, &line.text, font, color, max_w);
        let gap = if is_active { 22.0 } else { 12.0 };
        total_h += galley.size().y + gap;
        rows.push((i, is_active, galley, gap));
    }

    let mut y = (body_rect.center().y - total_h / 2.0).max(body_rect.top() + 2.0);
    let mut seek: Option<f64> = None;
    for (i, is_active, galley, gap) in rows {
        let h = galley.size().y;
        let left = body_rect.center().x - max_w / 2.0;
        let row_rect = Rect::from_min_size(Pos2::new(left, y), Vec2::new(max_w, h + gap));
        let hit = row_rect.intersect(body_rect);
        let resp = ui
            .interact(
                hit,
                ui.make_persistent_id(("vx_stage_line", i)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        let hovered = resp.hovered();

        if hovered && !is_active {
            p.rect_filled(
                Rect::from_min_size(Pos2::new(left + 12.0, y - 3.0), Vec2::new(max_w - 24.0, h + 6.0)),
                CR0,
                Color32::from_rgb(0x16, 0x16, 0x1E),
            );
        }
        let gx = body_rect.center().x - galley.size().x / 2.0;
        if is_active {
            let bar_h = (h - 4.0).max(8.0);
            let bar_x = (gx - 14.0).max(left + 2.0);
            p.rect_filled(
                Rect::from_min_size(Pos2::new(bar_x, y + 2.0), Vec2::new(4.0, bar_h)),
                CR0,
                LIME,
            );
        }
        p.galley(Pos2::new(gx, y), galley, TEXT);
        if resp.clicked() {
            seek = doc.seek_time_secs(i, offset as i64);
        }
        y += h + gap;
    }
    seek
}

// ===================================================================================
// Modal de búsqueda manual
// ===================================================================================

pub fn show_manual_search(app: &mut VortexApp, ctx: &Context) {
    let Some(ms) = app.manual_search.as_ref() else {
        return;
    };
    let track_id = ms.track_id;
    let track = app.track_by_id(track_id).cloned();
    let mut query_buf = ms.query.clone();
    let loading = ms.loading;
    let result = ms.result.clone();

    let mut pick: Option<LrclibRecord> = None;
    let mut do_search = false;
    let mut close = false;

    let modal = egui::Modal::new(egui::Id::new("vx_manual_search"))
        .backdrop_color(Color32::from_black_alpha(175))
        .frame(modal_frame())
        .show(ctx, |ui| {
            ui.set_width(740.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("BUSCAR LETRA MANUAL").font(display(21.0)).color(LIME));
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    if btn_with(ui, "CERRAR", BtnKind::Ghost, true, false, 28.0, 10.5).clicked() {
                        close = true;
                    }
                });
            });
            if let Some(t) = &track {
                ui.label(
                    RichText::new(format!("Pista: {} — {}", t.title, t.artist_display()))
                        .font(body(12.5))
                        .color(MUTED),
                );
            } else {
                ui.label(
                    RichText::new("La pista ya no está en la biblioteca.")
                        .font(body(12.5))
                        .color(CORAL),
                );
            }
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                let btn_w = btn_label_width(ui, "BUSCAR", 12.0);
                let input_w = (ui.available_width() - btn_w - 8.0).max(120.0);
                let resp = text_input(
                    ui,
                    input_w,
                    &mut query_buf,
                    "Artista - título de la canción",
                    36.0,
                    14.0,
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    do_search = true;
                }
                if btn_with(ui, "BUSCAR", BtnKind::Primary, !loading, false, 36.0, 12.0).clicked() {
                    do_search = true;
                }
            });
            ui.add_space(2.0);
            ui.label(
                RichText::new("Sugerencia: «Artista - Título». Los resultados con letra sincronizada aparecen primero.")
                    .font(mono(9.5))
                    .color(DIM),
            );
            ui.add_space(8.0);
            separator(ui, LINE_DIM);
            ui.add_space(8.0);

            let max_h = (ctx.screen_rect().height() - 330.0).clamp(150.0, 430.0);
            egui::ScrollArea::vertical()
                .id_salt("vx-manual-results")
                .max_height(max_h)
                .auto_shrink([false, true])
                .show(ui, |ui| match &result {
                    None => {
                        ui.add_space(14.0);
                        ui.vertical_centered(|ui| {
                            if loading {
                                ui.label(RichText::new("Buscando en LRCLIB…").font(display(16.0)).color(CYAN));
                            } else {
                                ui.label(
                                    RichText::new("Pulsa BUSCAR para consultar LRCLIB.")
                                        .font(body(12.5))
                                        .color(MUTED),
                                );
                            }
                        });
                        ui.add_space(14.0);
                    }
                    Some(Err(e)) => {
                        ui.add_space(10.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("Error consultando LRCLIB: {e}"))
                                    .font(body(12.5))
                                    .color(CORAL),
                            )
                            .wrap(),
                        );
                        ui.add_space(10.0);
                    }
                    Some(Ok(records)) if records.is_empty() => {
                        ui.add_space(10.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new("Sin resultados. Prueba con menos palabras o sólo el título de la canción.")
                                    .font(body(12.5))
                                    .color(MUTED),
                            )
                            .wrap(),
                        );
                        ui.add_space(10.0);
                    }
                    Some(Ok(records)) => {
                        for rec in records {
                            if draw_search_result(ui, rec) {
                                pick = Some(rec.clone());
                            }
                            ui.add_space(6.0);
                        }
                    }
                });

            ui.add_space(6.0);
            ui.add(
                egui::Label::new(
                    RichText::new("La elección se guarda como caché manual de esta pista y tiene prioridad sobre la búsqueda automática.")
                        .font(mono(9.5))
                        .color(DIM),
                )
                .wrap(),
            );
        });

    let should_close = modal.should_close();

    if let Some(ms) = app.manual_search.as_mut() {
        ms.query = query_buf;
    }
    if let Some(rec) = pick {
        app.apply_manual_record(rec);
        ctx.request_repaint();
        return;
    }
    if close || should_close {
        app.manual_search = None;
        return;
    }
    if do_search {
        app.run_manual_search();
    }
}

/// Pinta una tarjeta de resultado; devuelve true si se pulsó USAR.
fn draw_search_result(ui: &mut Ui, rec: &LrclibRecord) -> bool {
    let p = ui.painter().clone();
    let w = ui.available_width().max(120.0);
    let info_w = (w - 124.0).max(60.0);
    let title_line = format!("{} — {}", rec.title(), rec.artist());
    let title_galley = galley_wrapped(&p, &title_line, display(13.5), TEXT, info_w);
    let th = title_galley.size().y;
    let h = 8.0 + th + 4.0 + 15.0 + 5.0 + 16.0 + 8.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    p.rect_filled(rect, CR0, PANEL_HI);
    p.rect_stroke(rect, CR0, Stroke::new(1.0_f32, LINE_DIM), StrokeKind::Inside);

    let left = rect.left() + 10.0;
    p.galley(Pos2::new(left, rect.top() + 8.0), title_galley, TEXT);

    let album = rec
        .album_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Sin álbum");
    let id_txt = rec
        .id
        .map(|v| v.to_string())
        .unwrap_or_else(|| "—".to_string());
    let meta = format!(
        "{} · {} · id {}",
        album,
        fmt_dur_opt(rec.duration),
        id_txt
    );
    let meta_y = rect.top() + 8.0 + th + 4.0;
    draw_text(
        &p,
        Rect::from_min_size(Pos2::new(left, meta_y), Vec2::new(info_w, 15.0)),
        &meta,
        body(11.0),
        MUTED,
        Align2::LEFT_CENTER,
    );

    // Badges de estado de la letra.
    let mut bx = left;
    let by = meta_y + 15.0 + 5.0;
    if rec.has_synced() {
        bx = draw_badge(&p, Pos2::new(bx, by), "SINCRONIZADA", BLACK, LIME, 8.5).right() + 4.0;
    }
    if rec.has_plain() {
        bx = draw_badge(&p, Pos2::new(bx, by), "TEXTO PLANO", BLACK, CYAN, 8.5).right() + 4.0;
    }
    if rec.is_instrumental() {
        bx = draw_badge(&p, Pos2::new(bx, by), "INSTRUMENTAL", BLACK, MAGENTA, 8.5).right() + 4.0;
    }
    if !rec.has_lyrics() && !rec.is_instrumental() {
        let _ = draw_badge(&p, Pos2::new(bx, by), "SIN LETRA", TEXT, CORAL, 8.5);
    }

    let enabled = rec.has_lyrics() || rec.is_instrumental();
    let btn_rect = Rect::from_min_size(Pos2::new(rect.right() - 92.0, rect.top() + 10.0), Vec2::new(82.0, 30.0));
    btn_at(ui, btn_rect, "USAR", BtnKind::Primary, enabled, false, 11.0)
        .on_hover_text("Usar esta letra para la pista y guardarla como elección manual")
        .clicked()
}
