use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use tokio::sync::mpsc::error::TryRecvError;

use crate::{
    CONFIG_PATH,
    app::{
        app::AppState,
        state::{AppEvent, BackendCommand, SetupPhase, SetupState},
    },
    setup::{
        Config, ConfigLoadType,
        ContextStatus::{self, Unreachable},
        DiscoveredConfig, InitConfig, SetupView, construct_config, get_init_config,
        state::SelectedLogType,
        write_init_config,
    },
    ui::{Button, colors},
};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ContextSelectionResult {
    Continue { context_index: usize },
    Back,
}

pub struct ContextSelectionApp {
    selected: usize,
    result: Option<ContextSelectionResult>,
}

impl ContextSelectionApp {
    pub fn new() -> Self {
        Self {
            selected: 0,
            result: None,
        }
    }

    fn machine_path(config: &DiscoveredConfig) -> String {
        if config.init.config_paths.is_empty() {
            "~/.kube/config".to_string()
        } else {
            config.init.config_paths.join(", ")
        }
    }

    fn pill(
        ui: &mut egui::Ui,
        text: &str,
        fg: egui::Color32,
        bg: egui::Color32,
        border: egui::Color32,
    ) {
        egui::Frame::NONE
            .fill(bg)
            .stroke(egui::Stroke::new(1.0, border))
            .inner_margin(egui::Margin::symmetric(7, 1))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(text)
                        .monospace()
                        .size(10.5)
                        .strong()
                        .color(fg),
                );
            });
    }

    fn context_row(
        &mut self,
        ui: &mut egui::Ui,
        name: String,
        status_label: String,
        index: usize,
        connectable: bool,
    ) {
        let selected = connectable && self.selected == index;

        egui::Frame::NONE
            .fill(if selected { colors::BG_1 } else { colors::BG })
            .stroke(egui::Stroke::new(1.0, colors::LINE))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                let row_resp =
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(2.0, 26.0), egui::Sense::hover());
                        if selected {
                            ui.painter().rect_filled(rect, 0.0, colors::ACCENT);
                        }
                        ui.add_space(12.0);

                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(name).monospace().color(
                                if !connectable {
                                    colors::FG_3
                                } else if selected {
                                    colors::FG
                                } else {
                                    colors::FG_1
                                },
                            ));
                            ui.label(
                                egui::RichText::new(status_label)
                                    .monospace()
                                    .size(11.0)
                                    .color(colors::FG_3),
                            );
                        });

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !connectable {
                                Self::pill(
                                    ui,
                                    "unreachable",
                                    colors::FG_3,
                                    colors::BG_1,
                                    colors::LINE_2,
                                );
                            } else if selected {
                                Self::pill(
                                    ui,
                                    "selected",
                                    colors::GREEN,
                                    colors::GREEN_BG,
                                    egui::Color32::from_rgb(0x34, 0x46, 0x2f),
                                );
                            }
                        });
                    });

                if connectable {
                    if ui
                        .interact(
                            row_resp.response.rect,
                            ui.id().with(("ctx-row", index)),
                            egui::Sense::click(),
                        )
                        .clicked()
                    {
                        self.selected = index;
                    }
                }
            });
    }

    pub fn update(&mut self, ctx: &mut Ui, app_state: &mut AppState) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(colors::BG).inner_margin(egui::Margin::symmetric(60, 40)))
            .show(ctx, |ui| {

                let discovered_config = match &app_state.setup.phase {
                    SetupPhase::ConfigFailed => {
                        ui.add_space(6.0);
                        if ui
                            .add(egui::Label::new(egui::RichText::new("←  change source").monospace().size(11.0).color(colors::FG_2)).sense(egui::Sense::click()))
                            .clicked()
                        {
                            self.result = Some(ContextSelectionResult::Back);
                            app_state.setup_view = SetupView::ConfigSource;
                        }
                        ui.label(egui::RichText::new("failed").color(colors::FG_1));
                        return;

                    }
                    SetupPhase::ConfigLoaded =>  {
                        if let Some(config) = &app_state.setup.config {
                            config.clone()
                        }else {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new("Reading kubeconfig...").color(colors::FG_1));
                            return;
                        }
                    }
                    _ => {
                        return;
                    }
                };

                // brand
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("◆").color(colors::ACCENT));
                    ui.label(egui::RichText::new("fluxion").strong().color(colors::FG));
                });
                ui.add_space(14.0);

                // back link
                if ui
                    .add(egui::Label::new(egui::RichText::new("←  change source").monospace().size(11.0).color(colors::FG_2)).sense(egui::Sense::click()))
                    .clicked()
                {
                    self.result = Some(ContextSelectionResult::Back);
                    app_state.setup_view = SetupView::ConfigSource;
                }
                ui.add_space(14.0);

                // intro
                ui.label(egui::RichText::new("Start exploring").size(20.0).strong().color(colors::FG));
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "Fluxion read the kubeconfig below. Nothing is registered or connected to a Fluxion server.",
                    )
                    .color(colors::FG_1),
                );
                ui.add_space(20.0);

                // machine card
                egui::Frame::NONE
                    .fill(colors::BG_1)
                    .stroke(egui::Stroke::new(1.0, colors::LINE))
                    .inner_margin(egui::Margin::symmetric(16, 12))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            egui::Frame::NONE
                                .stroke(egui::Stroke::new(1.0, colors::LINE_2))
                                .inner_margin(egui::Margin::symmetric(6, 4))
                                .show(ui, |ui| {
                                    ui.label(egui::RichText::new("▣").monospace().color(colors::FG_2));
                                });
                            ui.add_space(12.0);

                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new("This machine").color(colors::FG));
                                ui.label(egui::RichText::new(Self::machine_path(&discovered_config)).monospace().size(11.0).color(colors::FG_3));
                            });

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                Self::pill(ui, "local", colors::FG_2, colors::BG_1, colors::LINE_2);
                            });
                        });
                    });

                ui.add_space(20.0);

                // contexts
                ui.label(egui::RichText::new("CONTEXTS").size(10.0).color(colors::FG_3));
                ui.add_space(6.0);

              for i in 0..discovered_config.init.contexts.len() {
                    let ctx = discovered_config.init.contexts.get(i).unwrap();
                    let name = ctx.name.clone();
                    match &ctx.context_status {
                        ContextStatus::Connected { version } => {
                            self.context_row(ui, name, format!("Kubernetes {version}"), i, true);
                        }
                        ContextStatus::Unreachable => {
                            self.context_row(ui, name, "unreachable".to_string(), i, false);
                        }
                    }
                }

                ui.add_space(20.0);

                // footer
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{} contexts found", discovered_config.init.contexts.len()))
                            .monospace()
                            .size(11.0)
                            .color(colors::FG_2),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(Button::new("Continue")).clicked(){
                            if let Ok(config) = construct_config(discovered_config.clone(), &discovered_config.init.contexts.get(self.selected).unwrap().name) {
                                log::info!("writing config..");
                                if write_init_config(&config).is_err() {
                                    eprintln!("failed to write to {}, returning...", CONFIG_PATH.as_path().display());
                                    return;
                                }
                                app_state.backend_handle.as_ref().unwrap().commands.try_send(BackendCommand::ReloadConfig);

                                log::info!("notified..");
                                app_state.setup_view = SetupView::Main;

                            } else {
                                eprintln!("Failed to construct config, returning...");
                                return;
                            }

                            // ctx.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                });
            });
    }
}
