mod position;
mod session;
mod shortcuts;
use crate::command::{Command, CommandBar};
use crate::config::{Config, SETTINGS};
use crate::document::Document;
use crate::layout::{line, next, previous, word, Layout};
use crate::menu::{Menu, ITEMS};
use crate::navigation::{Picker, Target};
use crate::search::Search;
use crate::{changes, editing, navigation};
use crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Completion {
    suffixes: Vec<String>,
    index: usize,
}

struct Drag {
    origin: Range<usize>,
    clicks: u8,
    x: usize,
    edge: isize,
}

pub enum Input {
    Editing,
    Find(Search),
    Commands(CommandBar),
    Panel(Panel),
    Settings(usize),
    Pick(Picker),
    ConfirmReload,
}

pub struct Panel {
    pub title: &'static str,
    pub rows: Vec<String>,
    pub offset: usize,
    pub left: usize,
    pub filter: String,
}

pub struct Editor {
    pub doc: Document,
    pub layout: Layout,
    pub gutter: usize,
    pub top: usize,
    pub height: usize,
    pub message: String,
    pub input: Input,
    pub screen: bool,
    pub menu: Option<Menu>,
    pub right_click_menu: bool,
    pub selection_changed: bool,
    pub config: Config,
    pub language: String,
    pub indent: String,
    pub left: usize,
    pub readonly: bool,
    pub locked: bool,
    pub config_snapshot: Option<String>,
    pub zen: bool,
    pub external: bool,
    pub changes: Vec<changes::Hunk>,
    pub syntax_dirty: bool,
    pub status_hits: Vec<(Range<usize>, &'static str)>,
    pub recent: Vec<PathBuf>,
    history: Vec<String>,
    last_matches: Vec<Range<usize>>,
    expires: Option<Instant>,
    quit_pending: bool,
    consumed_key: Option<KeyCode>,
    completion: Option<Completion>,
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
    Paste,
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
            indent: editing::detect(&doc.text),
            layout: Layout::configured(
                &doc.text,
                width - gutter,
                doc.text.len() <= 4 * 1024 * 1024,
                4,
            ),
            gutter,
            doc,
            top: 0,
            height,
            message: String::new(),
            input: Input::Editing,
            screen: false,
            menu: None,
            right_click_menu: false,
            selection_changed: false,
            config: Config::default(),
            language: String::new(),
            left: 0,
            readonly: false,
            locked: false,
            config_snapshot: None,
            zen: false,
            external: false,
            changes: Vec::new(),
            syntax_dirty: true,
            status_hits: Vec::new(),
            recent: Vec::new(),
            history: Vec::new(),
            last_matches: Vec::new(),
            expires: None,
            quit_pending: false,
            consumed_key: None,
            completion: None,
            goal: None,
            last_click: None,
            drag: None,
        }
    }

    pub fn resize(&mut self, width: usize, height: usize) {
        self.menu = None;
        self.drag = None;
        self.last_click = None;
        self.resize_body(width, height);
    }

    pub fn resize_body(&mut self, width: usize, height: usize) {
        let cursor = self.layout.row_at(self.doc.cursor);
        let visible = (self.top..self.top + self.height).contains(&cursor);
        self.height = height;
        if let Some(menu) = self.menu {
            self.menu = Menu::new(menu.x, menu.y, width, height).map(|mut fitted| {
                fitted.selected = menu.selected;
                fitted
            });
        }
        if let Input::Panel(p) = &mut self.input {
            p.offset = p.offset.min(p.rows.len().saturating_sub(height));
        }
        let lines = self.layout.rows.last().unwrap().number;
        self.gutter = gutter_width(
            width,
            lines,
            self.config.numbers != "off" && !self.screen && !self.zen,
        );
        if width - self.gutter != self.layout.width
            || self.layout.wrap != self.wrap()
            || self.config.tabsize != self.layout.tabsize
        {
            self.reflow(width - self.gutter);
        }
        // A transient status message can disappear on mouse-down. Don't
        // cancel the drag or move the text under the pointer in that case.
        if self.drag.is_some() {
            return;
        }
        // Don't jump back to the caret after the user has scrolled away.
        if visible {
            self.reveal();
        } else {
            self.scroll(0);
        }
        self.selection_changed = true;
    }

    fn reflow(&mut self, width: usize) {
        let start = self.layout.rows[self.top].range.start;
        self.layout = Layout::configured(&self.doc.text, width, self.wrap(), self.config.tabsize);
        if self.layout.wrap {
            self.left = 0;
        }
        self.top = self.layout.row_at(start);
        self.goal = None;
    }

    fn reveal(&mut self) {
        let (y, x) = self.layout.locate(&self.doc.text, self.doc.cursor);
        self.left = if self.layout.wrap {
            0
        } else {
            self.left
                .clamp((x + 1).saturating_sub(self.layout.width), x)
        };
        let extra = usize::from(matches!(&self.input,Input::Find(s) if s.replacement.is_some()));
        let height = self.height.saturating_sub(extra).max(1);
        self.top = self
            .top
            .min(self.layout.rows.len().saturating_sub(height))
            .clamp((y + 1).saturating_sub(height), y);
    }

    fn select(&mut self, anchor: usize, cursor: usize) {
        self.doc.whole_match = false;
        self.doc.extra.clear();
        if self.doc.anchor != self.doc.cursor || anchor != cursor {
            self.selection_changed = true;
        }
        self.doc.anchor = anchor;
        self.doc.cursor = cursor;
    }

    fn edited(&mut self) {
        self.last_matches.clear();
        let width = self.layout.width + self.gutter;
        let lines = self.doc.text.matches('\n').count() + 1;
        self.gutter = gutter_width(
            width,
            lines,
            self.config.numbers != "off" && !self.screen && !self.zen,
        );
        self.reflow(width - self.gutter);
        self.refresh_changes();
        self.selection_changed = true;
        self.reveal();
    }

    fn replace(&mut self, text: &str) {
        self.doc.replace(text);
        self.edited();
    }

    pub fn paste(&mut self, text: &str) {
        self.completion = None;
        self.menu = None;
        self.expires = None;
        self.message.clear();
        self.quit_pending = false;
        self.drag = None;
        if text.is_empty() {
            return;
        }
        let first = text.split(['\r', '\n']).next().unwrap();
        self.selection_changed = true;
        match &mut self.input {
            Input::Commands(bar) => {
                bar.insert(first);
                if let Some(query) = bar.text.strip_prefix('@') {
                    self.input = Input::Pick(Picker::symbols(&self.doc.text, query));
                }
            }
            Input::Pick(p) => p.paste(first),
            Input::Find(search) => {
                search.paste(&mut self.doc, first);
                self.reveal();
            }
            Input::Editing if self.readonly => self.notice("Read only"),
            Input::Editing => {
                let whole_file = self.doc.selection() == (0..self.doc.text.len());
                self.replace(&text.replace("\r\n", "\n").replace('\r', "\n"));
                if whole_file || first.len() != text.len() {
                    self.refresh_indent();
                }
            }
            _ => {}
        }
    }

    fn open_menu(&mut self, x: usize, y: usize) -> Action {
        self.quit_pending = false;
        self.input = Input::Editing;
        self.drag = None;
        self.last_click = None;
        self.expires = None;
        self.message.clear();
        self.menu = Menu::new(x, y, self.layout.width + self.gutter, self.height);
        if self.menu.is_none() {
            self.message = "^P :copy / :screen".into();
        }
        Action::Draw
    }

    fn execute(&mut self, cmd: Command) -> Action {
        use Command::*;
        if !matches!(cmd, Copy | Paste) || !matches!(self.input, Input::Find(_)) {
            self.input = Input::Editing;
        }
        self.menu = None;
        if self.readonly
            && matches!(
                cmd,
                Replace
                    | Save
                    | SaveAs(_)
                    | Undo
                    | Redo
                    | Lines(_)
                    | DeleteWordLeft
                    | DeleteWordRight
            )
        {
            self.notice("Read only");
            return Action::Draw;
        }
        match cmd {
            Copy => return Action::Osc52,
            Paste if self.readonly && matches!(self.input, Input::Editing) => {
                self.notice("Read only")
            }
            Paste => return Action::Paste,
            Menu => {
                let (y, x) = self.layout.locate(&self.doc.text, self.doc.cursor);
                return self.open_menu(
                    x.saturating_sub(self.left) + self.gutter,
                    y.saturating_sub(self.top),
                );
            }
            Quit => {
                if !self.doc.dirty() || self.quit_pending {
                    return Action::Quit;
                }
                self.quit_pending = true;
                self.message = "Unsaved · ^S save · ^C again to discard · Esc cancel".into();
            }
            Save => self.save(None),
            SaveAs(name) if name.is_empty() => self.command_prompt("saveas "),
            SaveAs(name) => self.save(Some(navigation::expand(&name))),
            SelectAll => {
                self.select(0, self.doc.text.len());
                self.reveal();
            }
            SelectNext => {
                self.select_next();
                if self.screen {
                    return self.toggle_screen();
                }
            }
            WordLeft | WordRight => self.move_word(cmd == WordLeft, false),
            SelectWordLeft | SelectWordRight => self.move_word(cmd == SelectWordLeft, true),
            DeleteWordLeft | DeleteWordRight => self.delete(cmd == DeleteWordLeft, true),
            Back | Forward => {
                if let Some(pos) = self.doc.revisit(cmd == Back) {
                    self.go_to(pos);
                } else {
                    self.notice("No more locations");
                }
            }
            Bracket => self.jump_bracket(),
            Find | Replace => {
                self.doc.whole_match = false;
                self.doc.extra.clear();
                self.input = Input::Find(Search::new(&mut self.doc, cmd == Replace));
                self.reveal();
                self.selection_changed = true;
                if self.screen {
                    return self.toggle_screen();
                }
            }
            Undo | Redo => {
                if cmd == Undo {
                    self.doc.undo();
                } else {
                    self.doc.redo();
                }
                self.refresh_indent();
                self.edited();
                if self.screen && !self.doc.extra.is_empty() {
                    return self.toggle_screen();
                }
            }
            Lines(_) if !self.doc.extra.is_empty() => self.notice("Esc for a single cursor first"),
            Lines(name) => match editing::lines(&mut self.doc, name, &self.language) {
                Ok(()) => self.edited(),
                Err(msg) => self.notice(msg),
            },
            Goto(spec) => {
                if spec.is_empty() {
                    self.command_prompt("goto ");
                } else if let Some(pos) =
                    navigation::location(&self.doc.text, self.doc.cursor, &spec)
                {
                    self.jump(pos);
                } else {
                    self.message = "Expected line[:column], +/-lines or percent".into();
                }
            }
            Info => self.info(),
            Help => self.panel(
                "Help",
                crate::command::HELP.iter().map(|s| s.to_string()).collect(),
            ),
            Screen => return self.toggle_screen(),
            Set(name, value) => self.setting(name, &value),
            Config => self.input = Input::Settings(0),
            ConfigSave if self.readonly => self.notice("Read only"),
            ConfigSave => match self.config.save(&mut self.config_snapshot) {
                Ok(()) => self.notice("Saved ~/.ji.yaml"),
                Err(err) => self.message = format!("Config: {err}"),
            },
            ConfigReset => {
                self.apply_config(Default::default());
                self.notice("Defaults restored · config save to persist");
            }
            Zen => {
                self.zen = !self.zen;
                self.relayout();
            }
            Readonly => {
                if self.locked {
                    self.notice("Read only (-R)");
                } else {
                    self.readonly = !self.readonly;
                }
            }
            Reload if self.doc.dirty() => self.input = Input::ConfirmReload,
            Reload => self.reload(),
            Changes => self.diff("changes"),
            Diff(base) => self.diff(&base),
            NextChange | PrevChange => self.next_change(cmd == NextChange),
            Open(path) if path.is_empty() => {
                self.input = Input::Pick(Picker::files(Path::new(".")))
            }
            Open(path) => self.open(navigation::expand(&path)),
            Recent => self.input = Input::Pick(Picker::recent(&self.recent)),
            Symbols(query) => self.input = Input::Pick(Picker::symbols(&self.doc.text, &query)),
            History => self.command_prompt("history "),
        }
        Action::Draw
    }

    fn find_key(&mut self, key: KeyEvent) -> Action {
        let Input::Find(search) = &mut self.input else {
            unreachable!()
        };
        self.selection_changed = true;
        if key.code == KeyCode::Esc {
            if self.readonly {
                self.last_matches = std::mem::take(&mut search.matches);
            }
            self.input = Input::Editing;
            return Action::Draw;
        }
        if let Some(message) = search.key(&mut self.doc, key) {
            self.input = Input::Editing;
            self.notice(message);
            self.edited();
        } else {
            self.reveal();
        }
        Action::Draw
    }

    fn popup_key(&mut self, key: KeyEvent) -> Action {
        use KeyCode::*;
        if key.code == Esc {
            self.input = Input::Editing;
            return Action::Draw;
        }
        match &mut self.input {
            Input::Commands(bar) => {
                if let Some(cmd) = bar.key(key, !self.doc.selection().is_empty()) {
                    let text = bar.text.trim().to_owned();
                    if !text.is_empty() && !matches!(cmd, Command::History) {
                        self.history.retain(|prev| *prev != text);
                        self.history.insert(0, text);
                        self.history.truncate(80);
                    }
                    return self.execute(cmd);
                }
                if let Some(query) = bar.text.strip_prefix('@') {
                    self.input = Input::Pick(Picker::symbols(&self.doc.text, query));
                }
            }
            Input::Settings(i) => {
                let n = SETTINGS.len();
                match key.code {
                    Up => *i = (*i + n - 1) % n,
                    Down => *i = (*i + 1) % n,
                    Left | Right | Enter => {
                        let mut next = self.config.clone();
                        next.cycle(SETTINGS[*i], key.code != Left);
                        self.apply_config(next);
                    }
                    Char('s') if key.modifiers == KeyModifiers::CONTROL => {
                        return self.execute(Command::ConfigSave)
                    }
                    _ => {}
                }
            }
            Input::Panel(panel) => match key.code {
                Enter => self.input = Input::Editing,
                Left => panel.left = panel.left.saturating_sub(8),
                Right => {
                    let visible = panel.filtered().skip(panel.offset).take(self.height);
                    let end = visible.map(|line| line.chars().count()).max().unwrap_or(0);
                    panel.left = (panel.left + 8).min(end.saturating_sub(1));
                }
                Home => panel.left = 0,
                Up | PageUp => {
                    panel.offset =
                        panel
                            .offset
                            .saturating_sub(if key.code == Up { 1 } else { self.height })
                }
                Down | PageDown => {
                    let count = panel.filtered().count();
                    let max = count.saturating_sub(self.height);
                    panel.offset =
                        (panel.offset + if key.code == Down { 1 } else { self.height }).min(max);
                }
                Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    panel.filter.push(c);
                    panel.left = 0;
                    panel.offset = 0;
                }
                Backspace => {
                    panel.filter.pop();
                    panel.left = 0;
                    panel.offset = 0;
                }
                _ => {}
            },
            Input::Pick(p) => {
                if let Some(target) = p.key(key) {
                    self.input = Input::Editing;
                    match target {
                        Target::File(path) => self.open(path),
                        Target::Position(pos) => self.jump(pos),
                    }
                }
            }
            Input::ConfirmReload => {
                self.input = Input::Editing;
                if key.code == Char('y') && key.modifiers.is_empty() {
                    self.reload();
                }
            }
            _ => unreachable!(),
        }
        Action::Draw
    }

    pub fn key(&mut self, key: KeyEvent) -> Action {
        // The host can invalidate a selection snapshot even when a popup
        // consumes the key without changing the selected text.
        let overlay = self.menu.is_some() || !matches!(self.input, Input::Editing);
        // Do not let a held confirmation key turn into a document edit after
        // closing a prompt. Legacy terminals report only fresh presses.
        if key.kind == KeyEventKind::Repeat && self.consumed_key == Some(key.code) {
            return Action::Ignore;
        }
        if key.kind == KeyEventKind::Press {
            let dismiss = key.code == KeyCode::Esc && (self.screen || self.quit_pending);
            self.consumed_key = (dismiss
                || matches!(self.input, Input::ConfirmReload)
                || (overlay && matches!(key.code, KeyCode::Enter | KeyCode::Esc))
                || (self.readonly && key.code == KeyCode::Char('i')))
            .then_some(key.code);
        }
        let action = self.handle_key(key);
        if overlay {
            self.selection_changed = true;
            if action == Action::Ignore {
                return Action::Draw;
            }
        }
        action
    }

    fn complete_word(&mut self, previous: Option<Completion>) -> bool {
        let completion = if let Some(mut cycle) = previous {
            // Only consecutive Tabs share an edit. Replace the previous
            // suffix in history so one undo restores the typed prefix.
            self.doc.undo();
            cycle.index = (cycle.index + 1) % cycle.suffixes.len();
            cycle
        } else {
            if self.large() {
                return false;
            }
            let suffixes = crate::search::completions(&self.doc.text, self.doc.cursor);
            if suffixes.is_empty() {
                return false;
            }
            Completion { suffixes, index: 0 }
        };
        self.replace(&completion.suffixes[completion.index]);
        let count = completion.suffixes.len();
        if count > 1 {
            self.notice(format!(
                "Word {}/{count} · Tab next · ^Z undo",
                completion.index + 1
            ));
            self.completion = Some(completion);
        }
        true
    }

    fn handle_key(&mut self, mut key: KeyEvent) -> Action {
        use KeyCode::*;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let command = key
            .modifiers
            .intersects(KeyModifiers::SUPER | KeyModifiers::META);
        if matches!(key.code, F(_))
            || (key.kind == KeyEventKind::Repeat
                && ctrl
                && matches!(key.code, Char('c' | 'q' | 'p')))
        {
            return Action::Ignore;
        }
        let completion = self.completion.take();
        if let Some(mut menu) = self.menu.take() {
            match key.code {
                Esc => return Action::Draw,
                Up | Down => {
                    menu.navigate(key.code);
                    self.menu = Some(menu);
                    return Action::Draw;
                }
                Enter => return self.execute(ITEMS[menu.selected].0.clone()),
                _ if !ctrl && !command => return Action::Draw,
                _ => {}
            }
        }
        self.expires = None;
        self.message.clear();
        self.drag = None;
        self.last_click = None;
        if key.modifiers == KeyModifiers::CONTROL && matches!(key.code, Char('c' | 'q')) {
            return self.execute(Command::Quit);
        }
        let cancel_quit = self.quit_pending && key.code == Esc;
        self.quit_pending = false;
        if cancel_quit {
            return Action::Draw;
        }
        if key.modifiers == KeyModifiers::CONTROL && key.code == Char('p') {
            if matches!(self.input, Input::Commands(_)) {
                self.input = Input::Editing;
            } else {
                self.command_prompt("");
            }
            self.selection_changed = true;
            return Action::Draw;
        }
        // Legacy terminals may send Ctrl+Shift+V as plain Ctrl+V.
        if matches!(key.code, Char('v' | 'V'))
            && (command || ctrl)
            && !key.modifiers.contains(KeyModifiers::ALT)
        {
            if matches!(self.input, Input::Commands(_) | Input::Pick(_)) {
                return Action::Paste;
            }
            if matches!(self.input, Input::Editing | Input::Find(_)) {
                return self.execute(Command::Paste);
            }
        }
        if !matches!(self.input, Input::Editing | Input::Find(_)) {
            return self.popup_key(key);
        }
        if self.screen && key.code == Esc {
            return self.execute(Command::Screen);
        }
        if matches!(self.input, Input::Editing) {
            // 0x08 may be plain Backspace. Only an explicit modified
            // Backspace event is unambiguous enough to delete a word.
            if key.code == Char('h') && key.modifiers == KeyModifiers::CONTROL {
                key.code = Backspace;
                key.modifiers = KeyModifiers::NONE;
            }
            if let Some(cmd) = shortcuts::shortcut(key) {
                return self.execute(cmd);
            }
        }
        // CSI-u can distinguish modified letters that legacy terminals collapse
        // into the same byte. Never turn Ctrl+Shift+C into the exit shortcut.
        if let Char(c) = key.code {
            let letter = c.to_ascii_lowercase();
            if command || (ctrl && (shift || c.is_ascii_uppercase())) {
                match letter {
                    'c' => return self.execute(Command::Copy),
                    'z' if shift || c.is_ascii_uppercase() => {
                        key = KeyEvent::new(Char('y'), KeyModifiers::CONTROL)
                    }
                    's' | 'a' | 'f' | 'z' | 'y' if command => {
                        key = KeyEvent::new(Char(letter), KeyModifiers::CONTROL)
                    }
                    _ => return Action::Draw,
                }
            }
        } else if command {
            key.code = match key.code {
                Left => Home,
                Right => End,
                code => code,
            };
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if matches!(&self.input,Input::Find(s) if s.replacing) && ctrl && key.code == Char('a') {
            return self.find_key(key);
        }
        if ctrl {
            match key.code {
                Char('k') if key.modifiers == KeyModifiers::CONTROL => {
                    return self.execute(Command::Copy)
                }
                Char('s') => return self.execute(Command::Save),
                Char('a') => return self.execute(Command::SelectAll),
                Char('f') => return self.execute(Command::Find),
                _ => {}
            }
        }
        let pos = self.doc.cursor;
        let selection = self.doc.selection();
        if matches!(self.input, Input::Find(_)) {
            return self.find_key(key);
        }
        if self.readonly && !ctrl {
            match key.code {
                Char('j') => key.code = Down,
                Char('k') => key.code = Up,
                Char('h') => key.code = Left,
                Char('l') => key.code = Right,
                Char('g') => {
                    self.jump(0);
                    return Action::Draw;
                }
                Char('G') => {
                    self.jump(self.doc.text.len());
                    return Action::Draw;
                }
                Char('/') => return self.execute(Command::Find),
                Char('n' | 'N') => {
                    self.repeat_find(key.code == Char('N'));
                    return Action::Draw;
                }
                Char('q') => return self.execute(Command::Quit),
                Char('i') => return self.execute(Command::Readonly),
                _ => {}
            }
        }
        if self.readonly
            && matches!(
                key.code,
                Backspace | Delete | Enter | Tab | BackTab | Char(_)
            )
        {
            self.notice("Read only");
            return Action::Draw;
        }
        let single = self.doc.extra.is_empty();
        if single
            && key.code == Tab
            && key.modifiers.is_empty()
            && self.config.completion
            && selection.is_empty()
            && self.complete_word(completion)
        {
            return Action::Draw;
        }
        if single
            && !ctrl
            && !command
            && !key.modifiers.contains(KeyModifiers::ALT)
            && editing::edit(
                &mut self.doc,
                key,
                &self.indent,
                self.config.autoindent,
                self.config.pairs,
                &self.language,
                self.config.tabsize,
            )
        {
            self.edited();
            return Action::Draw;
        }
        if !matches!(key.code, Up | Down | PageUp | PageDown) {
            self.goal = None;
        }
        let text = &self.doc.text;
        let target = match key.code {
            Char('z') if ctrl => return self.execute(Command::Undo),
            Char('y') if ctrl => return self.execute(Command::Redo),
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
                self.delete(key.code == Backspace, false);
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
                    Tab => editing::unit(&self.indent),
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
        let pos = row
            .hit(text, self.left + x.saturating_sub(self.gutter))
            .start;
        // Padding after a wrapped row shares a byte offset with the next
        // row's first grapheme, but it isn't part of the next word.
        if clicks == 2 && pos < row.range.end {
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
        if matches!(event.kind, Down(_)) {
            self.completion = None;
        }
        let (x, y) = (event.column as usize, event.row as usize);
        if !matches!(self.input, Input::Editing | Input::Find(_)) {
            if event.kind == Down(MouseButton::Left) {
                self.input = Input::Editing;
                self.selection_changed = true;
                return Action::Draw;
            }
            if event.kind != Down(MouseButton::Right) || !self.right_click_menu {
                return Action::Ignore;
            }
        }
        if event.kind == Down(MouseButton::Right) {
            // A terminal can both forward this press and show its native menu.
            if self.right_click_menu {
                return self.open_menu(x, y);
            }
            return if self.menu.take().is_some() {
                Action::Draw
            } else {
                Action::Ignore
            };
        }
        if let Some(menu) = self.menu {
            if event.kind == Down(MouseButton::Left) {
                self.menu = None;
                return menu
                    .click(x, y)
                    .map_or(Action::Draw, |item| self.execute(item));
            }
            if !matches!(event.kind, ScrollUp | ScrollDown) {
                return Action::Ignore;
            }
            self.menu = None;
        }
        match event.kind {
            ScrollUp | ScrollDown => self.scroll(if event.kind == ScrollUp {
                -(self.config.scroll as isize)
            } else {
                self.config.scroll as isize
            }),
            Down(MouseButton::Left) if y == self.height => {
                if let Some((_, text)) = self
                    .status_hits
                    .iter()
                    .find(|(range, _)| range.contains(&x))
                {
                    self.command_prompt(text);
                    return Action::Draw;
                }
                return Action::Ignore;
            }
            Down(MouseButton::Left) if y < self.height => {
                self.input = Input::Editing;
                self.expires = None;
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
                // A horizontal drag along the first/last line must not
                // start selecting additional rows while the pointer rests.
                let origin = self.layout.row_at(drag.origin.start);
                drag.edge = if y == 0 && origin > self.top {
                    -1
                } else if y >= self.height || (y == self.height - 1 && origin < self.top + y) {
                    1
                } else {
                    0
                };
                drag.x = x;
                self.extend(x, y.min(self.height - 1));
            }
            Up(MouseButton::Left) => {
                // Also refresh after a status-bar click or a dismissed menu.
                self.extend(x, y.min(self.height - 1));
                if self
                    .drag
                    .as_ref()
                    .is_some_and(|drag| drag.clicks == 1 && !self.doc.selection().is_empty())
                {
                    self.last_click = None;
                }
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
