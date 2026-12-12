use crate::ui::OvTheme;
use egui::{Align, Layout, Rect, RichText, Ui, UiBuilder, Vec2};

/// Shared horizontal inset for the collection and its bottom dock.
pub fn collection_margin(width: f32) -> i8 {
    if width < 650.0 {
        10
    } else if width < 900.0 {
        16
    } else {
        22
    }
}

pub fn browser_size(ctx: &egui::Context) -> Vec2 {
    let area = ctx.content_rect();
    egui::vec2(
        (area.width() * 0.95).clamp(1.0, 980.0),
        (area.height() * 0.88).clamp(1.0, 800.0),
    )
}

/// A child whose measured minimum rectangle is not propagated to its parent.
/// The caller reserves the region explicitly, so log length cannot move a divider.
pub fn region<R>(
    ui: &mut Ui,
    id: impl egui::AsIdSalt,
    rect: Rect,
    f: impl FnOnce(&mut Ui) -> R,
) -> R {
    let mut child = ui.new_child(
        UiBuilder::new().id_salt(id).max_rect(rect).layout(Layout::top_down(Align::Min)),
    );

    child.set_clip_rect(ui.clip_rect().intersect(rect));

    f(&mut child)
}

pub fn field(ui: &mut Ui, label: &str, value: &mut String, width: f32) -> bool {
    let (_, rect) = ui.allocate_space(egui::vec2(width, 48.0));

    region(ui, label, rect, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.add(egui::Label::new(RichText::new(label).size(11.0).weak()).truncate());
        ui.add_sized([width, 28.0], egui::TextEdit::singleline(value)).changed()
    })
}

pub fn short_label(value: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }

    let mut indices = value.char_indices();
    let Some((end, _)) = indices.nth(max_chars - 1) else {
        return value.to_owned();
    };

    if indices.next().is_some() {
        format!("{}…", &value[..end])
    } else {
        value.to_owned()
    }
}

pub fn field_width(ui: &Ui, count: usize) -> f32 {
    ((ui.available_width() - count.saturating_sub(1) as f32 * ui.spacing().item_spacing.x)
        / count.max(1) as f32)
        .max(1.0)
}

/// Grid cells have fixed widths and single-line previews; the full value remains accessible.
pub fn cell(ui: &mut Ui, width: f32, text: RichText) {
    cell_response(ui, width, text, false);
}

pub fn copy_cell(ui: &mut Ui, width: f32, text: RichText) {
    let value = text.text().to_owned();
    let response = cell_response(ui, width, text, true);
    super::components::copy_menu(&response, "Copy value", &value);
}

fn cell_response(ui: &mut Ui, width: f32, text: RichText, copyable: bool) -> egui::Response {
    // The parent grid sees the reserved rectangle, never the label's natural size.
    let (_, rect) = ui.allocate_space(egui::vec2(width.max(1.0), 28.0));
    let mut child =
        ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    child.set_clip_rect(ui.clip_rect().intersect(rect));

    let label = egui::Label::new(text).truncate();

    if copyable {
        child.add_sized(rect.size(), label.sense(egui::Sense::click()))
    } else {
        child.add(label)
    }
}

pub fn status(ui: &mut Ui, t: &OvTheme, message: &str, error: bool) {
    let text = RichText::new(if message.is_empty() { "Ready" } else { message })
        .size(11.0)
        .color(if error { t.err } else { t.muted });
    let response = cell_response(ui, ui.available_width().max(1.0), text, error);
    if error && !message.is_empty() {
        response.on_hover_text(message).context_menu(|ui| {
            if ui.button("Copy error").clicked() {
                ui.ctx().copy_text(message.to_owned());
                ui.close();
            }
        });
    }
}

pub fn section(ui: &mut Ui, t: &OvTheme, content: impl FnOnce(&mut Ui)) {
    egui::Frame::NONE
        .fill(t.background())
        .stroke(egui::Stroke::new(1.0, t.card_border))
        .corner_radius(5)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().max(1.0));
            content(ui);
        });
}

/// Layout identical label/input pairs in a responsive grid, keeping every label
/// above its corresponding input instead of letting a long label expand the row.
pub fn fields<const N: usize>(ui: &mut Ui, mut fields: [(&str, &mut String); N]) -> bool {
    if N == 0 {
        return false;
    }

    let columns =
        responsive_columns(ui.available_width(), N.min(3), 188.0, ui.spacing().item_spacing.x);
    let width = field_width(ui, columns);
    let mut changed = false;

    for row in fields.chunks_mut(columns) {
        ui.horizontal(|ui| {
            for (label, value) in row {
                changed |= field(ui, *label, &mut **value, width);
            }
        });
    }
    changed
}

pub fn responsive_columns(available: f32, count: usize, minimum: f32, gap: f32) -> usize {
    (((available + gap) / (minimum + gap)).floor() as usize).clamp(1, count.max(1))
}

/// Keep data columns usable on narrow viewports. Distribute spare space without
/// measuring resource names or other live data. Narrow viewports scroll horizontally.
pub fn table_widths<const N: usize>(available: f32, minimums: [f32; N], gap: f32) -> [f32; N] {
    let minimum: f32 = minimums.iter().sum();
    let usable = (available - gap * N.saturating_sub(1) as f32).max(minimum);
    minimums.map(|width| width * usable / minimum.max(1.0))
}

/// Fixed, centered dialog chrome following the HTML's history dialog.
pub fn browser_frame(t: &OvTheme) -> egui::Frame {
    egui::Frame::NONE
        .fill(t.card_bg)
        .stroke(egui::Stroke::new(1.0, t.card_border))
        .corner_radius(8)
        .shadow(egui::Shadow {
            offset: [0, 12],
            blur: 36,
            spread: 0,
            color: egui::Color32::from_black_alpha(150),
        })
}

pub fn browser_header(
    ui: &mut Ui,
    t: &OvTheme,
    title: &str,
    context: &str,
    subtitle: &str,
    open: &mut bool,
    refresh: Option<(&mut bool, bool)>,
) {
    let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width().max(1.0), 68.0));
    let content = rect.shrink2(egui::vec2(18.0, 8.0));

    region(ui, "browser_header", content, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
        ui.horizontal(|ui| {
            let controls = if refresh.is_some() { 112.0 } else { 32.0 };
            cell(
                ui,
                (ui.available_width() - controls - 8.0).max(1.0),
                RichText::new(title).size(17.0).strong().color(t.title),
            );

            if let Some((refresh, enabled)) = refresh {
                if ui
                    .add_enabled(
                        enabled,
                        egui::Button::new("Refresh").min_size(egui::vec2(72.0, 28.0)),
                    )
                    .clicked()
                {
                    *refresh = true;
                }
            }
            if super::components::close_button(ui, t, 28.0, "Close").clicked() {
                *open = false;
            }
        });

        let info = format!("{context}  ·  {subtitle}");
        ui.add(egui::Label::new(RichText::new(info).size(12.0).color(t.muted)).truncate());
    });

    ui.painter()
        .hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1.0, t.card_border));
}

/// Single-line tab strip; labels and controls never wrap into the results area.
pub fn browser_tabs(
    ui: &mut Ui,
    t: &OvTheme,
    id: impl egui::AsIdSalt,
    render: impl FnOnce(&mut Ui),
) {
    let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width().max(1.0), 42.0));

    region(ui, id, rect.shrink2(egui::vec2(12.0, 2.0)), |ui| {
        egui::ScrollArea::horizontal().auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4.0, 0.0);
                render(ui);
            });
        });
    });

    ui.painter()
        .hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1.0, t.card_border));
}

pub fn tab(ui: &mut Ui, t: &OvTheme, label: &str, selected: bool) -> egui::Response {
    tab_with_key(ui, t, label, selected, None)
}

pub fn tab_with_key(
    ui: &mut Ui,
    t: &OvTheme,
    label: &str,
    selected: bool,
    key: Option<&str>,
) -> egui::Response {
    let color = if selected { t.title } else { t.muted };
    let text =
        ui.painter()
            .layout_no_wrap(label.to_owned(), egui::FontId::proportional(12.0), color);

    let key_width = key.map_or(0.0, |key| {
        ui.painter()
            .layout_no_wrap(key.to_owned(), egui::FontId::monospace(11.0), t.value)
            .size()
            .x
            + 10.0
    });

    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(text.size().x + 22.0 + key_width, 32.0),
        egui::Sense::click(),
    );

    let fill = if selected {
        t.selection
    } else {
        super::motion::hover(&response, egui::Color32::TRANSPARENT, t.raised)
    };

    ui.painter().rect_filled(rect, 2, fill);

    super::components::focus_ring(ui, t, &response);

    if selected {
        ui.painter()
            .hline(rect.x_range(), rect.bottom() - 1.0, egui::Stroke::new(2.0, t.accent));
    }

    let pos = egui::pos2(rect.left() + 11.0, rect.center().y - text.size().y * 0.5);

    ui.painter().galley(pos, text, color);

    if let Some(key) = key {
        let cap = Rect::from_center_size(
            egui::pos2(rect.right() - 7.0 - key_width * 0.5, rect.center().y),
            Vec2::new(key_width, 17.0),
        );
        ui.painter().rect_filled(cap, 2.0, t.background());
        ui.painter().rect_stroke(
            cap,
            2.0,
            egui::Stroke::new(1.0, t.card_border),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            cap.center(),
            egui::Align2::CENTER_CENTER,
            key,
            egui::FontId::monospace(11.0),
            t.value,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn browser_content(
    ui: &mut Ui,
    t: &OvTheme,
    id: impl egui::AsIdSalt,
    message: &str,
    error: bool,
    render: impl FnOnce(&mut Ui),
) {
    let (_, area) = ui.allocate_space(ui.available_size().max(Vec2::ZERO));
    let footer_height = 40.0_f32.min(area.height());
    let split = area.bottom() - footer_height;
    let body = Rect::from_min_max(area.min, egui::pos2(area.right(), split));
    let footer = Rect::from_min_max(egui::pos2(area.left(), split), area.max);

    region(ui, id, body, |ui| {
        egui::ScrollArea::vertical()
            .id_salt("body_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::NONE.inner_margin(egui::Margin::symmetric(18, 14)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 9.0);
                    render(ui);
                });
            });
    });

    ui.painter()
        .hline(footer.x_range(), footer.top(), egui::Stroke::new(1.0, t.card_border));
    region(ui, "browser_footer", footer.shrink2(egui::vec2(14.0, 5.0)), |ui| {
        status(ui, t, message, error)
    });
}

/// Log text may be very long; wrap within an explicit column, not the whole window.
/// Limit only the rendered preview, never stored data. Copy the original from its context menu.
pub fn log_message(ui: &mut Ui, t: &OvTheme, width: f32, message: &str) {
    log_message_search(ui, t, width, message, "");
}

pub fn log_message_search(ui: &mut Ui, t: &OvTheme, width: f32, message: &str, query: &str) {
    const PREVIEW_CHARS: usize = 2048;
    let preview = match message.char_indices().nth(PREVIEW_CHARS) {
        Some((end, _)) => format!("{}… [right-click to copy full message]", &message[..end]),
        None => message.to_owned(),
    };
    let width = width.max(1.0);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = (width - 8.0).max(1.0);

    let normal = egui::TextFormat {
        font_id: egui::FontId::monospace(11.0),
        color: t.value,
        ..Default::default()
    };

    let matched = egui::TextFormat {
        background: t.selection,
        color: t.title,
        ..normal.clone()
    };

    // ASCII case folding preserves byte positions, including surrounding UTF-8.
    // For non-ASCII queries, highlight exact matches only; filtering is unchanged.
    let folded = preview.to_ascii_lowercase();
    let needle = query.to_ascii_lowercase();
    let mut end = 0;
    if !needle.is_empty() {
        for (start, found) in folded.match_indices(&needle) {
            job.append(&preview[end..start], 0.0, normal.clone());
            end = start + found.len();
            job.append(&preview[start..end], 0.0, matched.clone());
        }
    }

    job.append(&preview[end..], 0.0, normal);

    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let height = (galley.size().y + 8.0).max(28.0);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());

    ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(
        rect.left_top() + egui::vec2(4.0, 4.0),
        galley,
        t.value,
    );

    response.context_menu(|ui| {
        if ui.button("Copy full message").clicked() {
            ui.ctx().copy_text(message.to_owned());
            ui.close();
        }
    });
}

/// Keep familiar Kubernetes failures readable without discarding their diagnostics.
/// Unknown errors retain a bounded preview; details always retain the original text.
pub fn diagnostic_summary(message: &str) -> String {
    let lower = message.to_ascii_lowercase();
    // a bit stupid?
    if lower.contains("waiting to start") && (lower.contains("pull") || lower.contains("image")) {
        return "The container has not started because its image is unavailable. Logs may not exist yet.".into();
    }

    if lower.contains("pulling image") || lower.contains("failed to pull") {
        let image = message
            .split_once("image \"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(name, _)| name);
        let reason = if lower.contains("not found") || lower.contains("notfound") {
            "The image or tag was not found."
        } else if lower.contains("unauthorized") || lower.contains("denied") {
            "The registry denied access to the image."
        } else {
            "Kubernetes could not pull the container image."
        };
        return match image {
            Some(image) => format!("{reason}\nImage: {image}"),
            None => reason.into(),
        };
    }

    short_label(message, 220)
}

/// Full diagnostics are available on demand, with bounded height and exact copy.
pub fn diagnostic_details(
    ui: &mut Ui,
    t: &OvTheme,
    salt: impl std::hash::Hash + std::fmt::Debug,
    message: &str,
) {
    ui.push_id(salt, |ui| {
        let id = ui.make_persistent_id("diagnostic_expanded");
        let mut expanded = ui.ctx().data(|data| data.get_temp::<bool>(id)).unwrap_or(false);
        ui.horizontal_wrapped(|ui| {
            if super::components::action(
                ui,
                if expanded { "Hide details" } else { "Details" },
                24.0,
            )
            .clicked()
            {
                expanded = !expanded;
                ui.ctx().data_mut(|data| data.insert_temp(id, expanded));
            }
            super::components::copy_button(ui, "diagnostic_copy", "Copy", message);
        });

        if expanded {
            egui::ScrollArea::vertical()
                .id_salt("diagnostic_scroll")
                .max_height(160.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(message).monospace().size(11.0).color(t.value),
                        )
                        .wrap()
                        .selectable(true),
                    );
                });
        }
    });
}

pub fn workspace_notice(ctx: &egui::Context, t: &OvTheme, message: &str, is_error: bool) -> bool {
    let mut dismiss = false;
    let width = (ctx.content_rect().width() - 48.0).clamp(1.0, 480.0);

    egui::Area::new(egui::Id::new("workspace_notice"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -42.0))
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(t.card_bg)
                .stroke(egui::Stroke::new(1.0, t.card_border))
                .corner_radius(4)
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(width);
                    let (heading, body) = if is_error {
                        if let Some((target, detail)) =
                            message.strip_prefix("Log stream ").and_then(|s| s.split_once(": "))
                        {
                            (format!("Log stream failed · {target}"), detail)
                        } else {
                            ("Operation failed".to_owned(), message)
                        }
                    } else {
                        ("Operation update".to_owned(), message)
                    };

                    ui.horizontal(|ui| {
                        cell(
                            ui,
                            (width - 38.0).max(1.0),
                            RichText::new(heading).size(13.0).strong().color(if is_error {
                                t.err
                            } else {
                                t.title
                            }),
                        );
                        if super::components::close_button(ui, t, 24.0, "Dismiss").clicked() {
                            dismiss = true;
                        }
                    });

                    let summary = diagnostic_summary(body);
                    ui.add(
                        egui::Label::new(RichText::new(summary).size(12.0).color(t.value)).wrap(),
                    );

                    diagnostic_details(ui, t, ("notice", message), message);
                });
        });
    dismiss
}

pub fn bounded_extent(requested: f32, available: f32, minimum: f32, fraction: f32) -> f32 {
    let max = (available.max(0.0) * fraction).max(1.0);
    requested.clamp(minimum.min(max), max)
}
