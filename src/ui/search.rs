use std::collections::HashSet;

use egui::{
    Align, Align2, Context, Key, Label, Layout, Modifiers, RichText, ScrollArea, Sense, TextEdit,
};
use kube::Client;
use uuid::Uuid;

use crate::{
    activity::ResourceKind,
    cluster::{fetch::fetch_resource_ownership, search::SearchData},
};

#[derive(Debug, Clone, PartialEq)]
pub struct SearchItem {
    pub type_: ResourceKind,
    pub uuid: Uuid,
    pub resource_name: String,
    pub object_name: String, // Namespace/Node names
}

pub struct SearchItems {
    items: Vec<SearchItem>,
    seen: HashSet<Uuid>,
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
        if self.seen.insert(item.uuid) {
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

const MAX_RESULTS: usize = 8;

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
        let mut free = String::new();

        for tok in raw.split_whitespace() {
            free.push_str(&tok.to_lowercase());
        }
        free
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

    pub fn show(&mut self, ctx: &Context, items: &[SearchItem]) -> Option<Uuid> {
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K)) {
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

        egui::Window::new("command_palette")
            .id(egui::Id::new("fluxion_command_palette"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .anchor(Align2::CENTER_TOP, egui::vec2(0.0, 80.0))
            .default_width(max_content_width)
            .show(ctx, |ui| {
                let input_resp = ui.add(
                    TextEdit::singleline(&mut self.query)
                        .hint_text("jump to any resource…")
                        .desired_width(f32::INFINITY),
                );
                if self.focus_pending {
                    input_resp.request_focus();
                    self.focus_pending = false;
                }
                if input_resp.changed() {
                    self.error = None;
                }

                if let Some(msg) = &error {
                    ui.colored_label(ui.visuals().error_fg_color, msg);
                }

                ui.separator();

                ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    if scored.is_empty() {
                        ui.weak("no matching resources");
                    }

                    for (row, &(_, item)) in scored.iter().enumerate() {
                        let is_selected = row == new_selected;

                        let resp = ui
                            .horizontal(|ui| {
                                ui.set_width(ui.available_width());
                                if is_selected {
                                    ui.painter().rect_filled(
                                        ui.max_rect(),
                                        2.0,
                                        ui.visuals().selection.bg_fill,
                                    );
                                }

                                ui.label(RichText::new(item.type_.label()).monospace().weak());

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.add(
                                        Label::new(
                                            RichText::new(&item.object_name).monospace().weak(),
                                        )
                                        .truncate(),
                                    );

                                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                        ui.add(
                                            Label::new(
                                                RichText::new(&item.resource_name).monospace(),
                                            )
                                            .truncate(),
                                        );
                                    });
                                });
                            })
                            .response
                            .interact(Sense::click());

                        if resp.hovered() {
                            new_selected = row;
                        }
                        if resp.clicked() || (is_selected && enter_pressed) {
                            picked_idx = Some(row);
                        }
                    }
                });

                ui.separator();
                ui.horizontal(|ui| {
                    ui.weak("↑↓ nav");
                    ui.weak("↵  open");
                    ui.weak("esc close");
                });
            });

        self.selected = new_selected;

        let Some(idx) = picked_idx else {
            return None;
        };
        let Some(&(_, item)) = scored.get(idx) else {
            return None;
        };

        self.close();
        Some(item.uuid)
    }
}
