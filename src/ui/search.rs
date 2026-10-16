use egui::{FontId, Key, RichText, TextEdit, Ui};

use crate::{
    activity::ResourceKind,
    app::query::{ResourceFilter, ResourceSort},
    ui::OvTheme,
};

#[derive(Debug, Default)]
pub struct ResourceSearch {
    pub term: String,
    pub sort_type: ResourceSort,
}

#[derive(Debug, Default)]
pub struct ResourceFilters {
    pub kind: Option<ResourceKind>,
    pub namespaces: Vec<String>,
    pub filter: ResourceFilter,
}

#[derive(Debug)]
pub struct SearchChanges {
    pub term: bool,
    pub sort: bool,
}

impl ResourceFilters {
    pub fn new() -> Self {
        Self {
            kind: None,
            namespaces: vec![],
            filter: ResourceFilter::None,
        }
    }

    pub fn reset(&mut self) {
        self.kind = None;
        self.namespaces = vec![];
        self.filter = ResourceFilter::None;
    }

    pub fn resource_filter_ui(
        &mut self,
        ui: &mut Ui,
        t: &OvTheme,
        namespace_names: &[String],
    ) -> bool {
        let mut changed = false;

        egui::Frame::NONE.fill(t.terminal_bg).show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
            ui.spacing_mut().interact_size.y = 29.0;
            ui.spacing_mut().button_padding = egui::vec2(8.0, 5.0);

            let visuals = ui.visuals_mut();
            visuals.override_text_color = Some(t.title);

            let border = egui::Stroke::new(1.0, t.muted.gamma_multiply(0.35));

            for widget in [
                &mut visuals.widgets.noninteractive,
                &mut visuals.widgets.inactive,
                &mut visuals.widgets.hovered,
                &mut visuals.widgets.active,
            ] {
                widget.bg_fill = t.terminal_bg;
                widget.weak_bg_fill = t.terminal_bg;
                widget.bg_stroke = border;
                widget.corner_radius = egui::CornerRadius::same(3);
                widget.fg_stroke.color = t.title;
            }

            visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, t.muted);

            visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, t.title);

            let caption = |ui: &mut Ui, text: &str| {
                ui.label(egui::RichText::new(text).size(10.0).color(t.muted));
            };

            ui.horizontal_wrapped(|ui| {
                ui.vertical(|ui| {
                    caption(ui, "Kind");

                    egui::ComboBox::from_id_salt("filter_kind")
                        .width(140.0)
                        .selected_text(
                            self.kind
                                .as_ref()
                                .map(|x| x.as_str())
                                .unwrap_or("All kinds"),
                        )
                        .show_ui(ui, |ui| {
                            changed |= ui
                                .selectable_value(&mut self.kind, None, "All kinds")
                                .changed();

                            for kind in ResourceKind::all_resource_kinds() {
                                changed |= ui
                                    .selectable_value(
                                        &mut self.kind,
                                        Some(kind.clone()),
                                        kind.as_str(),
                                    )
                                    .changed();
                            }
                        });
                });

                ui.vertical(|ui| {
                    caption(ui, "Namespaces");

                    let text = match self.namespaces.as_slice() {
                        [] => "All namespaces".to_owned(),
                        [name] => name.clone(),
                        names => format!("{} namespaces", names.len()),
                    };

                    egui::ComboBox::from_id_salt("filter_namespaces")
                        .width(180.0)
                        .selected_text(text)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(self.namespaces.is_empty(), "All namespaces")
                                .clicked()
                                && !self.namespaces.is_empty()
                            {
                                self.namespaces.clear();
                                changed = true;
                            }

                            ui.separator();

                            for name in namespace_names {
                                let mut selected = self.namespaces.contains(name);

                                if ui.checkbox(&mut selected, name).changed() {
                                    if selected {
                                        self.namespaces.push(name.clone());
                                    } else {
                                        self.namespaces.retain(|n| n != name);
                                    }

                                    changed = true;
                                }
                            }
                        });
                });

                ui.vertical(|ui| {
                    caption(ui, "Filter");

                    let is_label = matches!(&self.filter, ResourceFilter::Label { .. });

                    egui::ComboBox::from_id_salt("filter_type")
                        .width(120.0)
                        .selected_text(if is_label { "Label" } else { "No filter" })
                        .show_ui(ui, |ui| {
                            if ui.selectable_label(!is_label, "No filter").clicked() && is_label {
                                self.filter = ResourceFilter::None;
                                changed = true;
                            }

                            if ui.selectable_label(is_label, "Label").clicked() && !is_label {
                                self.filter = ResourceFilter::Label {
                                    key: String::new(),
                                    val: None,
                                };
                                changed = true;
                            }
                        });
                });

                if let ResourceFilter::Label { key, val } = &mut self.filter {
                    ui.vertical(|ui| {
                        caption(ui, "Label key");

                        changed |= ui
                            .add_sized(
                                [150.0, 29.0],
                                egui::TextEdit::singleline(key)
                                    .hint_text("app")
                                    .font(egui::FontId::monospace(12.0))
                                    .text_color(t.title)
                                    .margin(egui::Margin::symmetric(8, 6)),
                            )
                            .changed();
                    });

                    ui.vertical(|ui| {
                        caption(ui, "Label value");

                        let mut match_value = val.is_some();

                        if ui.checkbox(&mut match_value, "Match value").changed() {
                            *val = if match_value {
                                Some(String::new())
                            } else {
                                None
                            };
                            changed = true;
                        }
                    });

                    if let Some(value) = val {
                        ui.vertical(|ui| {
                            caption(ui, "Equals");

                            changed |= ui
                                .add_sized(
                                    [150.0, 29.0],
                                    egui::TextEdit::singleline(value)
                                        .hint_text("checkout")
                                        .font(egui::FontId::monospace(12.0))
                                        .text_color(t.title)
                                        .margin(egui::Margin::symmetric(8, 6)),
                                )
                                .changed();
                        });
                    }
                }

                ui.vertical(|ui| {
                    caption(ui, "");

                    if ui
                        .add_sized([60.0, 29.0], egui::Button::new("Reset"))
                        .clicked()
                    {
                        self.reset();
                        changed = true;
                    }
                });
            });
        });

        changed
    }
}

impl ResourceSearch {
    pub fn search_ui(&mut self, ui: &mut Ui, t: &OvTheme) -> SearchChanges {
        let mut changes = SearchChanges {
            term: false,
            sort: false,
        };

        let height = 32.0;
        let sort_width = 140.0;
        let gap = 8.0;

        egui::Frame::NONE.fill(t.terminal_bg).show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.spacing_mut().interact_size.y = height;
            ui.spacing_mut().button_padding = egui::vec2(10.0, 6.0);

            let visuals = ui.visuals_mut();
            visuals.override_text_color = Some(t.title);

            let border = egui::Stroke::new(1.0, t.muted.gamma_multiply(0.35));

            for widget in [
                &mut visuals.widgets.noninteractive,
                &mut visuals.widgets.inactive,
                &mut visuals.widgets.hovered,
                &mut visuals.widgets.active,
            ] {
                widget.bg_fill = t.terminal_bg;
                widget.weak_bg_fill = t.terminal_bg;
                widget.bg_stroke = border;
                widget.corner_radius = egui::CornerRadius::same(3);
                widget.fg_stroke.color = t.title;
            }

            visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, t.muted);

            visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, t.title);

            ui.horizontal(|ui| {
                let search_width = (ui.available_width() - sort_width - gap).max(0.0);

                let response = ui.add_sized(
                    [search_width, height],
                    egui::TextEdit::singleline(&mut self.term)
                        .hint_text(
                            egui::RichText::new("Name, state, node...")
                                .monospace()
                                .size(12.0)
                                .color(t.muted),
                        )
                        .font(egui::FontId::monospace(13.0))
                        .text_color(t.title)
                        .background_color(t.terminal_bg)
                        .margin(egui::Margin::symmetric(10, 7)),
                );

                changes.term |= response.changed();

                if response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    response.surrender_focus();
                }

                egui::ComboBox::from_id_salt("resource_sort")
                    .selected_text(
                        egui::RichText::new(self.sort_type.to_string())
                            .size(12.0)
                            .color(t.title),
                    )
                    .width(sort_width)
                    .show_ui(ui, |ui| {
                        changes.sort |= ui
                            .selectable_value(
                                &mut self.sort_type,
                                ResourceSort::NameAsc,
                                "Name A → Z",
                            )
                            .changed();

                        changes.sort |= ui
                            .selectable_value(
                                &mut self.sort_type,
                                ResourceSort::NameDesc,
                                "Name Z → A",
                            )
                            .changed();
                    });
            });
        });

        changes
    }
}
