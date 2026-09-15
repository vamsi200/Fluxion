#![allow(unused)]

use eframe::NativeOptions;

use crate::model::Node;

pub struct AppState {
    pub node: Option<Node>,
}

impl AppState {
    pub fn app() -> eframe::Result<()> {
        let options = NativeOptions {
            viewport: egui::ViewportBuilder::default(),
            renderer: eframe::Renderer::Wgpu,
            ..Default::default()
        };

        eframe::run_ui_native("Fluxion", options, move |ctx, _frame| {
            ctx.request_repaint();
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.heading("Hello there!");
                ui.label("Lable");
            });
        })
    }
}
