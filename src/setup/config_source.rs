use egui::{RichText, Ui};

use crate::{
    app::{app::AppState, state::BackendCommand},
    setup::{ConfigLoadType, SetupView, state::SelectedLogType},
    ui::{Button, colors},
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
        variant: SelectedLogType,
        icon: &str,
        name: &str,
        desc: &str,
    ) {
        let selected = self.selected == variant;
        let width = ui.available_width();

        let mut height = 52.0;

        if selected {
            match variant {
                SelectedLogType::LoadFromFile => {
                    height += 6.0 + 24.0;
                }
                SelectedLogType::LoadFromYaml => {
                    height += 6.0 + 80.0;
                }
                _ => {}
            }
        }

        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());

        ui.painter()
            .rect_filled(rect, 0.0, if selected { colors::BG_1 } else { colors::BG });

        ui.painter().rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(1.0, colors::LINE),
            egui::StrokeKind::Inside,
        );

        let inner_rect = rect.shrink2(egui::vec2(14.0, 10.0));

        ui.scope_builder(egui::UiBuilder::new().max_rect(inner_rect), |ui| {
            ui.horizontal(|ui| {
                let (indicator_rect, _) =
                    ui.allocate_exact_size(egui::vec2(2.0, 30.0), egui::Sense::hover());

                if selected {
                    ui.painter()
                        .rect_filled(indicator_rect, 0.0, colors::ACCENT);
                }

                ui.add_space(10.0);

                egui::Frame::NONE
                    .stroke(egui::Stroke::new(1.0, colors::LINE_2))
                    .inner_margin(egui::Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(icon).monospace().color(if selected {
                            colors::ACCENT
                        } else {
                            colors::FG_2
                        }));
                    });

                ui.add_space(10.0);

                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(name).monospace().color(if selected {
                        colors::FG
                    } else {
                        colors::FG_1
                    }));

                    ui.label(egui::RichText::new(desc).size(11.0).color(colors::FG_3));
                });
            });

            if selected {
                ui.add_space(6.0);

                match variant {
                    SelectedLogType::LoadFromFile => {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.file_path)
                                .hint_text("/home/vamsi/.kube/staging.yaml")
                                .desired_width(ui.available_width()),
                        );
                    }

                    SelectedLogType::LoadFromYaml => {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.yaml_content)
                                .hint_text("apiVersion: v1\nkind: Config\n...")
                                .desired_rows(4)
                                .desired_width(ui.available_width()),
                        );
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

    pub fn update(&mut self, ctx: &mut Ui, app_state: &mut AppState) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(colors::BG)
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
                                    .color(colors::FG),
                            );

                            ui.add_space(10.0);

                            ui.label(RichText::new("SETUP").size(10.0).color(colors::FG_1));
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
                                        .color(colors::FG),
                                );

                                ui.add_space(5.0);

                                ui.label(
                                    RichText::new(
                                        "Choose where Fluxion should read your kubeconfig from.",
                                    )
                                    .size(12.0)
                                    .color(colors::FG_1),
                                );

                                ui.add_space(24.0);

                                ui.label(
                                    RichText::new("SOURCE")
                                        .size(10.0)
                                        .strong()
                                        .color(colors::FG_3),
                                );

                                ui.add_space(7.0);

                                self.row(
                                    ui,
                                    SelectedLogType::Local,
                                    "▣",
                                    "Local",
                                    "Default kubeconfig on this machine",
                                );

                                self.row(
                                    ui,
                                    SelectedLogType::LoadFromEnv,
                                    "$",
                                    "Environment",
                                    "Read the path from $KUBECONFIG",
                                );

                                self.row(
                                    ui,
                                    SelectedLogType::LoadFromFile,
                                    "▤",
                                    "File path",
                                    "Point to a specific kubeconfig file",
                                );

                                self.row(
                                    ui,
                                    SelectedLogType::LoadFromYaml,
                                    "{ }",
                                    "Inline YAML",
                                    "Paste kubeconfig contents directly",
                                );

                                ui.add_space(18.0);

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(self.status_text())
                                            .monospace()
                                            .size(11.0)
                                            .color(colors::FG_2),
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
                                                  if let Ok(_) = app_state
                                                    .backend_handle
                                                    .as_ref()
                                                    .unwrap()
                                                    .commands
                                                    .try_send(BackendCommand::LoadConfig((self.result.take().unwrap())))
                                                {
                                                    log::info!("sent config_type and changing context to ContextSelection");
                                                };

                                                app_state.setup_view = SetupView::ContextSelection;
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
