use crate::document::Document;
use crate::layout::{line, next, previous, word, Layout};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use std::ops::Range;
use std::time::{Duration, Instant};

struct Drag {
    origin: Range<usize>,
    clicks: u8,
    x: usize,
    edge: isize,
}

pub struct Editor {
    pub doc: Document,
    pub layout: Layout,
    pub gutter: usize,
    pub top: usize,
    pub height: usize,
    pub message: String,
    pub query: Option<String>,
    pub screen: bool,
    pub selection_changed: bool,
    line_numbers: bool,
    quit_pending: bool,
    goal: Option<usize>,
    last_click: Option<(Instant, usize, u8)>,
    drag: Option<Drag>,
}

#[derive(PartialEq, Debug)]
pub enum Action {
    Draw,
    Ignore,
    Quit,
    ToggleMouse,
    Osc52,
}

fn gutter_width(width: usize, lines: usize, enabled: bool) -> usize {
    if enabled && width >= 26 {
        (lines.ilog10() as usize + 1).max(2) + 3
    } else {
        0
    }
}

impl Editor {
    pub fn new(doc: Document, width: usize, height: usize) -> Self {
        let gutter = gutter_width(width, doc.text.matches('\n').count() + 1, true);
        Self {
            layout: Layout::new(&doc.text, width - gutter),
            gutter,
            doc,
            top: 0,
            height,
            message: String::new(),
            query: None,
            screen: false,
            selection_changed: false,
            line_numbers: true,
            quit_pending: false,
            goal: None,
            last_click: None,
            drag: None,
        }
    }

    pub fn resize(&mut self, width: usize, height: usize) {
        let cursor = self.layout.row_at(self.doc.cursor);
        let visible = (self.top..self.top + self.height).contains(&cursor);
        self.height = height;
        let lines = self.layout.rows.last().unwrap().number;
        self.gutter = gutter_width(width, lines, self.line_numbers && !self.screen);
        if width - self.gutter != self.layout.width {
            self.reflow(width - self.gutter);
        }
        // Don't jump back to the caret after the user has scrolled away.
        if visible {
            self.reveal();
        } else {
            self.scroll(0);
        }
        self.drag = None;
        self.last_click = None;
        self.selection_changed = true;
    }

    fn reflow(&mut self, width: usize) {
        let start = self.layout.rows[self.top].range.start;
        self.layout = Layout::new(&self.doc.text, width);
        self.top = self.layout.row_at(start);
        self.goal = None;
    }

    fn reveal(&mut self) {
        let y = self.layout.row_at(self.doc.cursor);
        self.top = self
            .top
            .min(self.layout.rows.len().saturating_sub(self.height))
            .clamp((y + 1).saturating_sub(self.height), y);
    }

    fn select(&mut self, anchor: usize, cursor: usize) {
        if self.doc.anchor != self.doc.cursor || anchor != cursor {
            self.selection_changed = true;
        }
        self.doc.anchor = anchor;
        self.doc.cursor = cursor;
    }

    fn edited(&mut self) {
        let width = self.layout.width + self.gutter;
        let lines = self.doc.text.matches('\n').count() + 1;
        self.gutter = gutter_width(width, lines, self.line_numbers && !self.screen);
        self.reflow(width - self.gutter);
        self.selection_changed = true;
        self.reveal();
    }

    fn replace(&mut self, text: &str) {
        self.doc.replace(text);
        self.edited();
    }

    fn find(&mut self, from: usize) {
        let Some(query) = &self.query else {
            return;
        };
        if query.is_empty() {
            self.select(from, from);
            return;
        }
        let text = &self.doc.text;
        match text[from..]
            .find(query)
            .map(|i| i + from)
            .or_else(|| text.find(query))
        {
            Some(pos) => {
                self.select(pos, pos + query.len());
                self.reveal();
            }
            None => {
                self.message = "No match".into();
                self.select(from, from);
            }
        }
    }

    pub fn paste(&mut self, text: &str) {
        self.message.clear();
        self.quit_pending = false;
        self.drag = None;
        if text.is_empty() {
            return;
        }
        if let Some(query) = &mut self.query {
            query.push_str(text.lines().next().unwrap_or_default());
            self.find(self.doc.selection().start);
        } else {
            self.replace(&text.replace("\r\n", "\n").replace('\r', "\n"));
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> Action {
        use KeyCode::*;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        self.message.clear();
        self.drag = None;
        self.last_click = None;
        if ctrl && matches!(key.code, Char('c' | 'q')) {
            if !self.doc.dirty() || self.quit_pending {
                return Action::Quit;
            }
            self.query = None;
            self.quit_pending = true;
            self.message = "Unsaved · ^S save · ^C again to discard · Esc cancel".into();
            return Action::Draw;
        }
        self.quit_pending = false;
        let pos = self.doc.cursor;
        let selection = self.doc.selection();
        if ctrl && key.code == Char('s') {
            self.query = None;
            self.message = match self.doc.save() {
                Ok(()) => "Saved".into(),
                Err(err) => format!("Save failed: {err}"),
            };
            return Action::Draw;
        }
        if ctrl && key.code == Char('a') {
            self.query = None;
            self.select(0, self.doc.text.len());
            self.reveal();
            return Action::Draw;
        }
        if ctrl && key.code == Char('f') {
            self.query = Some(String::new());
            self.selection_changed = true;
            return Action::Draw;
        }
        if matches!(key.code, F(2) | F(3)) {
            let action = if key.code == F(2) {
                self.screen = !self.screen;
                Action::ToggleMouse
            } else {
                self.line_numbers = !self.line_numbers;
                Action::Draw
            };
            self.resize(self.layout.width + self.gutter, self.height);
            return action;
        }
        if let Some(query) = &mut self.query {
            match key.code {
                Esc => {
                    self.query = None;
                    self.selection_changed = true;
                    return Action::Draw;
                }
                Enter => {
                    self.find(selection.end);
                    return Action::Draw;
                }
                Backspace => query.truncate(previous(query, query.len())),
                Char(c) if !ctrl => query.push(c),
                _ => return Action::Ignore,
            }
            self.find(selection.start);
            return Action::Draw;
        }
        if !matches!(key.code, Up | Down | PageUp | PageDown) {
            self.goal = None;
        }
        let text = &self.doc.text;
        let target = match key.code {
            F(6) => return Action::Osc52,
            Char('z' | 'y') if ctrl => {
                if key.code == Char('y') || shift {
                    self.doc.redo();
                } else {
                    self.doc.undo();
                }
                self.edited();
                return Action::Draw;
            }
            Esc => pos,
            Left if !shift && !selection.is_empty() => selection.start,
            Right if !shift && !selection.is_empty() => selection.end,
            Left => previous(text, pos),
            Right => next(text, pos),
            Home if ctrl => 0,
            End if ctrl => text.len(),
            Home => line(text, pos).start,
            End => line(text, pos).end,
            Up | Down | PageUp | PageDown => {
                let (y, x) = self.layout.locate(text, pos);
                let step = if matches!(key.code, PageUp | PageDown) {
                    self.height
                } else {
                    1
                };
                let dest = if matches!(key.code, Up | PageUp) {
                    y.saturating_sub(step)
                } else {
                    (y + step).min(self.layout.rows.len() - 1)
                };
                self.layout
                    .vertical(text, dest, *self.goal.get_or_insert(x))
            }
            Backspace | Delete => {
                if selection.is_empty() {
                    self.doc.anchor = if key.code == Backspace {
                        previous(text, pos)
                    } else {
                        next(text, pos)
                    };
                }
                self.replace("");
                return Action::Draw;
            }
            Enter | Tab | Char(_)
                if !ctrl
                    && !key
                        .modifiers
                        .intersects(KeyModifiers::ALT | KeyModifiers::SUPER) =>
            {
                let mut bytes = [0; 4];
                self.replace(match key.code {
                    Enter => "\n",
                    Tab => "\t",
                    Char(c) => c.encode_utf8(&mut bytes),
                    _ => unreachable!(),
                });
                return Action::Draw;
            }
            _ => return Action::Ignore,
        };
        self.select(if shift { self.doc.anchor } else { target }, target);
        self.reveal();
        Action::Draw
    }

    fn hit(&self, x: usize, y: usize, clicks: u8) -> Range<usize> {
        let text = &self.doc.text;
        let Some(row) = self.layout.rows.get(self.top + y) else {
            return text.len()..text.len();
        };
        if clicks == 3 {
            let r = line(text, row.range.start);
            return r.start..(r.end + 1).min(text.len());
        }
        let pos = row.hit(text, x.saturating_sub(self.gutter)).start;
        if clicks == 2 {
            word(text, pos)
        } else {
            pos..pos
        }
    }

    fn extend(&mut self, x: usize, y: usize) {
        let Some(drag) = &self.drag else {
            return;
        };
        let range = self.hit(x, y, drag.clicks);
        if range.start < drag.origin.start {
            self.select(drag.origin.end, range.start);
        } else {
            self.select(drag.origin.start, range.end);
        }
    }

    fn scroll(&mut self, delta: isize) {
        self.top = self
            .top
            .saturating_add_signed(delta)
            .min(self.layout.rows.len().saturating_sub(self.height));
    }

    pub fn scrolling(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.edge != 0)
    }

    pub fn tick(&mut self) {
        if let Some(Drag { edge, x, .. }) = self.drag {
            self.scroll(edge);
            self.extend(x, if edge < 0 { 0 } else { self.height - 1 });
        }
    }

    pub fn mouse(&mut self, event: MouseEvent) -> Action {
        use MouseEventKind::*;
        let (x, y) = (event.column as usize, event.row as usize);
        match event.kind {
            ScrollUp | ScrollDown => self.scroll(if event.kind == ScrollUp { -3 } else { 3 }),
            Down(MouseButton::Left) if y < self.height => {
                self.query = None;
                self.message.clear();
                self.quit_pending = false;
                self.goal = None;
                let clicks = if x < self.gutter {
                    self.last_click = None;
                    3
                } else {
                    let pos = self.hit(x, y, 1).start;
                    let clicks = match self.last_click {
                        Some((at, old, n))
                            if pos == old && at.elapsed() < Duration::from_millis(400) =>
                        {
                            n % 3 + 1
                        }
                        _ => 1,
                    };
                    self.last_click = Some((Instant::now(), pos, clicks));
                    clicks
                };
                let origin = self.hit(x, y, clicks);
                self.select(origin.start, origin.end);
                self.drag = Some(self::Drag {
                    origin,
                    clicks,
                    x,
                    edge: 0,
                });
                self.selection_changed = true;
            }
            Drag(MouseButton::Left) if self.drag.is_some() => {
                self.last_click = None;
                let drag = self.drag.as_mut().unwrap();
                drag.edge = if y == 0 {
                    -1
                } else if y >= self.height - 1 {
                    1
                } else {
                    0
                };
                drag.x = x;
                self.extend(x, y.min(self.height - 1));
            }
            Up(MouseButton::Left) if self.drag.is_some() => {
                self.extend(x, y.min(self.height - 1));
                self.drag = None;
                self.selection_changed = true;
            }
            _ => return Action::Ignore,
        }
        Action::Draw
    }

    pub fn snapshot_ready(&self) -> bool {
        self.drag.is_none() && self.selection_changed && !self.screen
    }
}
