//! Panel de descargas de YouTube (yt-dlp + ffmpeg): entrada de URL o búsqueda, presets de
//! calidad, autoplay, cola con progreso en tiempo real y acciones (cancelar, reintentar, quitar).

use crate::app::VortexApp;
use crate::downloads::{DownloadJob, DownloadStatus};
use crate::model::QualityPreset;
use crate::ui::theme::*;
use crate::ui::widgets::*;
use crate::util::{fmt_bytes, fmt_eta, fmt_speed};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

enum DlAction {
    Cancel(i64),
    Retry(i64),
    Remove(i64),
    ClearFinished,
    OpenSettings,
}

pub fn show(app: &mut VortexApp, ctx: &egui::Context, ui: &mut Ui) {
    let mut action: Option<DlAction> = None;
    let can_download = app.tools.can_download();

    // ---------------------------------------------------------------- entrada
    let resp = text_input(
        ui,
        ui.available_width(),
        &mut app.dl_input,
        "URL de YouTube o «artista canción»…",
        36.0,
        13.0,
    );
    let mut enqueue_req = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if btn_with(ui, "DESCARGAR", BtnKind::Primary, can_download, false, 34.0, 11.5)
            .on_hover_text(if can_download {
                "Añadir a la cola de descargas"
            } else {
                "Instala yt-dlp y ffmpeg para poder descargar"
            })
            .clicked()
        {
            enqueue_req = true;
        }
        let auto_label = if app.dl_auto_play {
            "AUTOPLAY: SÍ"
        } else {
            "AUTOPLAY: NO"
        };
        if btn_with(
            ui,
            auto_label,
            BtnKind::Secondary,
            true,
            app.dl_auto_play,
            34.0,
            10.0,
        )
        .on_hover_text("Reproducir automáticamente la pista al terminar e importarla")
        .clicked()
        {
            let next = !app.dl_auto_play;
            app.set_dl_auto_play(next);
        }
        if !app.dl_input.is_empty() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if btn_with(ui, "LIMPIAR", BtnKind::Ghost, true, false, 28.0, 9.5).clicked() {
                    app.dl_input.clear();
                }
            });
        }
    });

    // ---------------------------------------------------------------- preset de calidad
    ui.add_space(4.0);
    ui.label(RichText::new("CALIDAD DE DESCARGA").font(mono(9.0)).color(DIM));
    ui.add_space(1.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
        for preset in QualityPreset::ALL {
            let selected = app.dl_preset == preset;
            if btn_with(ui, preset.label(), BtnKind::Ghost, true, selected, 27.0, 9.5)
                .on_hover_text(preset.detail())
                .clicked()
                && !selected
            {
                app.set_dl_preset(preset);
            }
        }
    });
    fill_label(ui, app.dl_preset.detail(), body(11.0), MUTED, 16.0);

    // ---------------------------------------------------------------- aviso de herramientas
    if !can_download {
        ui.add_space(4.0);
        let mut missing: Vec<&str> = Vec::new();
        if app.tools.yt_dlp.is_none() {
            missing.push("yt-dlp");
        }
        if app.tools.ffmpeg.is_none() {
            missing.push("ffmpeg");
        }
        let msg = format!(
            "Faltan {}: sin ellos no se puede descargar. Instálalos y pulsa REFRESCAR en Ajustes.",
            missing.join(" y ")
        );
        egui::Frame::new()
            .fill(PANEL_HI)
            .stroke(Stroke::new(1.0_f32, CORAL))
            .corner_radius(CR0)
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(RichText::new(msg).font(body(11.5)).color(TEXT)).wrap(),
                );
                ui.add_space(3.0);
                if btn_with(ui, "ABRIR AJUSTES", BtnKind::Secondary, true, false, 27.0, 10.0)
                    .clicked()
                {
                    action = Some(DlAction::OpenSettings);
                }
            });
    }

    // ---------------------------------------------------------------- cabecera de cola
    ui.add_space(8.0);
    let jobs = app.jobs.clone();
    let dir_text = app.config.library_dir.display().to_string();
    let active = jobs.iter().filter(|j| j.is_active()).count();
    let has_finished = jobs.iter().any(|j| j.is_finished());
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("COLA DE DESCARGAS")
                .font(display(12.0))
                .color(TEXT),
        );
        ui.label(
            RichText::new(format!("{active} activa(s) · {} en total", jobs.len()))
                .font(mono(9.0))
                .color(if active > 0 { LIME } else { DIM }),
        );
        if has_finished {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if btn_with(ui, "LIMPIAR TERMINADAS", BtnKind::Ghost, true, false, 25.0, 8.5)
                    .on_hover_text("Quitar de la lista las descargas terminadas, fallidas o canceladas")
                    .clicked()
                {
                    action = Some(DlAction::ClearFinished);
                }
            });
        }
    });
    ui.add_space(3.0);
    separator(ui, LINE_DIM);
    ui.add_space(6.0);

    // ---------------------------------------------------------------- lista de trabajos
    let max_h = ui.available_height().max(140.0);
    egui::ScrollArea::vertical()
        .id_salt("vx-downloads-scroll")
        .auto_shrink([false, false])
        .max_height(max_h)
        .show(ui, |ui| {
            if jobs.is_empty() {
                empty_queue(ui, &dir_text);
                return;
            }
            for job in &jobs {
                if let Some(act) = job_card(ui, job) {
                    action = Some(act);
                }
                ui.add_space(8.0);
            }
        });

    // ---------------------------------------------------------------- acciones
    if let Some(act) = action {
        match act {
            DlAction::Cancel(id) => app.downloads.cancel(id),
            DlAction::Retry(id) => app.retry_download(id),
            DlAction::Remove(id) => {
                if app.downloads.remove(id) {
                    app.jobs = app.downloads.snapshot();
                }
            }
            DlAction::ClearFinished => {
                app.downloads.clear_finished();
                app.jobs = app.downloads.snapshot();
            }
            DlAction::OpenSettings => app.settings_open = true,
        }
    }
    if enqueue_req {
        app.enqueue_download(ctx);
    }
}

fn empty_queue(ui: &mut Ui, dir: &str) {
    ui.add_space(16.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new("COLA VACÍA").font(display(18.0)).color(MUTED));
    });
    ui.add_space(4.0);
    ui.vertical_centered(|ui| {
        ui.add(
            egui::Label::new(
                RichText::new("Pega una URL de YouTube o escribe una búsqueda («artista canción») y pulsa DESCARGAR. Para ver miniaturas y datos antes de descargar, usa la pestaña YOUTUBE.")
                    .font(body(12.5))
                    .color(MUTED),
            )
            .wrap(),
        );
    });
    ui.add_space(14.0);
    egui::Frame::new()
        .fill(PANEL_HI)
        .stroke(Stroke::new(1.0_f32, LINE_DIM))
        .corner_radius(CR0)
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.label(RichText::new("CÓMO FUNCIONA").font(display(11.5)).color(LIME));
            ui.add_space(4.0);
            for line in [
                "1. yt-dlp extrae el audio o el video y ffmpeg lo convierte al formato elegido.",
                "2. El archivo se guarda directamente en tu carpeta de biblioteca.",
                "3. Se importa con metadatos, portada y búsqueda automática de letra en LRCLIB.",
                "4. Con AUTOPLAY activo empieza a sonar en cuanto termina.",
            ] {
                ui.add(
                    egui::Label::new(RichText::new(line).font(body(11.5)).color(MUTED)).wrap(),
                );
                ui.add_space(2.0);
            }
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(format!("Carpeta de destino: {dir}")).font(mono(9.0)).color(DIM),
                )
                .wrap(),
            );
        });
}

/// Pinta la tarjeta de una descarga; devuelve la acción si se pulsó un botón.
fn job_card(ui: &mut Ui, job: &DownloadJob) -> Option<DlAction> {
    let p = ui.painter().clone();
    let w = ui.available_width().max(120.0);

    let (border, accent, badge_fg, badge_bg): (Color32, Color32, Color32, Color32) = match &job.status
    {
        DownloadStatus::Queued => (CYAN, CYAN, BLACK, CYAN),
        DownloadStatus::Running => (LIME, LIME, BLACK, LIME),
        DownloadStatus::Completed => (LIME, LIME, BLACK, LIME),
        DownloadStatus::Failed(_) => (CORAL, CORAL, BLACK, CORAL),
        DownloadStatus::Cancelled => (LINE_DIM, MUTED, MUTED, PANEL_HOVER),
    };

    let err_text: Option<String> = match &job.status {
        DownloadStatus::Failed(msg) => Some(msg.clone()),
        _ => None,
    };
    let content_w = (w - 24.0).max(60.0);
    let info_h = if let Some(msg) = &err_text {
        wrapped_height(&p, msg, body(11.0), CORAL, content_w).clamp(14.0, 54.0)
    } else {
        16.0
    };
    let card_h = 88.0 + info_h + 8.0;

    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, card_h), Sense::hover());
    let card = Rect::from_min_size(rect.min, Vec2::new(rect.width() - 4.0, rect.height() - 2.0));
    p.rect_filled(card, CR0, PANEL_HI);
    p.rect_stroke(card, CR0, Stroke::new(1.5_f32, border), StrokeKind::Inside);
    p.rect_filled(
        Rect::from_min_size(card.min, Vec2::new(4.0, card.height())),
        CR0,
        accent,
    );

    let left = card.left() + 12.0;
    let right = card.right() - 8.0;
    let top = card.top();

    // ---- fila 1: estado + preset + botones
    let badge = draw_badge(
        &p,
        Pos2::new(left, top + 9.0),
        job.status_label(),
        badge_fg,
        badge_bg,
        9.5,
    );
    let preset_x = badge.right() + 6.0;
    let preset_txt = if job.attempts > 0 && job.is_active() {
        format!("{} · intento {}/{}", job.preset.label(), job.attempts, job.max_attempts)
    } else {
        job.preset.label().to_string()
    };
    draw_text(
        &p,
        Rect::from_min_size(
            Pos2::new(preset_x, top + 8.0),
            Vec2::new((right - preset_x - 170.0).max(30.0), 20.0),
        ),
        &preset_txt,
        mono(9.0),
        MUTED,
        Align2::LEFT_CENTER,
    );

    let mut result: Option<DlAction> = None;
    let btn_h = 24.0;
    let btn_y = top + 6.0;
    let mut x_right = right;
    if job.is_finished() {
        let bw = btn_label_width(ui, "QUITAR", 9.0);
        let r = Rect::from_min_size(Pos2::new(x_right - bw, btn_y), Vec2::new(bw, btn_h));
        if btn_at(ui, r, "QUITAR", BtnKind::Ghost, true, false, 9.0)
            .on_hover_text("Quitar de la lista")
            .clicked()
        {
            result = Some(DlAction::Remove(job.id));
        }
        x_right -= bw + 4.0;
    }
    if job.can_retry() {
        let bw = btn_label_width(ui, "REINTENTAR", 9.0);
        let r = Rect::from_min_size(Pos2::new(x_right - bw, btn_y), Vec2::new(bw, btn_h));
        if btn_at(ui, r, "REINTENTAR", BtnKind::Secondary, true, false, 9.0)
            .on_hover_text("Volver a intentar la descarga")
            .clicked()
        {
            result = Some(DlAction::Retry(job.id));
        }
        x_right -= bw + 4.0;
    }
    if job.is_active() {
        let bw = btn_label_width(ui, "CANCELAR", 9.0);
        let r = Rect::from_min_size(Pos2::new(x_right - bw, btn_y), Vec2::new(bw, btn_h));
        if btn_at(ui, r, "CANCELAR", BtnKind::Danger, true, false, 9.0)
            .on_hover_text("Cancelar la descarga")
            .clicked()
        {
            result = Some(DlAction::Cancel(job.id));
        }
        x_right -= bw + 4.0;
    }
    let _ = x_right;

    // ---- título y objetivo
    draw_text(
        &p,
        Rect::from_min_size(
            Pos2::new(left, top + 34.0),
            Vec2::new(right - left, 21.0),
        ),
        &job.display_title,
        display(13.5),
        TEXT,
        Align2::LEFT_CENTER,
    );
    let target_txt = format!("#{} · {}", job.id, job.target);
    draw_text(
        &p,
        Rect::from_min_size(
            Pos2::new(left, top + 55.0),
            Vec2::new(right - left, 14.0),
        ),
        &target_txt,
        mono(9.0),
        DIM,
        Align2::LEFT_CENTER,
    );

    // ---- barra de progreso
    let bar_rect = Rect::from_min_size(
        Pos2::new(left, top + 75.0),
        Vec2::new((right - left).max(40.0), 7.0),
    );
    let frac = match job.status {
        DownloadStatus::Completed | DownloadStatus::Failed(_) => 1.0,
        DownloadStatus::Queued | DownloadStatus::Cancelled => job.progress_fraction(),
        DownloadStatus::Running => job.progress_fraction(),
    };
    let fill = match job.status {
        DownloadStatus::Failed(_) => CORAL,
        DownloadStatus::Cancelled => MUTED,
        DownloadStatus::Queued => CYAN,
        DownloadStatus::Running | DownloadStatus::Completed => LIME,
    };
    draw_progress(&p, bar_rect, frac, fill, BG_DEEP, Some(Stroke::new(1.0_f32, LINE_DIM)));

    // ---- estadísticas / error
    let info_rect = Rect::from_min_size(
        Pos2::new(left, top + 88.0),
        Vec2::new((right - left).max(40.0), info_h),
    );
    match &job.status {
        DownloadStatus::Queued => {
            let txt = job
                .error
                .clone()
                .unwrap_or_else(|| "En cola · esperando turno…".to_string());
            draw_text(&p, info_rect, &txt, mono(9.0), CYAN, Align2::LEFT_CENTER);
        }
        DownloadStatus::Running => {
            let total_txt = if job.total_bytes > 0 {
                fmt_bytes(job.total_bytes)
            } else {
                "?".to_string()
            };
            let eta_txt = job
                .eta_secs
                .map(fmt_eta)
                .unwrap_or_else(|| "--:--".to_string());
            let txt = format!(
                "{} / {} · {} · ETA {}",
                fmt_bytes(job.downloaded_bytes),
                total_txt,
                fmt_speed(job.speed_bps),
                eta_txt
            );
            draw_text(&p, info_rect, &txt, mono(9.0), MUTED, Align2::LEFT_CENTER);
        }
        DownloadStatus::Completed => {
            let txt = format!(
                "{} · importando a la biblioteca…",
                fmt_bytes(job.total_bytes)
            );
            draw_text(&p, info_rect, &txt, mono(9.0), MUTED, Align2::LEFT_CENTER);
        }
        DownloadStatus::Failed(msg) => {
            let clipped = p.with_clip_rect(info_rect.intersect(ui.clip_rect()));
            let galley = galley_wrapped(&clipped, msg, body(11.0), CORAL, info_rect.width());
            clipped.galley(info_rect.min, galley, CORAL);
        }
        DownloadStatus::Cancelled => {
            draw_text(
                &p,
                info_rect,
                "Cancelada por el usuario · puedes reintentarla",
                mono(9.0),
                MUTED,
                Align2::LEFT_CENTER,
            );
        }
    }

    result
}
