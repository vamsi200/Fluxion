use std::sync::Arc;

use egui::{
    Color32, FontId, Margin, RichText, TextBuffer, TextEdit, TextFormat, Ui,
    cache::{ComputerMut, FrameCache},
    text::LayoutJob,
};

use super::OvTheme;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Palette {
    key: Color32,
    scalar: Color32,
    literal: Color32,
    punctuation: Color32,
    comment: Color32,
    text: Color32,
}

impl From<&OvTheme> for Palette {
    fn from(theme: &OvTheme) -> Self {
        Self {
            key: theme.accent,
            scalar: theme.link(),
            literal: theme.secondary(),
            punctuation: theme.muted,
            comment: theme.muted,
            text: theme.value,
        }
    }
}

fn append(job: &mut LayoutJob, text: &str, color: Color32) {
    if text.is_empty() {
        return;
    }
    job.append(
        text,
        0.0,
        TextFormat {
            font_id: FontId::monospace(12.0),
            color,
            ..Default::default()
        },
    );
}

/// Locate a block mapping separator and a comment outside quoted strings.
/// URL colons and hash characters inside a plain scalar are not delimiters.
fn delimiters(line: &str) -> (Option<usize>, Option<usize>) {
    let mut quote = None;
    let mut escaped = false;
    let mut colon = None;
    let mut chars = line.char_indices().peekable();
    let mut previous_whitespace = true;

    while let Some((index, ch)) = chars.next() {
        if let Some(active) = quote {
            if escaped {
                escaped = false;
            } else if active == '"' && ch == '\\' {
                escaped = true;
            } else if ch == active {
                if active == '\'' && chars.peek().is_some_and(|(_, next)| *next == '\'') {
                    chars.next();
                } else {
                    quote = None;
                }
            }
        } else {
            match ch {
                '#' if previous_whitespace => return (colon, Some(index)),
                ':' if colon.is_none()
                    && chars.peek().is_none_or(|(_, next)| next.is_whitespace()) =>
                {
                    colon = Some(index);
                },
                '\'' | '"' if previous_whitespace || index == 0 => quote = Some(ch),
                _ => {},
            }
        }
        previous_whitespace = ch.is_whitespace();
    }
    (colon, None)
}

fn is_literal(value: &str) -> bool {
    matches!(value, "true" | "false" | "True" | "False" | "null" | "Null" | "~")
        || value.parse::<f64>().is_ok()
}

fn highlight(source: &str, palette: Palette) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut block_indent = None;

    for raw in source.split_inclusive('\n') {
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        let indent = line.len() - line.trim_start().len();
        let trimmed = line.trim_start();
        if let Some(parent_indent) = block_indent {
            if trimmed.is_empty() || indent > parent_indent {
                append(&mut job, raw, palette.scalar);
                continue;
            }
            block_indent = None;
        }

        let (colon, comment) = delimiters(line);
        let end = comment.unwrap_or(line.len());

        if let Some(colon) = colon.filter(|index| *index < end) {
            let mut start = indent;
            if line[start..colon].starts_with("- ") {
                start += 2;
            }

            append(&mut job, &line[..start], palette.punctuation);
            append(&mut job, &line[start..colon], palette.key);
            append(&mut job, ":", palette.punctuation);

            let value = &line[colon + 1..end];
            let token = value.trim();
            if token.starts_with('|') || token.starts_with('>') {
                block_indent = Some(if start > indent { indent + 2 } else { indent });
            }

            let color = if is_literal(token) {
                palette.literal
            } else {
                palette.scalar
            };

            append(&mut job, value, color);
        } else {
            let content = &line[..end];
            let color = if is_literal(content.trim()) {
                palette.literal
            } else if content.trim_start().starts_with("- ") {
                palette.scalar
            } else {
                palette.text
            };
            append(&mut job, content, color);
        }
        append(&mut job, &line[end..], palette.comment);
        if raw.ends_with('\n') {
            append(&mut job, "\n", palette.text);
        }
    }

    debug_assert_eq!(job.text, source);
    job
}

/// Egui evicts unused entries, so old manifest text is not kept indefinitely.
#[derive(Default)]
struct Highlighter;

impl ComputerMut<(&str, Palette), Arc<LayoutJob>> for Highlighter {
    fn compute(&mut self, (source, palette): (&str, Palette)) -> Arc<LayoutJob> {
        Arc::new(highlight(source, palette))
    }
}

fn cached_job(ui: &Ui, source: &str, palette: Palette) -> LayoutJob {
    let cached = ui.ctx().memory_mut(|memory| {
        memory
            .caches
            .cache::<FrameCache<Arc<LayoutJob>, Highlighter>>()
            .get((source, palette))
            .clone()
    });
    // Never use cached text that differs from the editor buffer.
    if cached.text == source {
        (*cached).clone()
    } else {
        highlight(source, palette)
    }
}

const PREVIEW_HEIGHT: f32 = 800.0;

fn code_surface(ui: &mut Ui, theme: &OvTheme, text: &mut dyn TextBuffer, preview: bool) {
    let palette = Palette::from(theme);

    let mut layouter = |ui: &Ui, buffer: &dyn TextBuffer, width: f32| {
        let mut job = cached_job(ui, buffer.as_str(), palette);
        job.wrap.max_width = width.max(1.0);
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    };

    egui::Frame::NONE
        .fill(theme.terminal_bg)
        .corner_radius(4.0)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().max(1.0));
            let mut draw = |ui: &mut Ui| {
                ui.add(
                    TextEdit::multiline(text)
                        .frame(egui::Frame::NONE)
                        .font(FontId::monospace(12.0))
                        .desired_width(ui.available_width().max(1.0))
                        .desired_rows(1)
                        .layouter(&mut layouter),
                );
            };

            if preview {
                egui::ScrollArea::vertical()
                    .id_salt("yaml_preview_scroll")
                    .max_height(PREVIEW_HEIGHT)
                    .auto_shrink([false, false])
                    .show(ui, draw);
            } else {
                // The edit dialog already provides its own scroll area.
                draw(ui);
            }
        });
}

pub fn viewer(ui: &mut Ui, theme: &OvTheme, source: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Live manifest · read only").size(11.0).color(theme.muted));
        ui.label(
            RichText::new(format!("{} lines", source.lines().count()))
                .size(11.0)
                .color(theme.muted),
        );
    });

    ui.add_space(4.0);
    // &str implements an immutable TextBuffer, allowing selection and copy
    // without making the manifest editable.
    let mut read_only = source;
    code_surface(ui, theme, &mut read_only, true);
}

pub fn editor(ui: &mut Ui, theme: &OvTheme, draft: &mut String) {
    code_surface(ui, theme, draft, false);
}
