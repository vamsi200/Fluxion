use egui::{Button, CursorIcon, Response, RichText, Stroke, Ui, Vec2};

use super::OvTheme;

pub const GAP: f32 = 8.0;
pub const CONTROL_HEIGHT: f32 = 28.0;
pub const ICON_SIZE: f32 = 28.0;
pub const SECTION_PADDING: i8 = 16;

pub fn action(ui: &mut Ui, text: &str, height: f32) -> Response {
    if let Some(icon) = super::icons::action(text) {
        let color = ui.visuals().text_color();
        let galley =
            ui.painter()
                .layout_no_wrap(text.to_owned(), egui::FontId::proportional(12.0), color);
        let response = ui.add_sized([galley.size().x + 35.0, height], Button::new(""));
        let rect = response.rect;
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let fg = ui.style().interact(&response).fg_stroke.color;

        super::icons::paint(
            &painter,
            icon,
            egui::pos2(rect.left() + 13.0, rect.center().y),
            14.0,
            fg,
        );

        painter.galley(
            egui::pos2(rect.left() + 25.0, rect.center().y - galley.size().y / 2.0),
            galley,
            fg,
        );

        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), text)
        });

        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        ui.add(Button::new(RichText::new(text).size(12.0)).min_size(Vec2::new(0.0, height)))
            .on_hover_cursor(CursorIcon::PointingHand)
    }
}

pub fn focus_ring(ui: &Ui, theme: &OvTheme, response: &Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.shrink(1.0),
            2.0,
            Stroke::new(1.0, theme.accent),
            egui::StrokeKind::Inside,
        );
    }
}

pub fn copy_button(ui: &mut Ui, salt: &str, label: &str, value: &str) -> Response {
    let id = ui.make_persistent_id(("copy_confirmation", salt));
    let now = ui.input(|input| input.time);
    let until = ui.ctx().data(|data| data.get_temp::<f64>(id)).unwrap_or(0.0);
    let copied = now < until;

    let width = [label, "Copied"]
        .iter()
        .map(|text| {
            ui.painter()
                .layout_no_wrap(
                    (*text).to_owned(),
                    egui::FontId::proportional(12.0),
                    ui.visuals().text_color(),
                )
                .size()
                .x
        })
        .fold(0.0_f32, f32::max);

    let response = ui
        .add_sized(
            [(width + 20.0).max(76.0), CONTROL_HEIGHT],
            Button::new(if copied { "Copied" } else { label }),
        )
        .on_hover_cursor(CursorIcon::PointingHand);

    if response.clicked() {
        ui.ctx().copy_text(value.to_owned());
        ui.ctx().data_mut(|data| data.insert_temp(id, now + 1.2));
        ui.ctx().request_repaint();
    }

    if copied {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(until - now));
    }
    response
}

// Copy a complete value without chaniging the primary click interaction.
pub fn copy_menu(response: &Response, label: &str, value: &str) {
    if value.is_empty() {
        return;
    }
    response.context_menu(|ui| {
        if ui.button(label).clicked() {
            ui.ctx().copy_text(value.to_owned());
            ui.close();
        }
    });
}

pub fn copy_icon(ui: &mut Ui, t: &OvTheme, salt: &str, label: &str, value: &str) -> Response {
    let id = ui.make_persistent_id(("copy_icon", salt, value));
    let now = ui.input(|i| i.time);
    let until = ui.ctx().data(|d| d.get_temp::<f64>(id)).unwrap_or(0.0);
    let copied = now < until;
    let response = ui.add_sized([ICON_SIZE; 2], Button::new(""));
    let center = response.rect.center();
    let painter = ui.painter();
    let stroke = Stroke::new(1.4, if copied { t.ok } else { t.muted });

    if copied {
        painter
            .line_segment([center + Vec2::new(-5.0, 0.0), center + Vec2::new(-1.0, 4.0)], stroke);
        painter
            .line_segment([center + Vec2::new(-1.0, 4.0), center + Vec2::new(6.0, -4.0)], stroke);
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(until - now));
    } else {
        let back =
            egui::Rect::from_center_size(center + Vec2::new(-2.0, -2.0), Vec2::new(10.0, 12.0));
        let front =
            egui::Rect::from_center_size(center + Vec2::new(2.0, 2.0), Vec2::new(10.0, 12.0));
        painter.rect_stroke(back, 1.0, stroke, egui::StrokeKind::Inside);
        painter.rect_filled(
            front,
            1.0,
            if response.hovered() {
                t.raised
            } else {
                t.card_bg
            },
        );
        painter.rect_stroke(front, 1.0, stroke, egui::StrokeKind::Inside);
    }

    if response.clicked() {
        ui.ctx().copy_text(value.to_owned());
        ui.ctx().data_mut(|d| d.insert_temp(id, now + 1.2));
        ui.ctx().request_repaint();
    }

    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(if copied {
        "Copied"
    } else {
        label
    })
}

// Full-width menu entries have one consistent hit target and text alignment.
pub fn menu_action(ui: &mut Ui, label: RichText) -> Response {
    ui.add_sized([220.0, CONTROL_HEIGHT], Button::new(label).frame(false))
        .on_hover_cursor(CursorIcon::PointingHand)
}

pub fn menu_layout(ui: &mut Ui) {
    ui.set_min_width(220.0);
    ui.spacing_mut().item_spacing.y = 2.0;
}

// Paint a small chevron from geometry so it works with every font.
fn chevron(painter: &egui::Painter, center: egui::Pos2, direction: u8, color: egui::Color32) {
    // 0: right, 1: down, 2: left, 3: up.
    let points = [Vec2::new(-2.0, -4.0), Vec2::new(2.0, 0.0), Vec2::new(-2.0, 4.0)];
    let points = points
        .into_iter()
        .map(|point| {
            center
                + match direction {
                    1 => Vec2::new(-point.y, point.x),
                    2 => -point,
                    3 => Vec2::new(point.y, -point.x),
                    _ => point,
                }
        })
        .collect::<Vec<_>>();
    painter.add(egui::Shape::line(points, Stroke::new(1.5, color)));
}

// Native combo box hit-testing and popup behavior with a consistent vector icon.
pub fn combo<'a>(salt: impl egui::AsIdSalt) -> egui::ComboBox {
    egui::ComboBox::from_id_salt(salt).icon(|ui, rect, visuals, open| {
        chevron(ui.painter(), rect.center(), if open { 3 } else { 1 }, visuals.fg_stroke.color);
    })
}

pub fn dropdown_button(ui: &mut Ui, label: &str, width: f32) -> Response {
    let icon = super::icons::action(label);
    let response = if icon.is_some() {
        ui.add_sized([width.max(1.0), CONTROL_HEIGHT], Button::new(""))
    } else {
        ui.add_sized([width.max(1.0), CONTROL_HEIGHT], Button::new(RichText::new(label).size(12.0)))
    };

    let rect = response.rect;
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let color = ui.style().interact(&response).fg_stroke.color;

    if let Some(icon) = icon {
        super::icons::paint(
            &painter,
            icon,
            egui::pos2(rect.left() + 13.0, rect.center().y),
            14.0,
            color,
        );
        painter.text(
            egui::pos2(rect.left() + 25.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(12.0),
            color,
        );
    }

    if rect.width() >= 62.0 {
        chevron(&painter, egui::pos2(rect.right() - 10.0, rect.center().y), 1, color);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn menu_button(ui: &mut Ui, label: &str, body: impl FnOnce(&mut Ui)) {
    let text_width = ui
        .painter()
        .layout_no_wrap(
            label.to_owned(),
            egui::FontId::proportional(12.0),
            ui.visuals().text_color(),
        )
        .size()
        .x;
    let icon_width = if super::icons::action(label).is_some() {
        20.0
    } else {
        0.0
    };
    let response = dropdown_button(ui, label, text_width + 40.0 + icon_width);
    egui::Popup::menu(&response).show(body);
}

pub fn navigation_arrow(ui: &mut Ui, enabled: bool, forward: bool) -> Response {
    let response = ui.add_enabled(enabled, Button::new("").min_size(Vec2::splat(CONTROL_HEIGHT)));
    let label = if forward { "Forward" } else { "Back" };
    let color = ui.style().interact(&response).fg_stroke.color;
    chevron(ui.painter(), response.rect.center(), if forward { 0 } else { 2 }, color);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    response.on_hover_text(label)
}

pub fn disclosure_header(
    ui: &mut Ui,
    theme: &OvTheme,
    id: egui::Id,
    title: &str,
    count: Option<usize>,
    open: &mut bool,
    trailing: Option<&str>,
    sidebar: bool,
) -> bool {
    let height = if sidebar { 26.0 } else { 34.0 };
    let (_, rect) = ui.allocate_space(Vec2::new(ui.available_width().max(1.0), height));
    let trailing_width = if trailing.is_some() {
        82.0_f32.min(rect.width() * 0.45)
    } else {
        0.0
    };

    let main = egui::Rect::from_min_max(
        rect.min,
        egui::pos2(rect.right() - trailing_width, rect.bottom()),
    );

    let response = ui
        .interact(main, id, egui::Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if response.clicked() {
        *open = !*open;
    }

    let painter = ui.painter().with_clip_rect(main.intersect(ui.clip_rect()));
    painter.rect_filled(
        main,
        3.0,
        super::motion::hover(&response, egui::Color32::TRANSPARENT, theme.raised),
    );

    let center = egui::pos2(main.left() + 12.0, main.center().y);
    if sidebar {
        let points = if *open {
            [Vec2::new(-4.0, -2.0), Vec2::new(4.0, -2.0), Vec2::new(0.0, 3.0)]
        } else {
            [Vec2::new(-2.0, -4.0), Vec2::new(-2.0, 4.0), Vec2::new(3.0, 0.0)]
        };
        painter.add(egui::Shape::convex_polygon(
            points.into_iter().map(|point| center + point).collect(),
            theme.muted,
            Stroke::NONE,
        ));
    } else {
        chevron(&painter, center, if *open { 1 } else { 0 }, theme.muted);
    }

    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::CollapsingHeader,
            ui.is_enabled(),
            *open,
            title,
        )
    });

    let text = match count {
        Some(count) => format!("{title}  ({count})"),
        None => title.to_owned(),
    };

    painter.text(
        egui::pos2(main.left() + 25.0, main.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(if sidebar { 11.0 } else { 13.0 }),
        if sidebar { theme.muted } else { theme.title },
    );

    focus_ring(ui, theme, &response);

    if let Some(label) = trailing {
        let action = egui::Rect::from_min_max(egui::pos2(main.right(), rect.top()), rect.max);
        let response = ui
            .interact(action, id.with("action"), egui::Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let painter = ui.painter().with_clip_rect(action.intersect(ui.clip_rect()));
        if response.hovered() {
            painter.rect_filled(action, 3.0, theme.raised);
        }
        painter.text(
            action.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(11.0),
            theme.link(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
        });
        focus_ring(ui, theme, &response);
        response.clicked()
    } else {
        false
    }
}

pub fn disclosure(
    ui: &mut Ui,
    theme: &OvTheme,
    salt: impl egui::AsIdSalt,
    title: &str,
    sidebar: bool,
    body: impl FnOnce(&mut Ui),
) {
    let id = ui.make_persistent_id(salt);
    let mut open = ui.ctx().data(|data| data.get_temp::<bool>(id)).unwrap_or(true);
    disclosure_header(ui, theme, id.with("header"), title, None, &mut open, None, sidebar);
    ui.ctx().data_mut(|data| data.insert_temp(id, open));
    if open {
        ui.push_id(id, body);
    }
}

// Draw symbols rather than relying on glyphs in the configured font.
pub fn watchpoint_icon(
    painter: &egui::Painter,
    center: egui::Pos2,
    color: egui::Color32,
    filled: bool,
) {
    let points = [
        Vec2::new(0.0, -5.0),
        Vec2::new(5.0, 0.0),
        Vec2::new(0.0, 5.0),
        Vec2::new(-5.0, 0.0),
    ];
    painter.add(egui::Shape::convex_polygon(
        points.into_iter().map(|point| center + point).collect(),
        if filled {
            color
        } else {
            egui::Color32::TRANSPARENT
        },
        Stroke::new(1.25, color),
    ));
}

pub fn event_severity(ui: &mut Ui, label: &str, color: egui::Color32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(13.0), egui::Sense::hover());
        let center = rect.center();
        let painter = ui.painter();
        let stroke = Stroke::new(1.3, color);
        match label {
            "Normal" => {
                painter.circle_stroke(center, 5.0, stroke);
                painter.add(egui::Shape::line(
                    vec![
                        center + Vec2::new(-2.5, 0.0),
                        center + Vec2::new(-0.5, 2.0),
                        center + Vec2::new(2.8, -2.0),
                    ],
                    stroke,
                ));
            },
            "Warning" => {
                painter.add(egui::Shape::line(
                    vec![
                        center + Vec2::new(0.0, -5.5),
                        center + Vec2::new(5.5, 4.5),
                        center + Vec2::new(-5.5, 4.5),
                        center + Vec2::new(0.0, -5.5),
                    ],
                    stroke,
                ));
                painter.line_segment(
                    [center + Vec2::new(0.0, -2.0), center + Vec2::new(0.0, 1.0)],
                    stroke,
                );
                painter.circle_filled(center + Vec2::new(0.0, 2.8), 0.7, color);
            },
            "Error" => {
                painter.circle_stroke(center, 5.0, stroke);
                paint_cross(painter, center, 2.0, stroke);
            },
            _ => {
                painter.circle_stroke(center, 4.0, stroke);
            },
        }
        ui.label(RichText::new(label).size(12.0).color(color));
    });
}

fn paint_cross(painter: &egui::Painter, center: egui::Pos2, radius: f32, stroke: Stroke) {
    painter.line_segment(
        [center + Vec2::new(-radius, -radius), center + Vec2::new(radius, radius)],
        stroke,
    );
    painter.line_segment(
        [center + Vec2::new(-radius, radius), center + Vec2::new(radius, -radius)],
        stroke,
    );
}

pub fn close_button(ui: &mut Ui, theme: &OvTheme, size: f32, label: &str) -> Response {
    let response = ui.add_sized([size, size], Button::new(""));
    let color = ui.style().interact(&response).fg_stroke.color;
    paint_cross(ui.painter(), response.rect.center(), 3.5, Stroke::new(1.3, color));
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    focus_ring(ui, theme, &response);
    response.on_hover_text(label).on_hover_cursor(CursorIcon::PointingHand)
}

pub fn shortcut_action(
    ui: &mut Ui,
    theme: &OvTheme,
    label: &str,
    key: &str,
    primary: bool,
) -> Response {
    let font = egui::FontId::proportional(12.0);
    let text = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), theme.value);
    let icon = super::icons::action(label);
    let icon_width = if icon.is_some() { 20.0 } else { 0.0 };
    let width = text.size().x + 43.0 + icon_width;
    let button = if primary {
        Button::new("").fill(theme.selection)
    } else {
        Button::new("")
    };
    let response = ui.add_sized([width, CONTROL_HEIGHT], button);
    let rect = response.rect;
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let foreground = if primary { theme.title } else { theme.value };

    if primary && !response.is_pointer_button_down_on() {
        let fill = super::motion::hover(&response, theme.selection, theme.raised);
        painter.rect_filled(rect.shrink(1.0), 2.0, fill);
    }

    if let Some(icon) = icon {
        super::icons::paint(
            &painter,
            icon,
            egui::pos2(rect.left() + 14.0, rect.center().y),
            14.0,
            foreground,
        );
    }

    painter.text(
        egui::pos2(rect.left() + 8.0 + icon_width, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        foreground,
    );

    let cap = egui::Rect::from_center_size(
        egui::pos2(rect.right() - 15.0, rect.center().y),
        Vec2::new(18.0, 18.0),
    );

    painter.rect_filled(cap, 2.0, theme.background());
    painter.rect_stroke(cap, 2.0, Stroke::new(1.0, theme.card_border), egui::StrokeKind::Inside);
    painter.text(
        cap.center(),
        egui::Align2::CENTER_CENTER,
        key,
        egui::FontId::monospace(11.0),
        theme.value,
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    focus_ring(ui, theme, &response);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// An action in priority order. Lower-priority actions move into overflow first.
#[derive(Clone, Copy)]
pub struct ToolbarAction<T> {
    pub value: T,
    pub label: &'static str,
    pub shortcut: Option<&'static str>,
    pub primary: bool,
    pub destructive: bool,
    pub detail: &'static str,
}

/// Shared icon-only control with a native hit target and accessible label.
pub fn icon_button(
    ui: &mut Ui,
    theme: &OvTheme,
    icon: super::icons::Icon,
    label: &str,
    width: f32,
) -> Response {
    let response = ui.add_sized([width, CONTROL_HEIGHT], Button::new(""));
    let color = ui.style().interact(&response).fg_stroke.color;
    super::icons::paint(ui.painter(), icon, response.rect.center(), 14.0, color);

    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });

    focus_ring(ui, theme, &response);
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(label)
}

/// Measure and render using the same geometry.
pub fn adaptive_toolbar<T: Copy>(
    ui: &mut Ui,
    theme: &OvTheme,
    actions: &[ToolbarAction<T>],
) -> Option<T> {
    if actions.is_empty() {
        return None;
    }

    let available = ui.available_width().max(1.0);
    let gap = 6.0;
    let overflow_width = CONTROL_HEIGHT.min(available);
    let font = egui::FontId::proportional(12.0);
    // egui caches text layout; each toolbar contains only a handful of actions.
    let widths: Vec<f32> = actions
        .iter()
        .map(|action| {
            let text = ui
                .painter()
                .layout_no_wrap(action.label.to_owned(), font.clone(), theme.value)
                .size()
                .x;
            let icon = if super::icons::action(action.label).is_some() {
                20.0
            } else {
                0.0
            };
            (text + 16.0 + icon + if action.shortcut.is_some() { 24.0 } else { 0.0 }).ceil()
        })
        .collect();

    let total = widths.iter().sum::<f32>() + gap * actions.len().saturating_sub(1) as f32;
    let visible = if total <= available {
        actions.len()
    } else {
        let mut used = overflow_width;
        widths
            .iter()
            .take_while(|&&width| {
                if used + gap + width <= available {
                    used += gap + width;
                    true
                } else {
                    false
                }
            })
            .count()
    };

    let mut selected = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (action, &width) in actions[..visible].iter().zip(&widths) {
            let button = if action.primary {
                Button::new("").fill(theme.selection)
            } else {
                Button::new("")
            };

            let response = ui.add_sized([width, CONTROL_HEIGHT], button);
            let rect = response.rect;
            let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
            let color = if action.destructive {
                theme.err
            } else {
                ui.style().interact(&response).fg_stroke.color
            };

            let mut x = rect.left() + 8.0;
            if let Some(icon) = super::icons::action(action.label) {
                super::icons::paint(
                    &painter,
                    icon,
                    egui::pos2(x + 7.0, rect.center().y),
                    14.0,
                    color,
                );
                x += 20.0;
            }

            painter.text(
                egui::pos2(x, rect.center().y),
                egui::Align2::LEFT_CENTER,
                action.label,
                font.clone(),
                color,
            );

            if let Some(key) = action.shortcut {
                let cap = egui::Rect::from_center_size(
                    egui::pos2(rect.right() - 15.0, rect.center().y),
                    Vec2::splat(18.0),
                );
                painter.rect_filled(cap, 2.0, theme.background());
                painter.rect_stroke(
                    cap,
                    2.0,
                    Stroke::new(1.0, theme.card_border),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    cap.center(),
                    egui::Align2::CENTER_CENTER,
                    key,
                    egui::FontId::monospace(11.0),
                    theme.value,
                );
            }

            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), action.label)
            });

            focus_ring(ui, theme, &response);
            if super::interaction::hint(
                response.on_hover_cursor(CursorIcon::PointingHand),
                action.label,
                action.shortcut,
                action.detail,
            )
            .clicked()
            {
                selected = Some(action.value);
            }
        }

        if visible < actions.len() {
            ui.push_id("toolbar_overflow", |ui| {
                let response = icon_button(
                    ui,
                    theme,
                    super::icons::Icon::Ellipsis,
                    "More actions",
                    overflow_width,
                );
                egui::Popup::menu(&response).show(|ui| {
                    menu_layout(ui);
                    for action in &actions[visible..] {
                        let color = if action.destructive {
                            theme.err
                        } else {
                            theme.value
                        };
                        let label = match action.shortcut {
                            Some(key) => format!("{}    {}", action.label, key),
                            None => action.label.to_owned(),
                        };
                        if menu_action(ui, RichText::new(label).color(color)).clicked() {
                            selected = Some(action.value);
                            ui.close();
                        }
                    }
                });
            });
        }
    });
    selected
}
