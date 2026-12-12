use egui::{Key, Modifiers, RichText};

use super::{OvTheme, inspection::InspectorObject};
use crate::activity::ResourceRef;

struct Field {
    label: String,
    value: String,
    key: Option<(Key, &'static str)>,
}

pub struct CopyPicker {
    name: String,
    fields: Vec<Field>,
    selected: usize,
}

impl CopyPicker {
    pub fn new(resource: &ResourceRef, object: InspectorObject) -> Self {
        let mut picker = Self {
            name: resource.name.clone(),
            fields: Vec::new(),
            selected: 0,
        };

        picker.push("Name", &resource.name, Some((Key::N, "n")));

        if let Some(namespace) = &resource.namespace {
            picker.push("Namespace", namespace, Some((Key::S, "s")));
        }

        picker.push("UID", &resource.uid, Some((Key::U, "u")));
        if let Some(version) = &resource.resource_version {
            picker.push("Resource version", version, Some((Key::V, "v")));
        }

        for (label, value) in object.properties {
            let key = match label.as_str() {
                "Node" => Some((Key::O, "o")),
                "Image" | "Images" => Some((Key::I, "i")),
                _ => None,
            };
            picker.push(&label, &value, key);
        }

        picker.push("Status", &object.status, None);
        picker
    }

    fn push(&mut self, label: &str, value: &str, key: Option<(Key, &'static str)>) {
        if value.trim().is_empty()
            || value == "—"
            || value == "Not specified"
            || self.fields.iter().any(|f| f.label == label && f.value == value)
        {
            return;
        }
        let key = key
            .filter(|(key, _)| !self.fields.iter().any(|f| f.key.is_some_and(|(k, _)| k == *key)));
        self.fields.push(Field {
            label: label.into(),
            value: value.into(),
            key,
        });
    }

    /// Returns (dismiss, copied field label). All keyboard input is scoped to this modal.
    pub fn show(&mut self, ctx: &egui::Context, theme: &OvTheme) -> (bool, Option<String>) {
        if self.fields.is_empty() {
            return (true, None);
        }
        let mut activate = None;
        let mut moved = false;
        let mut cancel = false;

        ctx.input_mut(|input| {
            cancel = input.consume_key(Modifiers::NONE, Key::Escape);
            if input.consume_key(Modifiers::NONE, Key::J)
                || input.consume_key(Modifiers::NONE, Key::ArrowDown)
            {
                self.selected = (self.selected + 1).min(self.fields.len() - 1);
                moved = true;
            }

            if input.consume_key(Modifiers::NONE, Key::K)
                || input.consume_key(Modifiers::NONE, Key::ArrowUp)
            {
                self.selected = self.selected.saturating_sub(1);
                moved = true;
            }

            if input.consume_key(Modifiers::NONE, Key::Enter) {
                activate = Some(self.selected);
            }

            for (index, field) in self.fields.iter().enumerate() {
                if let Some((key, _)) = field.key {
                    if input.consume_key(Modifiers::NONE, key) {
                        activate = Some(index);
                        break;
                    }
                }
            }
        });

        egui::Modal::new(egui::Id::new("resource_copy_picker"))
            .frame(super::layout::browser_frame(theme).inner_margin(egui::Margin::same(16)))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() * 0.85).min(560.0));
                ui.horizontal(|ui| {
                    ui.heading("Copy resource value");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            cancel = true;
                        }
                    });
                });

                ui.add(egui::Label::new(RichText::new(&self.name).color(theme.muted)).truncate());
                ui.separator();

                egui::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() * 0.55).max(80.0))
                    .show(ui, |ui| {
                        for (index, field) in self.fields.iter().enumerate() {
                            let response = ui.add_sized(
                                [ui.available_width(), 46.0],
                                egui::Button::new("").fill(if index == self.selected {
                                    theme.selection
                                } else {
                                    theme.bg
                                }),
                            );
                            let rect = response.rect;
                            let painter =
                                ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                            let text_left = rect.left() + 44.0;

                            if let Some((_, key)) = field.key {
                                let cap = egui::Rect::from_center_size(
                                    egui::pos2(rect.left() + 21.0, rect.center().y),
                                    egui::vec2(24.0, 24.0),
                                );
                                painter.rect_filled(cap, 2.0, theme.bg);
                                painter.rect_stroke(
                                    cap,
                                    2.0,
                                    egui::Stroke::new(1.0, theme.card_border),
                                    egui::StrokeKind::Inside,
                                );
                                painter.text(
                                    cap.center(),
                                    egui::Align2::CENTER_CENTER,
                                    key,
                                    egui::FontId::monospace(12.0),
                                    theme.value,
                                );
                            }

                            let text_clip = egui::Rect::from_min_max(
                                egui::pos2(text_left, rect.top()),
                                egui::pos2((rect.right() - 34.0).max(text_left), rect.bottom()),
                            );

                            let text_painter =
                                painter.with_clip_rect(text_clip.intersect(ui.clip_rect()));

                            let preview = field.value.replace(['\n', '\r'], " ");

                            text_painter.text(
                                egui::pos2(text_left, rect.top() + 7.0),
                                egui::Align2::LEFT_TOP,
                                &field.label,
                                egui::FontId::proportional(13.0),
                                theme.title,
                            );

                            text_painter.text(
                                egui::pos2(text_left, rect.top() + 24.0),
                                egui::Align2::LEFT_TOP,
                                &preview,
                                egui::FontId::monospace(12.0),
                                theme.muted,
                            );

                            let center = egui::pos2(rect.right() - 18.0, rect.center().y);
                            let stroke = egui::Stroke::new(1.2, theme.muted);
                            let back = egui::Rect::from_center_size(
                                center - egui::vec2(2.0, 2.0),
                                egui::vec2(10.0, 12.0),
                            );

                            let front = egui::Rect::from_center_size(
                                center + egui::vec2(2.0, 2.0),
                                egui::vec2(10.0, 12.0),
                            );

                            painter.rect_stroke(back, 1.0, stroke, egui::StrokeKind::Inside);
                            painter.rect_filled(
                                front,
                                1.0,
                                if index == self.selected {
                                    theme.selection
                                } else {
                                    theme.bg
                                },
                            );

                            painter.rect_stroke(front, 1.0, stroke, egui::StrokeKind::Inside);
                            response.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::Button,
                                    ui.is_enabled(),
                                    &field.label,
                                )
                            });

                            if moved && index == self.selected {
                                response.scroll_to_me(None);
                            }

                            if response.clicked() {
                                activate = Some(index);
                            }

                            let preview_width = text_painter
                                .layout_no_wrap(preview, egui::FontId::monospace(12.0), theme.muted)
                                .size()
                                .x;

                            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                            if preview_width > text_clip.width() || field.value.contains('\n') {
                                response.on_hover_text(&field.value);
                            }
                        }
                    });

                ui.separator();
                ui.label(
                    RichText::new("j/k or arrows Navigate  /  Enter Copy  /  Esc Close")
                        .size(11.0)
                        .color(theme.muted),
                );
            });

        if cancel {
            return (true, None);
        }

        if let Some(field) = activate.and_then(|index| self.fields.get(index)) {
            ctx.copy_text(field.value.clone());
            return (true, Some(field.label.clone()));
        }

        (false, None)
    }
}
