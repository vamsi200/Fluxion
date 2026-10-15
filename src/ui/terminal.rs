use crate::app::terminal::Term;
use crate::ui::OvTheme;
use egui::{
    Color32, Event, EventFilter, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
};
use egui::{Frame, Key, Modifiers, ScrollArea, TextEdit};
use termwiz::color::ColorAttribute;
use wezterm_term::{KeyCode, KeyModifiers, Terminal, TerminalSize};

pub enum TerminalType {
    Local,
    Pod,
}

pub struct TermLine {
    pub terminal_type: TerminalType,
    pub line: Vec<String>,
}

pub struct TerminalSession {
    pub id: String,
    pub command: String,
    pub terminal_type: TerminalType,
    pub term: Term,
    pub connected: bool,
    pub focus_pending: bool,
    pub size: (usize, usize),
}

impl TerminalSession {
    pub fn new(id: String, terminal_type: TerminalType, command: String, term: Term) -> Self {
        Self {
            id,
            command,
            terminal_type,
            term,
            connected: false,
            focus_pending: true,
            size: (0, 0),
        }
    }

    pub fn pump(&mut self) -> bool {
        let mut got = false;
        for _ in 0..512 {
            match self.term.reader.try_recv() {
                Ok(actions) => {
                    self.term.terminal.perform_actions(actions);
                    got = true;
                }
                Err(_) => break,
            }
        }
        if got {
            self.connected = true;
        }
        got
    }
}

fn map_key(k: egui::Key) -> Option<KeyCode> {
    use egui::Key::*;
    Some(match k {
        Enter => KeyCode::Enter,
        Backspace => KeyCode::Backspace,
        Tab => KeyCode::Tab,
        Escape => KeyCode::Escape,
        ArrowUp => KeyCode::UpArrow,
        ArrowDown => KeyCode::DownArrow,
        ArrowLeft => KeyCode::LeftArrow,
        ArrowRight => KeyCode::RightArrow,
        Home => KeyCode::Home,
        End => KeyCode::End,
        PageUp => KeyCode::PageUp,
        PageDown => KeyCode::PageDown,
        Delete => KeyCode::Delete,
        _ => return None,
    })
}

fn forward_input(ui: &egui::Ui, term: &mut wezterm_term::Terminal) {
    let events = ui.input(|i| i.events.clone());
    for ev in events {
        match ev {
            Event::Text(s) => {
                for ch in s.chars().filter(|c| !c.is_control()) {
                    let _ = term.key_down(KeyCode::Char(ch), KeyModifiers::NONE);
                }
            }
            Event::Paste(s) => {
                let _ = term.send_paste(&s);
            }
            Event::Copy => {
                let _ = term.key_down(KeyCode::Char('c'), KeyModifiers::CTRL);
            }
            Event::Cut => {
                let _ = term.key_down(KeyCode::Char('x'), KeyModifiers::CTRL);
            }
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                let mut m = KeyModifiers::NONE;
                if modifiers.ctrl {
                    m |= KeyModifiers::CTRL;
                }
                if modifiers.alt {
                    m |= KeyModifiers::ALT;
                }
                if modifiers.shift {
                    m |= KeyModifiers::SHIFT;
                }

                if let Some(code) = map_key(key) {
                    let _ = term.key_down(code, m);
                } else if modifiers.ctrl && !modifiers.alt {
                    let name = key.name();
                    if name.len() == 1 {
                        let c = name.chars().next().unwrap().to_ascii_lowercase();
                        let handled = !cfg!(target_os = "macos") && matches!(c, 'c' | 'x' | 'v');
                        if !handled {
                            let _ = term.key_down(KeyCode::Char(c), KeyModifiers::CTRL);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn to_c32(c: termwiz::color::SrgbaTuple) -> Color32 {
    let (r, g, b, a) = c.to_srgb_u8();
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

pub fn terminal_view(
    ui: &mut egui::Ui,
    t: &OvTheme,
    term: &mut TerminalSession,
) -> Option<(u16, u16)> {
    // let (dot, label) = if term.connected {
    //     (t.ok, "connected")
    // } else {
    //     (t.warn, "connecting")
    // };
    // ui.horizontal(|ui| {
    //     ui.label(RichText::new(label).monospace().size(10.0).color(t.muted));
    // });

    ui.label(
        RichText::new(&term.command)
            .monospace()
            .size(10.0)
            .color(t.muted),
    );
    ui.add_space(8.0);

    let font = FontId::monospace(12.0);
    let cell = ui
        .painter()
        .layout_no_wrap("M".into(), font.clone(), Color32::WHITE)
        .size();
    let avail = ui.available_size();
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(avail.x, avail.y.max(160.0)), Sense::click());
    let pad = 10.0;
    let cols = (((rect.width() - pad * 2.0) / cell.x).floor() as usize).max(2);
    let rows = (((rect.height() - pad * 2.0) / cell.y).floor() as usize).max(2);

    let id = resp.id;
    if term.focus_pending || resp.clicked() {
        ui.memory_mut(|m| m.request_focus(id));
        term.focus_pending = false;
    }
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            },
        )
    });
    let focused = ui.memory(|m| m.has_focus(id));
    if focused {
        forward_input(ui, &mut term.term.terminal);
    }

    let mut resized = None;
    if term.size != (rows, cols) {
        term.term.terminal.resize(TerminalSize {
            rows,
            cols,
            pixel_width: (cols as f32 * cell.x) as usize,
            pixel_height: (rows as f32 * cell.y) as usize,
            dpi: 0,
        });
        term.size = (rows, cols);
        resized = Some((rows as u16, cols as u16));
    }

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2.0, t.terminal_bg);
    painter.rect_stroke(
        rect,
        2.0,
        Stroke::new(1.0, if focused { t.accent } else { t.card_border }),
        StrokeKind::Inside,
    );

    let origin = rect.min + Vec2::splat(pad);
    let palette = term.term.terminal.palette();
    let screen = term.term.terminal.screen();
    let vis_rows = term.term.terminal.get_size().rows;
    let start = screen.phys_row(0);
    let lines = screen.lines_in_phys_range(start..start + vis_rows);

    for (r, line) in lines.iter().enumerate() {
        let y = origin.y + r as f32 * cell.y;

        // group neighbouring cells with the same colour into one text call
        let mut run = String::new();
        let mut run_col = 0usize;
        let mut run_color = t.value;
        let mut next_col = 0usize;

        for c in line.visible_cells() {
            let attrs = c.attrs();

            let mut fg = match attrs.foreground() {
                ColorAttribute::Default => t.value,
                a => to_c32(palette.resolve_fg(a)),
            };

            let mut bg = match attrs.background() {
                ColorAttribute::Default => None,
                a => Some(to_c32(palette.resolve_bg(a))),
            };

            if attrs.reverse() {
                let f = fg;
                fg = bg.unwrap_or(t.terminal_bg);
                bg = Some(f);
            }

            let col = c.cell_index();
            if let Some(bg) = bg {
                painter.rect_filled(
                    Rect::from_min_size(
                        Pos2::new(origin.x + col as f32 * cell.x, y),
                        Vec2::new(cell.x * c.width() as f32, cell.y),
                    ),
                    0.0,
                    bg,
                );
            }

            if fg != run_color || col != next_col {
                if !run.is_empty() {
                    painter.text(
                        Pos2::new(origin.x + run_col as f32 * cell.x, y),
                        egui::Align2::LEFT_TOP,
                        &run,
                        font.clone(),
                        run_color,
                    );
                    run.clear();
                }
                run_col = col;
                run_color = fg;
            }
            run.push_str(c.str());
            next_col = col + c.width();
        }
        if !run.is_empty() {
            painter.text(
                Pos2::new(origin.x + run_col as f32 * cell.x, y),
                egui::Align2::LEFT_TOP,
                &run,
                font.clone(),
                run_color,
            );
        }
    }

    // cursor
    let cur = term.term.terminal.cursor_pos();
    let cur_row = cur.y as isize - screen.visible_row_to_stable_row(0) as isize;
    if cur_row >= 0 && (cur_row as usize) < vis_rows {
        let r = Rect::from_min_size(
            Pos2::new(
                origin.x + cur.x as f32 * cell.x,
                origin.y + cur_row as f32 * cell.y,
            ),
            cell,
        );
        if focused {
            painter.rect_filled(r, 0.0, t.accent.gamma_multiply(0.7));
        } else {
            painter.rect_stroke(r, 0.0, Stroke::new(1.0, t.accent), StrokeKind::Inside);
        }
    }

    resized
}
