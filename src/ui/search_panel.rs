//! Pestaña YOUTUBE: búsqueda real con `yt-dlp` (tarjetas con miniatura, título, canal,
//! duración y visitas) y descarga directa con el preset de calidad elegido.

use crate::app::VortexApp;
use crate::model::QualityPreset;
use crate::ui::theme::*;
use crate::ui::widgets::*;
use crate::util::{ellipsize, fmt_time, fmt_views, initials_of};
use crate::youtube::{self, YoutubeResult};
use eframe::egui::{
    self, Align2, Color32, Context, Key, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    TextureHandle, Ui, Vec2,
};

enum SearchAction {
    Download(usize),
    OpenInBrowser(usize),
    OpenSettings,
    RetrySearch,
}

const PAD: f32 = 10.0;
const BTN_H: f32 = 27.0;

fn accent_for(index: usize) -> Color32 {
    match index % 3 {
        0 => LIME,
        1 => CYAN,
        _ => MAGENTA,
    }
}

pub fn show(app: &mut VortexApp, ctx: &Context, ui: &mut Ui) {
    let mut action: Option<SearchAction> = None;
    let can_search = app.tools.yt_dlp.is_some();
    let can_download = app.tools.can_download();

    // ---------------------------------------------------------------- buscador
    let query_resp = text_input(
        ui,
        ui.available_width(),
        &mut app.yt_query,
        "Busca en YouTube: artista, canción, video…",
        36.0,
        13.0,
    );
    let mut search_req = query_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let search_label = if app.yt_loading { "BUSCANDO…" } else { "BUSCAR" };
        if btn_with(ui, search_label, BtnKind::Primary, can_search, false, 34.0, 11.5)
            .on_hover_text(if can_search {
                "Buscar en YouTube con yt-dlp (Enter en el campo también busca)"
            } else {
                "Instala yt-dlp desde Ajustes para buscar en YouTube"
            })
            .clicked()
        {
            search_req = true;
        }
        let auto_label = if app.dl_auto_play {
            "AUTOPLAY: SÍ"
        } else {
            "AUTOPLAY: NO"
        };
        if btn_with(ui, auto_label, BtnKind::Secondary, true, app.dl_auto_play, 34.0, 10.0)
            .on_hover_text("Reproducir automáticamente la pista al terminar la descarga")
            .clicked()
        {
            let next = !app.dl_auto_play;
            app.set_dl_auto_play(next);
        }
        if !app.yt_query.is_empty() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if btn_with(ui, "LIMPIAR", BtnKind::Ghost, true, false, 28.0, 9.5).clicked() {
                    app.yt_query.clear();
                }
            });
        }
    });

    // ---------------------------------------------------------------- calidad de descarga
    ui.add_space(4.0);
    ui.label(RichText::new("DESCARGAR COMO").font(mono(9.0)).color(DIM));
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
        let msg = if can_search {
            "Falta ffmpeg: puedes buscar y ver resultados, pero no descargar hasta instalarlo. Instálalo y pulsa REFRESCAR en Ajustes."
        } else {
            "Faltan yt-dlp y ffmpeg: sin ellos no se puede buscar ni descargar. Instálalos y pulsa REFRESCAR en Ajustes."
        };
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
                    action = Some(SearchAction::OpenSettings);
                }
            });
    }

    // ---------------------------------------------------------------- cabecera de resultados
    ui.add_space(8.0);
    ui.label(RichText::new("RESULTADOS").font(display(12.0)).color(TEXT));
    let (status, status_color) = if app.yt_loading {
        ("BUSCANDO EN YOUTUBE…".to_string(), CYAN)
    } else if app.yt_error.is_some() {
        ("ERROR DE BÚSQUEDA".to_string(), CORAL)
    } else if let Some(q) = app.yt_searched_query.as_ref() {
        (
            format!("{} resultado(s) · «{}»", app.yt_results.len(), ellipsize(q, 26)),
            if app.yt_results.is_empty() { MUTED } else { LIME },
        )
    } else {
        ("ESPERANDO CONSULTA".to_string(), DIM)
    };
    fill_label(ui, &status, mono(9.0), status_color, 14.0);
    ui.add_space(2.0);
    separator(ui, LINE_DIM);
    ui.add_space(6.0);

    // ---------------------------------------------------------------- cuerpo
    let max_h = ui.available_height().max(140.0);
    if app.yt_loading && app.yt_results.is_empty() {
        searching_state(ui, ctx, app.yt_query.trim());
    } else if let Some(err) = app.yt_error.clone() {
        error_state(ui, &err, can_search, &mut action);
    } else if let Some(query) = app.yt_searched_query.clone() {
        if app.yt_results.is_empty() {
            no_results_state(ui, &query);
        } else {
            let preset = app.dl_preset;
            egui::ScrollArea::vertical()
                .id_salt("vx-youtube-scroll")
                .auto_shrink([false, false])
                .max_height(max_h)
                .show(ui, |ui| {
                    for (idx, result) in app.yt_results.iter().enumerate() {
                        let key = youtube::thumb_key(&result.id);
                        let thumb = app.yt_thumbs.get(&key);
                        let thumb_failed = app.yt_thumbs_failed.contains(&key);
                        if let Some(act) = result_card(
                            ui,
                            idx,
                            result,
                            thumb,
                            thumb_failed,
                            preset,
                            can_download,
                        ) {
                            action = Some(act);
                        }
                        ui.add_space(8.0);
                    }
                });
        }
    } else {
        empty_state(ui);
    }

    // ---------------------------------------------------------------- acciones diferidas
    if search_req {
        app.run_youtube_search(ctx);
    }
    if let Some(act) = action {
        match act {
            SearchAction::Download(idx) => app.download_youtube_result(idx, ctx),
            SearchAction::OpenInBrowser(idx) => {
                if let Some(result) = app.yt_results.get(idx) {
                    ctx.open_url(egui::OpenUrl::new_tab(result.url.clone()));
                }
            }
            SearchAction::OpenSettings => app.settings_open = true,
            SearchAction::RetrySearch => app.run_youtube_search(ctx),
        }
    }
}

fn paragraph(ui: &mut Ui, text: &str, color: Color32) {
    ui.vertical_centered(|ui| {
        ui.add(
            egui::Label::new(RichText::new(text).font(body(12.5)).color(color)).wrap(),
        );
    });
}

fn empty_state(ui: &mut Ui) {
    ui.add_space(20.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new("BUSCA EN YOUTUBE").font(display(18.0)).color(MUTED));
    });
    ui.add_space(4.0);
    paragraph(
        ui,
        "Escribe el nombre de una canción, un artista o un video y pulsa BUSCAR: verás la miniatura y todos los datos de cada resultado antes de descargarlo.",
        MUTED,
    );
    ui.add_space(12.0);
    egui::Frame::new()
        .fill(PANEL_HI)
        .stroke(Stroke::new(1.0_f32, LINE_DIM))
        .corner_radius(CR0)
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.label(RichText::new("CÓMO FUNCIONA").font(display(11.5)).color(LIME));
            ui.add_space(4.0);
            for line in [
                "1. yt-dlp consulta YouTube y devuelve hasta 8 resultados.",
                "2. Cada tarjeta muestra miniatura, título, canal, duración y visitas.",
                "3. Elige el formato arriba (audio o video) y pulsa DESCARGAR en la tarjeta.",
                "4. La descarga pasa a la pestaña DESCARGAS con su progreso en tiempo real.",
            ] {
                ui.add(
                    egui::Label::new(RichText::new(line).font(body(11.5)).color(MUTED)).wrap(),
                );
                ui.add_space(2.0);
            }
        });
}

fn searching_state(ui: &mut Ui, ctx: &Context, query: &str) {
    let t = ctx.input(|i| i.time);
    let dots = ".".repeat(1 + (t * 2.5) as usize % 3);
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        ui.label(
            RichText::new("BUSCANDO EN YOUTUBE")
                .font(display(18.0))
                .color(CYAN),
        );
    });
    ui.add_space(6.0);
    paragraph(ui, &format!("«{query}»{dots}"), TEXT);
    ui.add_space(3.0);
    paragraph(
        ui,
        "yt-dlp está consultando YouTube; cada resultado aparecerá con su miniatura en cuanto llegue.",
        MUTED,
    );
}

fn error_state(ui: &mut Ui, err: &str, can_search: bool, action: &mut Option<SearchAction>) {
    ui.add_space(8.0);
    egui::Frame::new()
        .fill(PANEL_HI)
        .stroke(Stroke::new(1.5_f32, CORAL))
        .corner_radius(CR0)
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.label(RichText::new("NO SE PUDO BUSCAR").font(display(12.5)).color(CORAL));
            ui.add_space(3.0);
            ui.add(egui::Label::new(RichText::new(err).font(body(11.5)).color(TEXT)).wrap());
            ui.add_space(6.0);
            if btn_with(ui, "REINTENTAR", BtnKind::Secondary, can_search, false, 28.0, 10.0)
                .clicked()
            {
                *action = Some(SearchAction::RetrySearch);
            }
        });
}

fn no_results_state(ui: &mut Ui, query: &str) {
    ui.add_space(22.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new("SIN RESULTADOS").font(display(18.0)).color(MUTED));
    });
    ui.add_space(4.0);
    paragraph(
        ui,
        &format!(
            "Nada coincide con «{}» en YouTube. Prueba con el nombre del artista y la canción, o con otras palabras.",
            ellipsize(query, 60)
        ),
        MUTED,
    );
}

/// Pinta la tarjeta de un resultado de YouTube; devuelve la acción si se pulsó un botón.
fn result_card(
    ui: &mut Ui,
    index: usize,
    result: &YoutubeResult,
    thumb: Option<&TextureHandle>,
    thumb_failed: bool,
    preset: QualityPreset,
    can_download: bool,
) -> Option<SearchAction> {
    let p = ui.painter().clone();
    let full_w = ui.available_width().max(140.0);
    let card_w = (full_w - 4.0).max(100.0);
    let accent = accent_for(index);

    // Geometría: miniatura 16:9 a la izquierda y columna de información a la derecha.
    let content_w = card_w - PAD * 2.0;
    let thumb_w = 148.0_f32.min((content_w * 0.46).max(110.0));
    let thumb_h = (thumb_w * 9.0 / 16.0).round();
    let info_w = (content_w - thumb_w - 10.0).max(60.0);

    let title = galley_wrapped_rows(&p, &result.title, display(13.0), TEXT, info_w, 2);
    let title_h = title.size().y;
    let info_h = title_h + 2.0 + 14.0 + 14.0 + 18.0;
    let row_h = thumb_h.max(info_h);
    let card_h = PAD + row_h + 8.0 + BTN_H + PAD;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(full_w, card_h + 3.0), Sense::hover());
    let card = Rect::from_min_size(rect.min, Vec2::new(card_w, card_h));
    let hovered = ui.rect_contains_pointer(card);

    // Sombra dura + superficie + borde + barra de acento.
    if shadows_enabled() {
        p.rect_filled(card.translate(Vec2::new(4.0, 3.0)), CR0, LINE_DIM);
    }
    p.rect_filled(card, CR0, if hovered { PANEL_HOVER } else { PANEL_HI });
    p.rect_stroke(
        card,
        CR0,
        Stroke::new(1.5_f32, if hovered { accent } else { LINE_DIM }),
        StrokeKind::Inside,
    );
    p.rect_filled(
        Rect::from_min_size(card.min, Vec2::new(4.0, card_h)),
        CR0,
        accent,
    );

    let left = card.left() + PAD;
    let top = card.top() + PAD;

    // ---- miniatura
    let thumb_rect = Rect::from_min_size(Pos2::new(left, top), Vec2::new(thumb_w, thumb_h));
    p.rect_filled(thumb_rect, CR0, BG_DEEP);
    if let Some(tex) = thumb {
        draw_image(&p, thumb_rect, tex.id(), tex.size(), ImgFit::Cover);
    } else {
        draw_text(
            &p,
            thumb_rect,
            &initials_of(&result.title),
            display(24.0),
            LINE_DIM,
            Align2::CENTER_CENTER,
        );
        if thumb_failed {
            let strip = Rect::from_min_max(
                Pos2::new(thumb_rect.left(), thumb_rect.bottom() - 16.0),
                thumb_rect.max,
            );
            p.rect_filled(strip, CR0, BG_DEEP);
            draw_text(&p, strip, "SIN MINIATURA", mono(7.5), DIM, Align2::CENTER_CENTER);
        }
    }
    p.rect_stroke(
        thumb_rect,
        CR0,
        Stroke::new(1.0_f32, if hovered { accent } else { LINE_DIM }),
        StrokeKind::Inside,
    );

    if result.is_live {
        draw_badge(
            &p,
            thumb_rect.min + Vec2::new(4.0, 4.0),
            "EN VIVO",
            BLACK,
            CORAL,
            8.5,
        );
    } else if let Some(secs) = result.duration_secs {
        let label = fmt_time(secs);
        let bw = measure_display(&p, &label, 9.0) + 10.0;
        let badge = Rect::from_min_size(
            Pos2::new(thumb_rect.right() - bw - 4.0, thumb_rect.bottom() - 20.0),
            Vec2::new(bw, 16.0),
        );
        p.rect_filled(badge, CR0, BLACK);
        p.rect_stroke(badge, CR0, Stroke::new(1.0_f32, LINE_DIM), StrokeKind::Inside);
        draw_text(&p, badge, &label, display(9.0), TEXT, Align2::CENTER_CENTER);
    }

    // ---- columna de información: título, canal, visitas y formato de descarga
    let info_x = left + thumb_w + 10.0;
    let mut y = top;
    p.galley(Pos2::new(info_x, y), title, TEXT);
    y += title_h + 2.0;
    let uploader = if result.uploader.is_empty() {
        "YouTube"
    } else {
        result.uploader.as_str()
    };
    draw_text(
        &p,
        Rect::from_min_size(Pos2::new(info_x, y), Vec2::new(info_w, 14.0)),
        uploader,
        body(10.5),
        MUTED,
        Align2::LEFT_CENTER,
    );
    y += 14.0;
    let meta = match (result.is_live, result.view_count) {
        (true, Some(v)) => format!("{} espectadores", fmt_views(v)),
        (true, None) => "Transmisión en vivo".to_string(),
        (false, Some(v)) => format!("{} vistas", fmt_views(v)),
        (false, None) => "Sin datos de vistas".to_string(),
    };
    draw_text(
        &p,
        Rect::from_min_size(Pos2::new(info_x, y), Vec2::new(info_w, 14.0)),
        &meta,
        mono(9.0),
        if result.is_live { CYAN } else { DIM },
        Align2::LEFT_CENTER,
    );
    y += 14.0;
    let badge_bg = if preset.is_audio() { CYAN } else { MAGENTA };
    draw_badge(&p, Pos2::new(info_x, y), preset.label(), BLACK, badge_bg, 8.5);

    // ---- botones
    let btn_y = top + row_h + 8.0;
    let mut result_action = None;

    let dl_w = btn_label_width(ui, "DESCARGAR", 10.0);
    let dl_rect = Rect::from_min_size(Pos2::new(left, btn_y), Vec2::new(dl_w, BTN_H));
    if btn_at(ui, dl_rect, "DESCARGAR", BtnKind::Primary, can_download, false, 10.0)
        .on_hover_text(if can_download {
            format!(
                "Añadir «{}» a la cola como {}",
                ellipsize(&result.title, 44),
                preset.label()
            )
        } else {
            "Instala yt-dlp y ffmpeg para poder descargar".to_string()
        })
        .clicked()
    {
        result_action = Some(SearchAction::Download(index));
    }

    let open_w = btn_label_width(ui, "VER EN YOUTUBE", 10.0);
    let open_rect = Rect::from_min_size(
        Pos2::new(dl_rect.right() + 6.0, btn_y),
        Vec2::new(open_w, BTN_H),
    );
    if btn_at(ui, open_rect, "VER EN YOUTUBE", BtnKind::Ghost, true, false, 10.0)
        .on_hover_text("Abrir este resultado en el navegador (YouTube)")
        .clicked()
    {
        result_action = Some(SearchAction::OpenInBrowser(index));
    }

    result_action
}
