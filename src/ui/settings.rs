//! Modal de ajustes: perfiles de rendimiento, carpeta de biblioteca, herramientas
//! externas (yt-dlp / ffmpeg / mpv) y chuleta de atajos de teclado.

use crate::app::{ToastLevel, VortexApp};
use crate::config::PerformanceProfile;
use crate::ui::theme::*;
use crate::ui::widgets::*;
use eframe::egui::{
    self, Align2, Color32, Context, CursorIcon, Layout, Margin, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};

pub fn show(app: &mut VortexApp, ctx: &Context) {
    let mut close_clicked = false;
    let mut choose_profile: Option<PerformanceProfile> = None;
    let mut pick_dir = false;
    let mut rescan = false;
    let mut reload_covers = false;
    let mut refresh_tools = false;
    let mut install_ytdlp = false;

    let current_profile = app.config.profile;
    let library_dir = app.config.library_dir.display().to_string();
    let tool_rows = app.tools.status();
    let yt_present = app.tools.yt_dlp.is_some();
    let installing = app.installing_tool;
    let max_body_h = (ctx.screen_rect().height() - 250.0).clamp(220.0, 560.0);

    let modal = egui::Modal::new(egui::Id::new("vx_settings"))
        .backdrop_color(Color32::from_black_alpha(175))
        .frame(modal_frame())
        .show(ctx, |ui| {
            ui.set_width(740.0);

            // ------------------------------------------------------------ cabecera
            ui.horizontal(|ui| {
                ui.label(RichText::new("AJUSTES").font(display(24.0)).color(TEXT));
                ui.label(RichText::new("VORTEXSYNC").font(mono(10.0)).color(LIME));
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    if btn_with(ui, "CERRAR", BtnKind::Ghost, true, false, 28.0, 10.5).clicked() {
                        close_clicked = true;
                    }
                });
            });
            ui.add_space(4.0);
            separator(ui, LINE_DIM);
            ui.add_space(8.0);

            // ------------------------------------------------------------ cuerpo desplazable
            egui::ScrollArea::vertical()
                .id_salt("vx-settings-scroll")
                .max_height(max_body_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    // ---- perfiles
                    section_title(ui, "PERFIL DE RENDIMIENTO", "se aplica al instante");
                    for p in PerformanceProfile::ALL {
                        if profile_card(ui, p, current_profile == p) {
                            choose_profile = Some(p);
                        }
                        ui.add_space(6.0);
                    }
                    note(
                        ui,
                        "El perfil controla FPS de la interfaz, resolución y FPS del video, tamaño de cachés, sombras duras y workers. La concurrencia de descargas se fija al arrancar.",
                    );
                    ui.add_space(12.0);

                    // ---- biblioteca
                    section_title(ui, "BIBLIOTECA Y DESCARGAS", "carpeta local");
                    egui::Frame::new()
                        .fill(PANEL_HI)
                        .stroke(Stroke::new(1.0_f32, LINE_DIM))
                        .corner_radius(CR0)
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&library_dir).font(mono(10.5)).color(CYAN),
                                )
                                .wrap(),
                            );
                            ui.add_space(3.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(
                                        "Las descargas nuevas se guardan en esta carpeta y las pistas locales se indexan desde ella. Cambiarla no borra ningún archivo.",
                                    )
                                    .font(body(11.0))
                                    .color(MUTED),
                                )
                                .wrap(),
                            );
                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                                if btn_with(ui, "CAMBIAR CARPETA…", BtnKind::Secondary, true, false, 30.0, 11.0)
                                    .on_hover_text("Elegir otra carpeta de biblioteca y destino de descargas")
                                    .clicked()
                                {
                                    pick_dir = true;
                                }
                                if btn_with(ui, "ESCANEAR AHORA", BtnKind::Secondary, true, false, 30.0, 11.0)
                                    .on_hover_text("Buscar pistas nuevas o cambiadas en la carpeta")
                                    .clicked()
                                {
                                    rescan = true;
                                }
                                if btn_with(ui, "RECARGAR PORTADAS", BtnKind::Ghost, true, false, 30.0, 11.0)
                                    .on_hover_text("Vaciar la caché en memoria de miniaturas y portadas")
                                    .clicked()
                                {
                                    reload_covers = true;
                                }
                            });
                        });
                    ui.add_space(12.0);

                    // ---- herramientas
                    section_title(ui, "HERRAMIENTAS EXTERNAS", "yt-dlp · ffmpeg · mpv");
                    egui::Frame::new()
                        .fill(PANEL_HI)
                        .stroke(Stroke::new(1.0_f32, LINE_DIM))
                        .corner_radius(CR0)
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            for (name, ok, path) in &tool_rows {
                                ui.horizontal(|ui| {
                                    let (fg, bg) = if *ok { (BLACK, LIME) } else { (BLACK, CORAL) };
                                    ui.label(
                                        RichText::new(*name)
                                            .font(display(12.0))
                                            .color(if *ok { TEXT } else { CORAL }),
                                    );
                                    ui.label(
                                        RichText::new(if *ok { "OK" } else { "FALTA" })
                                            .font(display(9.5))
                                            .color(fg)
                                            .background_color(bg),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(path)
                                                .font(mono(10.0))
                                                .color(if *ok { MUTED } else { CORAL }),
                                        )
                                        .truncate(),
                                    );
                                });
                                ui.add_space(2.0);
                            }
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(
                                        "yt-dlp puede descargarse desde aquí (se guarda en la carpeta de datos de VortexSync). ffmpeg y mpv deben instalarse aparte y estar en el PATH, o indicarse con VORTEXSYNC_FFMPEG / VORTEXSYNC_MPV. Tras instalarlos pulsa REFRESCAR.",
                                    )
                                    .font(body(11.0))
                                    .color(MUTED),
                                )
                                .wrap(),
                            );
                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                                if btn_with(ui, "REFRESCAR", BtnKind::Secondary, true, false, 30.0, 11.0)
                                    .on_hover_text("Volver a buscar las herramientas en PATH, carpeta local y variables de entorno")
                                    .clicked()
                                {
                                    refresh_tools = true;
                                }
                                let install_label = match installing {
                                    Some(tool) => format!("INSTALANDO {tool}…"),
                                    None if yt_present => "REINSTALAR YT-DLP".to_string(),
                                    None => "INSTALAR YT-DLP".to_string(),
                                };
                                if btn_with(
                                    ui,
                                    &install_label,
                                    BtnKind::Primary,
                                    installing.is_none(),
                                    false,
                                    30.0,
                                    11.0,
                                )
                                .on_hover_text("Descarga el binario oficial de yt-dlp desde las releases de GitHub")
                                .clicked()
                                {
                                    install_ytdlp = true;
                                }
                            });
                        });
                    ui.add_space(12.0);

                    // ---- atajos
                    section_title(ui, "ATAJOS DE TECLADO", "ventana principal");
                    egui::Frame::new()
                        .fill(PANEL_HI)
                        .stroke(Stroke::new(1.0_f32, LINE_DIM))
                        .corner_radius(CR0)
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            let rows: [(&str, &str); 12] = [
                                ("ESPACIO", "Reproducir / pausar"),
                                ("← / →", "Retroceder / avanzar 5 s"),
                                ("MAYÚS + ← / →", "Pista anterior / siguiente"),
                                ("↑ / ↓", "Volumen ±5"),
                                ("V", "Ciclar vista: video → portada → letras"),
                                ("1 / 2 / 3", "Vista video / portada / letras"),
                                ("M", "Mini-reproductor siempre encima"),
                                ("H", "Modo foco (oculta paneles laterales)"),
                                ("B", "Añadir marcador en la posición actual"),
                                ("F11", "Pantalla completa"),
                                ("ESC", "Salir de pantalla completa o modo foco"),
                                ("CLIC EN LETRA", "Saltar a esa línea (letra sincronizada)"),
                            ];
                            let half = rows.len() / 2;
                            ui.columns(2, |cols| {
                                for (ci, col) in cols.iter_mut().enumerate() {
                                    col.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                                    let from = ci * half;
                                    let to = (from + half).min(rows.len());
                                    for &(key, desc) in &rows[from..to] {
                                        col.horizontal(|ui| {
                                            ui.add_sized(
                                                [112.0, 16.0],
                                                egui::Label::new(
                                                    RichText::new(key).font(mono(10.0)).color(LIME),
                                                )
                                                .truncate(),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(desc)
                                                        .font(body(11.5))
                                                        .color(MUTED),
                                                )
                                                .truncate(),
                                            );
                                        });
                                    }
                                }
                            });
                        });
                    ui.add_space(4.0);
                });

            // ------------------------------------------------------------ pie
            ui.add_space(8.0);
            separator(ui, LINE_DIM);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Los cambios se guardan automáticamente.")
                        .font(mono(9.5))
                        .color(DIM),
                );
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    if btn_with(ui, "CERRAR", BtnKind::Primary, true, false, 32.0, 12.0).clicked() {
                        close_clicked = true;
                    }
                });
            });
        });

    // ---------------------------------------------------------------- acciones diferidas
    if let Some(p) = choose_profile {
        app.set_profile(p, ctx);
    }
    if pick_dir {
        app.pick_library_dir();
    }
    if rescan {
        app.rescan_library();
        app.push_toast("Reescaneando la biblioteca…", ToastLevel::Info);
    }
    if reload_covers {
        app.clear_cover_memory();
    }
    if refresh_tools {
        app.refresh_tools(true);
    }
    if install_ytdlp {
        app.install_ytdlp();
    }
    if close_clicked || modal.should_close() {
        app.settings_open = false;
    }
}

fn section_title(ui: &mut Ui, title: &str, hint: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).font(display(14.0)).color(LIME));
        ui.label(RichText::new(hint).font(mono(9.5)).color(DIM));
    });
    ui.add_space(6.0);
}

fn note(ui: &mut Ui, text: &str) {
    ui.add(
        egui::Label::new(RichText::new(text).font(mono(9.5)).color(DIM)).wrap(),
    );
}

/// Tarjeta seleccionable para un perfil de rendimiento. Devuelve true si se pulsó.
fn profile_card(ui: &mut Ui, p: PerformanceProfile, selected: bool) -> bool {
    let pnt = ui.painter().clone();
    let w = ui.available_width().max(200.0);
    let desc_font = body(11.5);
    let info_w = (w - 34.0).max(100.0);
    let desc_h = wrapped_height(&pnt, p.description(), desc_font.clone(), MUTED, info_w);
    let h = 9.0 + 21.0 + 17.0 + desc_h + 9.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let hovered = resp.hovered();

    let accent = match p {
        PerformanceProfile::UltraLow => CYAN,
        PerformanceProfile::Balanced => LIME,
        PerformanceProfile::BrutalGpu => CORAL,
    };

    if selected && shadows_enabled() {
        pnt.rect_filled(rect.translate(Vec2::new(4.0, 4.0)), CR0, accent);
    }
    let fill = if hovered && !selected {
        PANEL_HOVER
    } else {
        PANEL_HI
    };
    pnt.rect_filled(rect, CR0, fill);
    let border = if selected {
        Stroke::new(2.0_f32, accent)
    } else if hovered {
        Stroke::new(1.5_f32, LINE)
    } else {
        Stroke::new(1.0_f32, LINE_DIM)
    };
    pnt.rect_stroke(rect, CR0, border, StrokeKind::Inside);
    pnt.rect_filled(
        Rect::from_min_size(rect.min, Vec2::new(4.0, rect.height())),
        CR0,
        accent,
    );

    let left = rect.left() + 14.0;
    let top = rect.top();
    let title_color = if selected { accent } else { TEXT };
    draw_text(
        &pnt,
        Rect::from_min_size(Pos2::new(left, top + 6.0), Vec2::new(info_w - 70.0, 22.0)),
        p.label(),
        display(15.0),
        title_color,
        Align2::LEFT_CENTER,
    );

    if selected {
        let badge_txt = "ACTIVO";
        let bw = measure_display(&pnt, badge_txt, 9.0) + 10.0;
        let badge_rect = Rect::from_min_size(
            Pos2::new(rect.right() - 12.0 - bw, top + 8.0),
            Vec2::new(bw, 18.0),
        );
        pnt.rect_filled(badge_rect, CR0, accent);
        draw_text(
            &pnt,
            badge_rect,
            badge_txt,
            display(9.0),
            BLACK,
            Align2::CENTER_CENTER,
        );
    }

    let kpi = format!(
        "UI {} FPS · VIDEO {}x{} @ {} FPS · CACHÉ {} miniaturas / {} portadas · DESCARGAS {} · SOMBRAS {}",
        p.ui_fps(),
        p.video_width(),
        p.video_height(),
        p.video_fps(),
        p.thumb_cache(),
        p.full_cache(),
        p.download_concurrency(),
        if p.hard_shadows() { "SÍ" } else { "NO" },
    );
    draw_text(
        &pnt,
        Rect::from_min_size(Pos2::new(left, top + 27.0), Vec2::new(info_w, 15.0)),
        &kpi,
        mono(9.5),
        MUTED,
        Align2::LEFT_CENTER,
    );

    draw_wrapped(
        &pnt,
        Rect::from_min_size(Pos2::new(left, top + 44.0), Vec2::new(info_w, desc_h)),
        p.description(),
        desc_font,
        if hovered || selected { TEXT } else { MUTED },
        Align2::LEFT_TOP,
    );

    resp.clicked()
}

// Asegura que los helpers de color no queden sin usar si se recortan secciones.
#[allow(dead_code)]
fn _palette_anchor() -> [Color32; 3] {
    [BG_DEEP, LINE, LIME]
}
