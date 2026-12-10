use egui::{RichText, Ui};

use crate::{
    app::{app::AppState, state::BackendCommand},
    setup::{ConfigLoadType, SetupView, state::SelectedLogType},
    ui::{Button, colors, themes::FluxionTheme},
};

pub struct ConfigSourceApp {
    selected: SelectedLogType,
    file_path: String,
    yaml_content: String,
    pub result: Option<ConfigLoadType>,
}

impl ConfigSourceApp {
    pub fn new(result: Option<ConfigLoadType>) -> Self {
        Self {
            selected: SelectedLogType::Local,
            file_path: String::new(),
            yaml_content: String::new(),
            result,
        }
    }

    fn is_valid(&self) -> bool {
        match self.selected {
            SelectedLogType::Local | SelectedLogType::LoadFromEnv => true,
            SelectedLogType::LoadFromFile => !self.file_path.trim().is_empty(),
            SelectedLogType::LoadFromYaml => !self.yaml_content.trim().is_empty(),
        }
    }

    fn build(&self) -> ConfigLoadType {
        match self.selected {
            SelectedLogType::Local => ConfigLoadType::Local,
            SelectedLogType::LoadFromEnv => ConfigLoadType::LoadFromEnv,
            SelectedLogType::LoadFromFile => {
                ConfigLoadType::LoadFromFile(self.file_path.trim().to_string())
            }
            SelectedLogType::LoadFromYaml => {
                ConfigLoadType::LoadFromYaml(self.yaml_content.trim().to_string())
            }
        }
    }

    fn status_text(&self) -> String {
        match self.selected {
            SelectedLogType::Local => "Reading from this machine's default kubeconfig".into(),
            SelectedLogType::LoadFromEnv => "Reading from the path in $KUBECONFIG".into(),
            SelectedLogType::LoadFromFile => {
                if self.file_path.trim().is_empty() {
                    "Enter a file path to continue".into()
                } else {
                    self.file_path.trim().to_string()
                }
            }
            SelectedLogType::LoadFromYaml => {
                if self.yaml_content.trim().is_empty() {
                    "Paste kubeconfig YAML to continue".into()
                } else {
                    format!("Inline YAML · {} chars", self.yaml_content.trim().len())
                }
            }
        }
    }

    fn row(
        &mut self,
        ui: &mut egui::Ui,
        theme: &FluxionTheme,
        variant: SelectedLogType,
        icon: &str,
        name: &str,
        desc: &str,
    ) {
        let selected = self.selected == variant;
        let width = ui.available_width();

        let mut height = 52.0;

        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());

        ui.painter()
            .rect_filled(rect, 0.0, if selected { theme.bg_sunk } else { theme.bg });

        ui.painter().rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(1.0, theme.line),
            egui::StrokeKind::Inside,
        );

        let inner_rect = rect.shrink2(egui::vec2(14.0, 10.0));

        ui.scope_builder(egui::UiBuilder::new().max_rect(inner_rect), |ui| {
            let row_resp = ui.horizontal(|ui| {
                let (indicator_rect, _) =
                    ui.allocate_exact_size(egui::vec2(2.0, 30.0), egui::Sense::hover());

                if selected {
                    ui.painter().rect_filled(indicator_rect, 0.0, theme.yellow);
                }

                ui.add_space(10.0);

                egui::Frame::NONE
                    .stroke(egui::Stroke::new(1.0, theme.line_dim))
                    .inner_margin(egui::Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(icon).monospace().color(if selected {
                            theme.yellow
                        } else {
                            theme.fg_dim
                        }));
                    });

                ui.add_space(10.0);

                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(name).monospace().color(if selected {
                        theme.fg
                    } else {
                        theme.fg_dim
                    }));

                    ui.label(egui::RichText::new(desc).size(11.0).color(theme.fg_faint));
                });
            });

            if selected {
                ui.add_space(6.0);
                match variant {
                    SelectedLogType::LoadFromFile => {
                        ui.add_space(6.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.file_path)
                                .hint_text("/home/vamsi/.kube/staging.yaml")
                                .desired_width(ui.available_width()),
                        );
                    }

                    SelectedLogType::LoadFromYaml => {
                        ui.add_space(6.0);
                        egui::ScrollArea::vertical()
                            .id_salt("yaml_popup_scroll")
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(&mut self.yaml_content)
                                        .font(egui::TextStyle::Monospace)
                                        .hint_text("apiVersion: v1\nkind: Config\n...")
                                        .desired_rows(20)
                                        .desired_width(f32::INFINITY),
                                );
                            });
                    }

                    _ => {}
                }
            }
        });

        let response = ui.interact(
            rect,
            ui.id().with(("config-row", name)),
            egui::Sense::click(),
        );

        if response.clicked() {
            self.selected = variant;
        }

        ui.add_space(6.0);
    }

    pub fn update(&mut self, ctx: &mut Ui, app_state: &mut AppState, theme: &FluxionTheme) {
        egui::CentralPanel::default()
            .frame(
            egui::Frame::NONE
            .fill(theme.bg)
            .inner_margin(egui::Margin::symmetric(60, 40)),
        )
            .show(ctx, |ui| {
            let content_width = 520.0_f32.min(ui.available_width());
            ui.allocate_ui_with_layout(
                egui::vec2(content_width, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("FLUXION")
                            .strong()
                            .size(12.0)
                            .color(theme.fg),
                        );

                        ui.add_space(10.0);

                        ui.label(RichText::new("SETUP").size(10.0).color(theme.fg_dim));
                    });

                    ui.allocate_ui_with_layout(
                        egui::vec2(content_width, ui.available_height()),
                        egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                            ui.add_space(28.0);

                            ui.label(
                                RichText::new("Load configuration")
                                .size(20.0)
                                .strong()
                                .color(theme.fg),
                            );

                            ui.add_space(5.0);

                            ui.label(
                                RichText::new(
                                    "Choose where Fluxion should read your kubeconfig from.",
                                )
                                .size(12.0)
                                .color(theme.fg_dim),
                            );

                            ui.add_space(24.0);

                            ui.label(
                                RichText::new("SOURCE")
                                .size(10.0)
                                .strong()
                                .color(theme.fg_faint),
                            );

                            ui.add_space(7.0);

                            self.row(
                                ui,
                                theme,
                                SelectedLogType::Local,
                                "▣",
                                "Local",
                                "Default kubeconfig on this machine",
                            );

                            self.row(
                                ui,
                                theme,
                                SelectedLogType::LoadFromEnv,
                                "$",
                                "Environment",
                                "Read the path from $KUBECONFIG",
                            );

                            self.row(
                                ui,
                                theme,
                                SelectedLogType::LoadFromFile,
                                "▤",
                                "File path",
                                "Point to a specific kubeconfig file",
                            );

                            self.row(
                                ui,
                                theme,
                                SelectedLogType::LoadFromYaml,
                                "{ }",
                                "Inline YAML",
                                "Paste kubeconfig contents directly",
                            );

                            if !app_state.setup.error.is_empty() {
                                ui.colored_label(theme.red, &app_state.setup.error);
                            }
                            ui.add_space(18.0);

                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(self.status_text())
                                    .monospace()
                                    .size(11.0)
                                    .color(theme.fg_dim),
                                );

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                        let valid = self.is_valid();

                                        if ui
                                            .add_enabled(valid, Button::new("Continue"))
                                            .clicked()
                                        {
                                            self.result = Some(self.build());
                                            if let Some(backend) = &app_state.backend_handle {
                                                match backend.commands.try_send(BackendCommand::LoadConfig(self.result.take().unwrap())) {
                                                    Ok(()) => {
                                                        app_state.setup.phase = crate::app::state::SetupPhase::ConfigLoading;
                                                        app_state.setup.config = None;
                                                        app_state.setup.error.clear();
                                                        app_state.setup_view = SetupView::ContextSelection;
                                                    }
                                                    Err(error) => {
                                                        app_state.setup.error = error.to_string();
                                                    }
                                                }
                                            }
                                        }
                                    },
                                );
                            });
                        },
                    );
                },
            );
        });
    }
}
