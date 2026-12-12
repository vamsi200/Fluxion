use crate::{
    activity::ResourceKind,
    cluster::{fetch::fetch_resource_ownership, search::SearchData},
    ui::OvTheme,
};
use egui::{
    Align, Align2, Color32, Context, FontId, Key, Label, Layout, Modifiers, Pos2, RichText,
    ScrollArea, Sense, Stroke, TextEdit, Vec2,
};
use kube::Client;
use std::{
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use uuid::Uuid;

static SEARCH_REVISION: AtomicU64 = AtomicU64::new(1);

fn next_revision() -> u64 {
    SEARCH_REVISION.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug, Clone, PartialEq)]
pub enum PaletteAction {
    Search(String),
    Selected(String),
    Command(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchItem {
    pub type_: ResourceKind,
    pub uuid: String,
    pub resource_name: String,
    pub object_name: String, // Namespace, or Cluster for cluster-scoped resources.
}

impl SearchItem {
    pub fn new(
        kind: ResourceKind,
        uid: String,
        resource_name: String,
        namespace: Option<String>,
    ) -> Self {
        let object_name = if kind.is_cluster_scoped() {
            "Cluster".into()
        } else {
            namespace
                .filter(|ns| !ns.is_empty())
                .unwrap_or_else(|| "Unknown namespace".into())
        };
        Self {
            type_: kind,
            uuid: uid,
            resource_name,
            object_name,
        }
    }
}

pub struct SearchItems {
    items: Vec<SearchItem>,
    seen: HashSet<String>,
    query_results: Option<(String, HashSet<String>)>,
    revision: u64,
}

impl Default for SearchItems {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            seen: HashSet::new(),
            query_results: None,
            revision: next_revision(),
        }
    }
}

impl SearchItems {
    pub fn insert(&mut self, item: SearchItem) {
        if self.seen.insert(item.uuid.clone()) {
            self.items.push(item);
            self.revision = next_revision();
        }
    }

    pub fn extend(&mut self, items: Vec<SearchItem>) {
        for item in items {
            self.insert(item);
        }
    }

    pub fn replace_kind(&mut self, kind: &ResourceKind, items: Vec<SearchItem>) {
        if self.items.iter().filter(|item| &item.type_ == kind).eq(items.iter()) {
            return;
        }
        self.revision = next_revision();
        self.items.retain(|item| &item.type_ != kind);
        self.seen = self.items.iter().map(|item| item.uuid.clone()).collect();
        self.extend(items);
    }

    pub fn set_query_results(&mut self, query: String, items: Vec<SearchItem>) {
        let results = (
            query.to_lowercase(),
            items.into_iter().map(|item| item.uuid).collect::<HashSet<_>>(),
        );
        if self.query_results.as_ref() != Some(&results) {
            self.query_results = Some(results);
            self.revision = next_revision();
        }
    }

    fn query_matches(&self, query: &str, uid: &str) -> bool {
        self.query_results
            .as_ref()
            .is_some_and(|(term, ids)| term == query && ids.contains(uid))
    }

    pub fn revision(&self) -> u64 {
        self.revision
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
    selected_uid: Option<String>,
    focus_pending: bool,
    previous_focus: Option<egui::Id>,
    error: Option<String>,
    result_revision: u64,
    result_query: String,
    results: Arc<Vec<(i64, SearchItem)>>,
}

impl CommandPalette {
    pub fn open(&mut self) {
        self.open = true;
        self.query.clear();
        self.selected = 0;
        self.selected_uid = None;
        self.focus_pending = true;
        self.error = None;
    }

    pub fn open_commands(&mut self) {
        self.open();
        self.query = ">".into();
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
        let mut needle = needle.chars();
        let mut next = needle.next();
        let mut score = 0i64;
        let mut streak = 0i64;
        for ch in haystack.chars().flat_map(char::to_lowercase) {
            if Some(ch) == next {
                streak += 1;
                score += streak;
                next = needle.next();
                if next.is_none() {
                    return Some(score);
                }
            } else {
                streak = 0;
            }
        }
        next.is_none().then_some(score)
    }

    pub fn show(
        &mut self,
        ctx: &Context,
        t: &OvTheme,
        items: &SearchItems,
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
            if let Some(id) = self.previous_focus.take() {
                ctx.memory_mut(|memory| memory.request_focus(id));
            }
            return None;
        }

        if self.focus_pending {
            self.previous_focus = ctx.memory(|memory| memory.focused());
        }

        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.close();
            if let Some(id) = self.previous_focus.take() {
                ctx.memory_mut(|memory| memory.request_focus(id));
            }
            return None;
        }

        let query_lower = self.query.to_lowercase();
        let revision = items.revision();
        let commands = [
            "overview",
            "pods",
            "deployments",
            "statefulsets",
            "daemonsets",
            "cronjobs",
            "namespaces",
            "nodes",
            "operations",
            "history",
            "capture",
            "historical logs",
            "logs",
            "yaml",
            "jobs",
            "replicasets",
            "services",
            "ingresses",
            "networkpolicies",
            "configmaps",
            "secrets",
            "pvcs",
            "persistentvolumes",
            "persistentvolumeclaims",
            "storageclasses",
            "serviceaccounts",
            "roles",
            "rolebindings",
            "clusterroles",
            "clusterrolebindings",
            "events",
            "relationships",
            "timeline",
            "expand",
            "pin",
            "close",
            "port-forward",
            "restart",
            "delete",
        ];
        let mut command_pick = None;

        if self.result_revision != revision || self.result_query != query_lower {
            let mut matches: Vec<_> = if query_lower.starts_with('>')
                || query_lower.starts_with(':')
            {
                Vec::new()
            } else {
                items
                    .as_slice()
                    .iter()
                    .filter_map(|item| {
                        let score = Self::fuzzy_score(&item.resource_name, &query_lower)
                            .or_else(|| {
                                Self::fuzzy_score(&item.object_name, &query_lower)
                                    .map(|s| s - 100_000)
                            })
                            .or_else(|| {
                                Self::fuzzy_score(item.type_.as_str(), &query_lower)
                                    .map(|s| s - 100_000)
                            })
                            .or_else(|| {
                                items.query_matches(&query_lower, &item.uuid).then_some(-200_000)
                            })?;
                        Some((score, item))
                    })
                    .collect()
            };

            let compare = |a: &(i64, &SearchItem), b: &(i64, &SearchItem)| {
                b.0.cmp(&a.0)
                    .then_with(|| a.1.resource_name.cmp(&b.1.resource_name))
                    .then_with(|| a.1.object_name.cmp(&b.1.object_name))
                    .then_with(|| a.1.uuid.cmp(&b.1.uuid))
            };

            if matches.len() > MAX_RESULTS {
                matches.select_nth_unstable_by(MAX_RESULTS, compare);
                matches.truncate(MAX_RESULTS);
            }

            matches.sort_by(compare);
            self.results = Arc::new(
                matches.into_iter().map(|(score, item)| (score, (*item).clone())).collect(),
            );

            self.result_revision = revision;
            self.result_query = query_lower.clone();
        }

        // Keep the results alive independently of the mutable palette state.
        let results = Arc::clone(&self.results);
        let scored: Vec<_> = results.iter().map(|(score, item)| (*score, item)).collect();

        let retained = self
            .selected_uid
            .as_ref()
            .and_then(|uid| scored.iter().position(|(_, item)| &item.uuid == uid));
        let selection_disappeared = self.selected_uid.is_some() && retained.is_none();
        let current_selected =
            retained.unwrap_or_else(|| self.selected.min(scored.len().saturating_sub(1)));

        let mut new_selected = current_selected;
        if ctx.input(|i| i.key_pressed(Key::ArrowDown)) {
            new_selected = (current_selected + 1).min(scored.len().saturating_sub(1));
        }

        if ctx.input(|i| i.key_pressed(Key::ArrowUp)) {
            new_selected = current_selected.saturating_sub(1);
        }

        let enter_pressed = !selection_disappeared && ctx.input(|i| i.key_pressed(Key::Enter));

        let mut picked_idx: Option<usize> = None;
        let error = self.error.clone();

        // Search results must never determine window width or shift the input field.
        let palette_width = (ctx.content_rect().width() - 48.0).clamp(1.0, 680.0);
        let results_height = (ctx.content_rect().height() * 0.45).clamp(1.0, 360.0);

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
        let id = egui::Id::new("fluxion_command_palette");

        egui::Modal::new(id)
            .area(egui::Modal::default_area(id).anchor(Align2::CENTER_TOP, egui::vec2(0.0, 80.0)))
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha(80))
            .show(ctx, |ui| {
                ui.set_width(palette_width);
                ui.spacing_mut().item_spacing = Vec2::ZERO;

                let input_resp = ui.add(
                    TextEdit::singleline(&mut self.query)
                        .hint_text(
                            RichText::new("jump to resource or > command…")
                                .monospace()
                                .size(13.0)
                                .color(t.muted),
                        )
                        .font(FontId::proportional(14.0))
                        .text_color(t.title)
                        .margin(egui::Margin::symmetric(14, 14))
                        .desired_width((palette_width - 28.0).max(1.0)),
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
                ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, t.card_border));

                crate::ui::layout::cell(
                    ui,
                    ui.available_width(),
                    RichText::new(
                        error.as_deref().unwrap_or("Search resources or enter a command"),
                    )
                    .size(11.0)
                    .color(if error.is_some() { t.err } else { t.muted }),
                );

                egui::Frame::NONE.inner_margin(egui::Margin::same(6)).show(ui, |ui| {
                    ScrollArea::vertical()
                        .id_salt("palette_results")
                        .max_height(results_height)
                        .min_scrolled_height(results_height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;

                            if let Some(prefix) = query_lower
                                .strip_prefix('>')
                                .or_else(|| query_lower.strip_prefix(':'))
                            {
                                let matches: Vec<_> = commands
                                    .iter()
                                    .copied()
                                    .filter(|command| command.starts_with(prefix.trim()))
                                    .collect();

                                let mut index = self.selected.min(matches.len().saturating_sub(1));
                                if ctx.input(|i| i.key_pressed(Key::ArrowDown)) {
                                    index = (index + 1).min(matches.len().saturating_sub(1));
                                }

                                if ctx.input(|i| i.key_pressed(Key::ArrowUp)) {
                                    index = index.saturating_sub(1);
                                }

                                new_selected = index;

                                for (row, command) in matches.iter().enumerate() {
                                    let response =
                                        ui.selectable_label(row == index, format!("> {command}"));
                                    if row == index
                                        && ctx.input(|i| {
                                            i.key_pressed(Key::ArrowDown)
                                                || i.key_pressed(Key::ArrowUp)
                                        })
                                    {
                                        response.scroll_to_me(Some(Align::Center));
                                    }
                                    if response.clicked() || (enter_pressed && row == index) {
                                        command_pick = Some((*command).to_string());
                                    }
                                }
                                if matches.is_empty() {
                                    ui.label("No matching commands");
                                }
                                return;
                            }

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
                                    Vec2::new(ui.available_width(), 42.0),
                                    Sense::click(),
                                );

                                if is_selected || resp.hovered() {
                                    ui.painter().rect(
                                        rect,
                                        2.0,
                                        if is_selected { t.selection } else { t.raised },
                                        if is_selected {
                                            Stroke::new(1.0, t.accent)
                                        } else {
                                            Stroke::NONE
                                        },
                                        egui::StrokeKind::Inside,
                                    );
                                }

                                let painter =
                                    ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                                let name_y = rect.top() + 13.0;
                                let meta_y = rect.top() + 29.0;
                                let name_color = if is_selected { t.accent } else { t.value };

                                let name_clip = rect.shrink2(Vec2::new(8.0, 0.0));
                                let meta = painter.layout_no_wrap(
                                    format!("{} · {}", item.type_.label(), item.object_name),
                                    FontId::proportional(11.0),
                                    t.muted,
                                );

                                let meta_clipped = meta.size().x > name_clip.width();
                                painter.with_clip_rect(name_clip.intersect(ui.clip_rect())).galley(
                                    Pos2::new(name_clip.left(), meta_y - meta.size().y * 0.5),
                                    meta,
                                    t.muted,
                                );

                                let name = painter.layout_no_wrap(
                                    item.resource_name.clone(),
                                    FontId::proportional(13.0),
                                    name_color,
                                );

                                let name_clipped = name.size().x > name_clip.width();
                                painter.with_clip_rect(name_clip.intersect(ui.clip_rect())).galley(
                                    Pos2::new(name_clip.left(), name_y - name.size().y * 0.5),
                                    name,
                                    name_color,
                                );

                                // A stationary mouse must NOT steal a keyboard selection.
                                if resp.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                                    new_selected = row;
                                }

                                if is_selected
                                    && ctx.input(|i| {
                                        i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowUp)
                                    })
                                {
                                    resp.scroll_to_me(Some(Align::Center));
                                }

                                if name_clipped || meta_clipped {
                                    resp.clone().on_hover_text(format!(
                                        "{} / {}",
                                        item.object_name, item.resource_name
                                    ));
                                }

                                resp.context_menu(|ui| {
                                    for (label, value) in [
                                        ("Copy name", &item.resource_name),
                                        ("Copy UID", &item.uuid),
                                    ] {
                                        if ui.button(label).clicked() {
                                            ui.ctx().copy_text(value.clone());
                                            ui.close();
                                        }
                                    }
                                });

                                if resp.clicked() || (is_selected && enter_pressed) {
                                    picked_idx = Some(row);
                                }
                            }
                        });
                });

                let y = ui.cursor().top();
                ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, t.card_border));
                egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new("Up / Down select · Enter open · Esc close")
                            .monospace()
                            .size(9.0)
                            .color(t.muted),
                    );
                });
            });

        if resp_changed {
            self.selected = 0;
            self.selected_uid = None;
            ctx.request_repaint();
            if !self.query.is_empty()
                && !self.query.starts_with('>')
                && !self.query.starts_with(':')
            {
                return Some(PaletteAction::Search(self.query.clone()));
            }
            return None;
        }

        self.selected = new_selected;
        self.selected_uid = if query_lower.starts_with('>') || query_lower.starts_with(':') {
            None
        } else {
            scored.get(new_selected).map(|(_, item)| item.uuid.clone())
        };

        if let Some(command) = command_pick {
            self.close();
            self.previous_focus = None;
            return Some(PaletteAction::Command(command));
        }

        let Some(idx) = picked_idx else {
            return None;
        };
        let Some(&(_, item)) = scored.get(idx) else {
            return None;
        };

        self.close();
        self.previous_focus = None;

        Some(PaletteAction::Selected(item.uuid.clone()))
    }
}
