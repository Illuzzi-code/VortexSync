//! Panel derecho con pestañas: LETRAS (letras sincronizadas en tiempo real), YOUTUBE
//! (búsqueda con miniaturas) y DESCARGAS.

use crate::app::VortexApp;
use crate::model::RightTab;
use crate::ui::theme;
use crate::ui::widgets::{btn_with, BtnKind};
use crate::ui::{downloads_panel, lyrics_panel, search_panel};
use eframe::egui::{Context, Stroke, Ui};

pub fn show(app: &mut VortexApp, ctx: &Context, ui: &mut Ui) {
    let active = app.jobs.iter().filter(|j| j.is_active()).count();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if btn_with(
            ui,
            "LETRAS",
            BtnKind::Secondary,
            true,
            app.right_tab == RightTab::Lyrics,
            31.0,
            11.5,
        )
        .clicked()
        {
            app.right_tab = RightTab::Lyrics;
        }
        if btn_with(
            ui,
            "YOUTUBE",
            BtnKind::Secondary,
            true,
            app.right_tab == RightTab::Youtube,
            31.0,
            11.5,
        )
        .on_hover_text("Buscar en YouTube y ver miniaturas y datos antes de descargar")
        .clicked()
        {
            app.right_tab = RightTab::Youtube;
        }
        let dl_label = if active > 0 {
            format!("DESCARGAS · {active}")
        } else {
            "DESCARGAS".to_string()
        };
        if btn_with(
            ui,
            &dl_label,
            BtnKind::Secondary,
            true,
            app.right_tab == RightTab::Downloads,
            31.0,
            11.5,
        )
        .clicked()
        {
            app.right_tab = RightTab::Downloads;
        }
    });
    ui.add_space(8.0);
    let top = ui.cursor().top();
    let x_range = ui.max_rect().x_range();
    ui.painter()
        .hline(x_range, top, Stroke::new(1.0_f32, theme::LINE_DIM));
    ui.add_space(8.0);

    match app.right_tab {
        RightTab::Lyrics => lyrics_panel::show(app, ctx, ui),
        RightTab::Youtube => search_panel::show(app, ctx, ui),
        RightTab::Downloads => downloads_panel::show(app, ctx, ui),
    }
}
