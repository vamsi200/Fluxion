use std::collections::HashSet;

use egui::{
    Align, Align2, Color32, Context, FontId, Key, Label, Layout, Modifiers, Pos2, RichText,
    ScrollArea, Sense, Stroke, TextEdit, Vec2,
};
use kube::Client;
use uuid::Uuid;

use crate::{
    activity::ResourceKind,
    cluster::{fetch::fetch_resource_ownership, search::SearchData},
    ui::OvTheme,
};

#[derive(Debug, Clone, PartialEq)]
pub enum PaletteAction {
    Search(String),
    Selected(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchItem {
    pub type_: ResourceKind,
    pub uuid: String,
    pub resource_name: String,
    pub object_name: String, // Namespace/Node names
}

pub struct SearchItems {
    items: Vec<SearchItem>,
    seen: HashSet<String>,
}

impl Default for SearchItems {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            seen: HashSet::new(),
        }
    }
}

impl SearchItems {
    pub fn insert(&mut self, item: SearchItem) {
        if self.seen.insert(item.uuid.clone()) {
            self.items.push(item);
        }
    }

    pub fn extend(&mut self, items: Vec<SearchItem>) {
        for item in items {
            self.insert(item);
        }
    }

    pub fn as_slice(&self) -> &[SearchItem] {
        &self.items
    }
}

const MAX_RESULTS: usize = 20;

#[derive(Default)]
pub struct CommandPalette {
    open: bool,
    query: String,
    selected: usize,
    focus_pending: bool,
    error: Option<String>,
}

impl CommandPalette {
    pub fn open(&mut self) {
        self.open = true;
        self.query.clear();
        self.selected = 0;
        self.focus_pending = true;
        self.error = None;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    fn parse_query(raw: &str) -> String {
        raw.to_lowercase()
    }

    fn fuzzy_score(haystack: &str, needle: &str) -> Option<i64> {
        if needle.is_empty() {
            return Some(0);
        }
        let haystack: Vec<char> = haystack.to_lowercase().chars().collect();
        let needle: Vec<char> = needle.chars().collect();

        let mut ni = 0usize;
        let mut score = 0i64;
        let mut streak = 0i64;

        for hc in haystack {
            if ni < needle.len() && hc == needle[ni] {
                streak += 1;
                score += streak;
                ni += 1;
            } else {
                streak = 0;
            }
        }

        (ni == needle.len()).then_some(score)
    }

    pub fn show(
        &mut self,
        ctx: &Context,
        t: &OvTheme,
        items: &[SearchItem],
        is_called: bool,
    ) -> Option<PaletteAction> {
        if is_called {
            if self.open {
                self.close();
            } else {
                self.open();
            }
        }

        if !self.open {
            return None;
        }

        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.close();
            return None;
        }

        let query_lower = self.query.to_lowercase();

        let mut scored: Vec<(i64, &SearchItem)> = if query_lower.is_empty() {
            items.iter().map(|it| (0, it)).collect()
        } else {
            items
                .iter()
                .filter_map(|it| {
                    Self::fuzzy_score(&it.resource_name, &query_lower).map(|s| (s, it))
                })
                .collect()
        };

        if items.is_empty() {
            return Some(PaletteAction::Search(query_lower));
        }

        scored.sort_by(|a, b| b.0.cmp(&a.0));
        scored.truncate(MAX_RESULTS);

        let current_selected = self.selected.min(scored.len().saturating_sub(1));

        let mut new_selected = current_selected;
        if ctx.input(|i| i.key_pressed(Key::ArrowDown)) {
            new_selected = (current_selected + 1).min(scored.len().saturating_sub(1));
        }
        if ctx.input(|i| i.key_pressed(Key::ArrowUp)) {
            new_selected = current_selected.saturating_sub(1);
        }
        let enter_pressed = ctx.input(|i| i.key_pressed(Key::Enter));

        let mut picked_idx: Option<usize> = None;
        let error = self.error.clone();

        let min_width = 520.0;
        let max_width = 620.0;
        let char_width = 8.5;
        let fixed_padding = 120.0;

        let max_content_width = scored
            .iter()
            .map(|(_, item)| {
                let chars = item.type_.label().chars().count()
                    + item.resource_name.chars().count()
                    + item.object_name.chars().count();
                (chars as f32) * char_width + fixed_padding
            })
            .fold(min_width, f32::max)
            .min(max_width);

        let frame = egui::Frame::NONE
            .fill(t.card_bg)
            .stroke(Stroke::new(1.0, t.card_border))
            .corner_radius(3.0)
            .shadow(egui::Shadow {
                offset: [0, 20],
                blur: 60,
                spread: 0,
                color: Color32::from_black_alpha(200),
            });

        let mut resp_changed = false;
        egui::Window::new("command_palette")
            .id(egui::Id::new("fluxion_command_palette"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .frame(frame)
            .anchor(Align2::CENTER_TOP, egui::vec2(0.0, 80.0))
            .default_width(max_content_width)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;

                let input_resp = ui.add(
                    TextEdit::singleline(&mut self.query)
                        .hint_text(
                            RichText::new("jump to any resource…")
                                .monospace()
                                .size(13.0)
                                .color(t.muted),
                        )
                        .font(FontId::monospace(13.0))
                        .text_color(t.title)
                        .margin(egui::Margin::symmetric(14, 14))
                        .desired_width(f32::INFINITY),
                );
                if self.focus_pending {
                    input_resp.request_focus();
                    self.focus_pending = false;
                }
                if input_resp.changed() {
                    resp_changed = true;
                    self.error = None;
                }

                let y = ui.cursor().top();
                ui.painter()
                    .hline(ui.max_rect().x_range(), y, Stroke::new(1.0, t.card_border));

                if let Some(msg) = &error {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add_space(14.0);
                        ui.label(RichText::new(msg).monospace().size(10.0).color(t.err));
                    });
                    ui.add_space(6.0);
                }

                egui::Frame::NONE
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;

                            if scored.is_empty() {
                                ui.add_space(30.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new("no matching resources")
                                            .monospace()
                                            .size(11.0)
                                            .color(t.muted),
                                    );
                                });
                                ui.add_space(30.0);
                            }

                            for (row, &(_, item)) in scored.iter().enumerate() {
                                let is_selected = row == new_selected;

                                let (rect, resp) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), 28.0),
                                    Sense::click(),
                                );

                                if is_selected {
                                    ui.painter().rect(
                                        rect,
                                        2.0,
                                        t.selection,
                                        Stroke::new(1.0, t.accent),
                                        egui::StrokeKind::Inside,
                                    );
                                }

                                let painter = ui.painter_at(rect);
                                let mid = rect.center().y;
                                let name_color = if is_selected { t.accent } else { t.value };

                                painter.text(
                                    Pos2::new(rect.left() + 8.0, mid),
                                    Align2::LEFT_CENTER,
                                    format!("[{}]", item.type_.label()),
                                    FontId::monospace(9.0),
                                    t.muted,
                                );

                                let right = painter.layout_no_wrap(
                                    item.object_name.clone(),
                                    FontId::monospace(9.0),
                                    t.muted,
                                );
                                let right_w = right.size().x;
                                painter.galley(
                                    Pos2::new(
                                        rect.right() - 8.0 - right_w,
                                        mid - right.size().y / 2.0,
                                    ),
                                    right,
                                    t.muted,
                                );

                                let name_left = rect.left() + 8.0 + 75.0 + 10.0;
                                let name_right =
                                    (rect.right() - 8.0 - right_w - 12.0).max(name_left);
                                let name_clip = egui::Rect::from_min_max(
                                    Pos2::new(name_left, rect.top()),
                                    Pos2::new(name_right, rect.bottom()),
                                );
                                painter.with_clip_rect(name_clip).text(
                                    Pos2::new(name_left, mid),
                                    Align2::LEFT_CENTER,
                                    &item.resource_name,
                                    FontId::monospace(11.0),
                                    name_color,
                                );

                                if resp.hovered() {
                                    new_selected = row;
                                }
                                if resp.clicked() || (is_selected && enter_pressed) {
                                    picked_idx = Some(row);
                                }
                            }
                        });
                    });

                let y = ui.cursor().top();
                ui.painter()
                    .hline(ui.max_rect().x_range(), y, Stroke::new(1.0, t.card_border));
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new("↑ ↓ select · Enter open · Esc close")
                                .monospace()
                                .size(9.0)
                                .color(t.muted),
                        );
                    });
            });

        self.selected = new_selected;

        if resp_changed && !self.query.is_empty() {
            return Some(PaletteAction::Search(self.query.clone()));
        }

        let Some(idx) = picked_idx else {
            return None;
        };
        let Some(&(_, item)) = scored.get(idx) else {
            return None;
        };

        self.close();

        Some(PaletteAction::Selected(item.uuid.clone()))
    }
}
