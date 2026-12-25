//! Biblioteca local indexada: búsqueda instantánea, filtros y lista virtualizada con
//! miniaturas perezosas (LRU en memoria + caché en disco).

use crate::app::VortexApp;
use crate::model::{LibraryFilter, LyricsBadge, Track, TrackSource};
use crate::ui::theme::*;
use crate::ui::widgets::*;
use crate::util::{fmt_time, initials_of};
use eframe::egui::{self, Align2, Color32, Context, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

const ROW_H: f32 = 66.0;

enum RowAction {
    Play(i64),
    Manual(i64),
    Remove(i64),
}

/// Dibuja el panel completo de la biblioteca.
pub fn show(app: &mut VortexApp, ctx: &Context, ui: &mut Ui) {
    let mut scan_req = false;
    let mut clear_filters = false;
    let mut open_downloads = false;
    let mut open_youtube = false;
    let mut open_settings = false;

    // ---------------------------------------------------------------- cabecera
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("BIBLIOTECA")
                .font(display(19.0))
                .color(TEXT),
        );
        ui.label(
            egui::RichText::new(format!("{:02}", app.filtered.len()))
                .font(mono(12.0))
                .color(LIME),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if btn_with(ui, "REESCANEAR", BtnKind::Secondary, true, false, 27.0, 10.0)
                .on_hover_text("Buscar archivos nuevos en la carpeta de biblioteca")
                .clicked()
            {
                scan_req = true;
            }
        });
    });

    ui.add_space(2.0);
    let search_resp = text_input(
        ui,
        ui.available_width(),
        &mut app.lib_search,
        "Buscar: título, artista, álbum…",
        34.0,
        13.0,
    );
    if search_resp.changed() {
        app.rebuild_filtered();
    }

    ui.add_space(3.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
        for f in LibraryFilter::ALL {
            let selected = app.lib_filter == f;
            if btn_with(ui, f.label(), BtnKind::Ghost, true, selected, 27.0, 10.0).clicked() && !selected
            {
                app.lib_filter = f;
                app.rebuild_filtered();
            }
        }
    });

    let stats = if app.tracks.is_empty() {
        "índice vacío".to_string()
    } else if app.filtered.len() == app.tracks.len() {
        format!("{} pista(s) en el índice", app.tracks.len())
    } else {
        format!("{} visibles de {} en el índice", app.filtered.len(), app.tracks.len())
    };
    fill_label(ui, &stats, mono(10.0), DIM, 16.0);
    ui.add_space(2.0);
    separator(ui, LINE_DIM);
    ui.add_space(6.0);

    // ---------------------------------------------------------------- estados vacíos
    if app.tracks.is_empty() {
        ui.add_space(26.0);
        ui.vertical_centered(|ui| {
            ui.label(
                egui::RichText::new("NADA POR AQUÍ")
                    .font(display(18.0))
                    .color(MUTED),
            );
        });
        ui.add_space(4.0);
        paragraph(
            ui,
            "La biblioteca está vacía. Suelta archivos de audio o video en la ventana, o descarga algo desde YouTube.",
            MUTED,
        );
        ui.add_space(12.0);
        ui.vertical_centered(|ui| {
            if btn_with(ui, "BUSCAR EN YOUTUBE", BtnKind::Primary, true, false, 34.0, 12.0).clicked() {
                open_youtube = true;
            }
            if btn_with(ui, "IR A DESCARGAS", BtnKind::Secondary, true, false, 32.0, 11.0).clicked() {
                open_downloads = true;
            }
            if btn_with(ui, "REESCANEAR CARPETA", BtnKind::Secondary, true, false, 32.0, 11.0).clicked() {
                scan_req = true;
            }
            if btn_with(ui, "ABRIR AJUSTES", BtnKind::Ghost, true, false, 30.0, 10.5).clicked() {
                open_settings = true;
            }
        });
        ui.add_space(8.0);
        fill_label(
            ui,
            &format!("Carpeta: {}", app.config.library_dir.display()),
            mono(9.5),
            DIM,
            15.0,
        );
    } else if app.filtered.is_empty() {
        ui.add_space(26.0);
        ui.vertical_centered(|ui| {
            ui.label(
                egui::RichText::new("SIN RESULTADOS")
                    .font(display(18.0))
                    .color(MUTED),
            );
        });
        ui.add_space(4.0);
        paragraph(
            ui,
            "Ninguna pista coincide con la búsqueda o el filtro activo. Prueba con otras palabras o quita el filtro.",
            MUTED,
        );
        ui.add_space(12.0);
        ui.vertical_centered(|ui| {
            if btn_with(ui, "LIMPIAR FILTROS", BtnKind::Secondary, true, false, 32.0, 11.0).clicked() {
                clear_filters = true;
            }
        });
    } else {
        // ---------------------------------------------------------------- lista virtualizada
        let total_rows = app.filtered.len();
        let mut pending: Option<RowAction> = None;
        let mut row_pending: Option<RowAction> = None;
        let available_h = ui.available_height().max(120.0);

        egui::ScrollArea::vertical()
            .id_salt("vx-library-scroll")
            .auto_shrink([false, false])
            .max_height(available_h)
            .show_rows(ui, ROW_H, total_rows, |ui, range| {
                for row in range {
                    let Some(&idx) = app.filtered.get(row) else {
                        continue;
                    };
                    let Some(track) = app.tracks.get(idx).cloned() else {
                        continue;
                    };
                    let is_current = app.current_track_id == Some(track.id);
                    if let Some(act) = draw_row(app, ctx, ui, &track, is_current) {
                        row_pending = Some(act);
                    }
                }
            });
        if let Some(act) = row_pending {
            pending = Some(act);
        }

        ui.add_space(4.0);
        fill_label(
            ui,
            "Clic: reproducir · clic derecho: más acciones · suelta archivos para indexar",
            mono(9.0),
            DIM,
            14.0,
        );

        match pending {
            Some(RowAction::Play(id)) => app.play_track_id(id, ctx),
            Some(RowAction::Manual(id)) => app.open_manual_search(Some(id)),
            Some(RowAction::Remove(id)) => app.remove_track_from_index(id, ctx),
            None => {}
        }
    }

    if scan_req {
        app.rescan_library();
        app.push_toast("Reescaneando la biblioteca…", crate::app::ToastLevel::Info);
    }
    if clear_filters {
        app.lib_search.clear();
        app.lib_filter = LibraryFilter::All;
        app.rebuild_filtered();
    }
    if open_downloads {
        app.right_tab = crate::model::RightTab::Downloads;
    }
    if open_youtube {
        app.right_tab = crate::model::RightTab::Youtube;
    }
    if open_settings {
        app.settings_open = true;
    }
}

fn paragraph(ui: &mut Ui, text: &str, color: Color32) {
    ui.vertical_centered(|ui| {
        ui.add(
            egui::Label::new(
                egui::RichText::new(text)
                    .font(body(12.5))
                    .color(color),
            )
            .wrap(),
        );
    });
}

fn badge_at(p: &egui::Painter, x: &mut f32, y: f32, text: &str, fg: Color32, bg: Color32) {
    let r = draw_badge(p, Pos2::new(*x, y), text, fg, bg, 8.5);
    *x = r.right() + 4.0;
}

/// Pinta una fila de pista; devuelve la acción si el usuario interactuó con ella.
fn draw_row(
    app: &mut VortexApp,
    ctx: &Context,
    ui: &mut Ui,
    track: &Track,
    is_current: bool,
) -> Option<RowAction> {
    let w = ui.available_width().max(80.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter().clone();
    let hovered = resp.hovered();

    let row_box = rect.shrink2(Vec2::new(0.0, 2.0));
    let bg = if is_current {
        PANEL_HI
    } else if hovered {
        Color32::from_rgb(0x21, 0x21, 0x2B)
    } else {
        PANEL
    };
    p.rect_filled(row_box, CR0, bg);
    if is_current {
        p.rect_filled(
            Rect::from_min_size(row_box.min, Vec2::new(3.0, row_box.height())),
            CR0,
            LIME,
        );
        p.rect_stroke(row_box, CR0, Stroke::new(1.0_f32, LINE_DIM), StrokeKind::Inside);
    } else if hovered {
        p.rect_stroke(row_box, CR0, Stroke::new(1.0_f32, LINE_DIM), StrokeKind::Inside);
    }

    // Miniatura perezosa 48x48.
    let thumb = Rect::from_min_size(Pos2::new(row_box.left() + 8.0, row_box.top() + 7.0), Vec2::splat(48.0));
    p.rect_filled(thumb, CR0, BG_DEEP);
    if let Some(tex) = app.thumb_tex(ctx, track) {
        draw_image(&p, thumb, tex.id, tex.size, ImgFit::Cover);
    } else {
        draw_text(
            &p,
            thumb,
            &initials_of(&track.title),
            display(16.0),
            LINE_DIM,
            Align2::CENTER_CENTER,
        );
    }
    p.rect_stroke(
        thumb,
        CR0,
        Stroke::new(1.0_f32, if is_current { LIME } else { LINE_DIM }),
        StrokeKind::Inside,
    );

    // Bloque de texto.
    let tx = thumb.right() + 10.0;
    let right = row_box.right() - 7.0;
    let dur_w = 46.0;
    let title_w = (right - tx - dur_w - 4.0).max(40.0);
    draw_text(
        &p,
        Rect::from_min_size(Pos2::new(tx, row_box.top() + 6.0), Vec2::new(title_w, 21.0)),
        &track.title,
        display(14.0),
        if is_current { LIME } else { TEXT },
        Align2::LEFT_CENTER,
    );
    draw_text(
        &p,
        Rect::from_min_size(
            Pos2::new(right - dur_w, row_box.top() + 6.0),
            Vec2::new(dur_w, 21.0),
        ),
        &fmt_time(track.duration_secs()),
        mono(11.0),
        MUTED,
        Align2::RIGHT_CENTER,
    );
    let sub = format!("{} · {}", track.artist_display(), track.album_display());
    draw_text(
        &p,
        Rect::from_min_size(
            Pos2::new(tx, row_box.top() + 27.0),
            Vec2::new((right - tx).max(40.0), 15.0),
        ),
        &sub,
        body(11.5),
        MUTED,
        Align2::LEFT_CENTER,
    );

    // Badges: letra, tipo, origen.
    let mut bx = tx;
    let by = row_box.top() + 45.0;
    match track.lyrics_badge {
        LyricsBadge::Synced => badge_at(&p, &mut bx, by, "LYR", BLACK, LIME),
        LyricsBadge::Plain => badge_at(&p, &mut bx, by, "TXT", BLACK, CYAN),
        LyricsBadge::Instrumental => badge_at(&p, &mut bx, by, "INST", BLACK, MAGENTA),
        LyricsBadge::Unknown => {}
    }
    if track.has_video {
        badge_at(&p, &mut bx, by, "VIDEO", TEXT, PANEL_HOVER);
    } else {
        badge_at(&p, &mut bx, by, "AUDIO", MUTED, BG_DEEP);
    }
    if track.source == TrackSource::YouTube {
        badge_at(&p, &mut bx, by, "YT", BLACK, CORAL);
    }

    // Menú contextual.
    let mut action: Option<RowAction> = None;
    let id = track.id;
    resp.context_menu(|ui| {
        ui.set_min_width(220.0);
        ui.label(
            egui::RichText::new(&track.title)
                .font(display(12.0))
                .color(LIME),
        );
        ui.separator();
        if btn_with(ui, "REPRODUCIR", BtnKind::Primary, true, false, 30.0, 11.0).clicked() {
            action = Some(RowAction::Play(id));
            ui.close_menu();
        }
        if btn_with(ui, "BUSCAR LETRA…", BtnKind::Secondary, true, false, 30.0, 11.0).clicked() {
            action = Some(RowAction::Manual(id));
            ui.close_menu();
        }
        if btn_with(ui, "QUITAR DEL ÍNDICE", BtnKind::Danger, true, false, 30.0, 11.0).clicked() {
            action = Some(RowAction::Remove(id));
            ui.close_menu();
        }
        ui.label(
            egui::RichText::new("Quitar del índice no borra el archivo del disco.")
                .font(mono(9.0))
                .color(DIM),
        );
    });

    if action.is_none() && resp.clicked() {
        action = Some(RowAction::Play(id));
    }
    action
}
