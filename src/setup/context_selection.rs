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
        Config, ConfigLoadType, ConstructConfig,
        ContextStatus::{self, Unreachable},
        DiscoveredConfig, InitConfig, SetupView, construct_config, get_init_config,
        state::SelectedLogType,
        write_init_config,
    },
    ui::{Button, ViewState, colors, themes::FluxionTheme},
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
        theme: &FluxionTheme,
        name: String,
        status_label: String,
        index: usize,
        connectable: bool,
    ) {
        let selected = connectable && self.selected == index;

        egui::Frame::NONE
            .fill(if selected { theme.bg_sunk } else { theme.bg })
            .stroke(egui::Stroke::new(1.0, theme.line))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                let row_resp =
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(2.0, 26.0), egui::Sense::hover());
                        if selected {
                            ui.painter().rect_filled(rect, 0.0, theme.yellow);
                        }
                        ui.add_space(12.0);

                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(name).monospace().color(
                                if !connectable {
                                    theme.fg_faint
                                } else if selected {
                                    theme.fg
                                } else {
                                    theme.fg_dim
                                },
                            ));
                            ui.label(
                                egui::RichText::new(status_label)
                                    .monospace()
                                    .size(11.0)
                                    .color(theme.fg_faint),
                            );
                        });

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !connectable {
                                Self::pill(
                                    ui,
                                    "unreachable",
                                    theme.fg_faint,
                                    theme.bg_raised,
                                    theme.line_dim,
                                );
                            } else if selected {
                                Self::pill(
                                    ui,
                                    "selected",
                                    theme.green,
                                    theme.green_dim,
                                    theme.line_dim,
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

    pub fn update(&mut self, ctx: &mut Ui, app_state: &mut AppState, theme: &FluxionTheme) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme.bg).inner_margin(egui::Margin::symmetric(60, 40)))
            .show(ctx, |ui| {

                let discovered_config = match &app_state.setup.phase {
                    SetupPhase::ConfigFailed => {
                        ui.add_space(6.0);
                        if ui
                            .add(egui::Label::new(egui::RichText::new("←  change source").monospace().size(11.0).color(theme.fg_dim)).sense(egui::Sense::click()))
                            .clicked()
                        {
                            self.result = Some(ContextSelectionResult::Back);
                            app_state.setup_view = SetupView::ConfigSource;
                        }
                        ui.label(egui::RichText::new("failed").color(theme.fg_dim));
                        return;

                    }
                    SetupPhase::ConfigLoaded =>  {
                        if let Some(config) = &app_state.setup.config {
                            config.clone()
                        }else {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new("Reading kubeconfig...").color(theme.fg_dim));
                            return;
                        }
                    }
                    _ => {
                        return;
                    }
                };

                // brand
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("◆").color(theme.yellow));
                    ui.label(egui::RichText::new("fluxion").strong().color(theme.fg));
                });
                ui.add_space(14.0);

                // back link
                if ui
                    .add(egui::Label::new(egui::RichText::new("←  change source").monospace().size(11.0).color(theme.fg_dim)).sense(egui::Sense::click()))
                    .clicked()
                {
                    self.result = Some(ContextSelectionResult::Back);
                    app_state.setup_view = SetupView::ConfigSource;
                }
                ui.add_space(14.0);

                // intro
                ui.label(egui::RichText::new("Start exploring").size(20.0).strong().color(theme.fg));
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "Fluxion read the kubeconfig below. Nothing is registered or connected to a Fluxion server.",
                    )
                    .color(theme.fg_dim),
                );
                ui.add_space(20.0);

                // machine card
                egui::Frame::NONE
                    .fill(theme.bg_raised)
                    .stroke(egui::Stroke::new(1.0, theme.line))
                    .inner_margin(egui::Margin::symmetric(16, 12))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            egui::Frame::NONE
                                .stroke(egui::Stroke::new(1.0, theme.line_dim))
                                .inner_margin(egui::Margin::symmetric(6, 4))
                                .show(ui, |ui| {
                                    ui.label(egui::RichText::new("▣").monospace().color(theme.fg_dim));
                                });
                            ui.add_space(12.0);

                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new("This machine").color(theme.fg));
                                ui.label(egui::RichText::new(Self::machine_path(&discovered_config)).monospace().size(11.0).color(theme.fg_faint));
                            });

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                Self::pill(ui, "local", theme.fg_dim, theme.bg_raised, theme.line_dim);
                            });
                        });
                    });

                ui.add_space(20.0);

                // contexts
                ui.label(egui::RichText::new("CONTEXTS").size(10.0).color(theme.fg_faint));
                ui.add_space(6.0);

              for i in 0..discovered_config.init.contexts.len() {
                    let ctx = discovered_config.init.contexts.get(i).unwrap();
                    let name = ctx.name.clone();
                    match &ctx.context_status {
                        ContextStatus::Connected { version } => {
                            self.context_row(ui, theme, name, format!("Kubernetes {version}"), i, true);
                        }
                        ContextStatus::Unreachable => {
                            self.context_row(ui, theme, name, "unreachable".to_string(), i, false);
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
                            .color(theme.fg_dim),
                    );

                    if let Some(backend) = &app_state.backend_handle {
                                if let Err(error) = backend.commands.try_send(
                                    BackendCommand::WriteContextInfoToDb(discovered_config.init.contexts.clone()),
                                ) {
                                    log::error!("Failed to send WriteConfig: {error}");
                                }
                            }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(Button::new("Continue")).clicked() {
                            let config = ConstructConfig {
                                discovered_config: discovered_config.clone(),
                                selected_context: discovered_config.init.contexts
                                    .get(self.selected)
                                    .unwrap()
                                    .name
                                    .clone(),
                            };

                            if let Some(backend) = &app_state.backend_handle {
                                if let Err(error) = backend.commands.try_send(
                                    BackendCommand::WriteConfig(config),
                                ) {
                                    log::error!("Failed to send WriteConfig: {error}");
                                }
                            }
                        }
                    });
                });
            });
    }
}
