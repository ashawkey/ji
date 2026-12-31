use super::*;
use std::fs;
use unicode_segmentation::UnicodeSegmentation;

impl Panel {
    pub fn filtered(&self) -> impl Iterator<Item = &String> {
        let needle = self.filter.to_lowercase();
        self.rows
            .iter()
            .filter(move |s| needle.is_empty() || s.to_lowercase().contains(&needle))
    }
}

impl Editor {
    pub fn large(&self) -> bool {
        self.doc.text.len() > 4 * 1024 * 1024
    }
    pub(super) fn wrap(&self) -> bool {
        self.config.wrap && !self.large()
    }
    pub(super) fn relayout(&mut self) {
        self.resize(self.layout.width + self.gutter, self.height);
    }
    pub(super) fn toggle_screen(&mut self) -> Action {
        // Screen copy hides selection marks; don't leave invisible edit targets.
        if !self.screen {
            self.doc.extra.clear();
        }
        self.screen = !self.screen;
        self.relayout();
        Action::ToggleMouse
    }
    pub fn status_visible(&self) -> bool {
        (self.config.status && !self.zen)
            || !matches!(self.input, Input::Editing)
            || self.menu.is_some()
            || !self.doc.extra.is_empty()
            || self.screen
            || self.external
            || !self.message.is_empty()
            || self.readonly
    }
    pub fn notice(&mut self, message: impl Into<String>) {
        self.message = message.into();
        self.expires = Some(Instant::now() + Duration::from_secs(2));
    }
    pub fn maintenance(&mut self) -> bool {
        let mut redraw = false;
        if self.expires.is_some_and(|t| Instant::now() >= t) {
            self.expires = None;
            self.message.clear();
            redraw = true;
        }
        let external = self.doc.external_change().unwrap_or(true);
        if self.external != external {
            self.external = external;
            if external && self.expires.is_some() {
                self.message.clear();
                self.expires = None;
            }
            redraw = true;
        }
        redraw
    }
    pub(super) fn panel(&mut self, title: &'static str, rows: Vec<String>) {
        self.input = Input::Panel(Panel {
            title,
            rows,
            offset: 0,
            left: 0,
            filter: String::new(),
        });
    }
    pub(super) fn info(&mut self) {
        let doc = &self.doc;
        let path = if doc.path().as_os_str().is_empty() {
            "[stdin]".into()
        } else {
            std::path::absolute(doc.path())
                .unwrap_or_else(|_| doc.path().into())
                .display()
                .to_string()
        };
        let lines = self.layout.rows.last().unwrap().number;
        self.panel(
            "File info",
            vec![
                path,
                format!(
                    "{} bytes · UTF-8 · {}",
                    if doc.dirty() {
                        doc.text.len() + if doc.crlf() { lines - 1 } else { 0 }
                    } else {
                        doc.original_len()
                    },
                    if doc.crlf() { "CRLF" } else { "LF" }
                ),
                format!(
                    "{lines} lines · {} words · {} characters",
                    doc.text.unicode_words().count(),
                    doc.text.graphemes(true).count()
                ),
                format!(
                    "{} · indent {} · tab size {}",
                    self.language, self.indent, self.config.tabsize
                ),
                format!(
                    "{}{}",
                    if doc.dirty() {
                        "Modified"
                    } else {
                        "Unmodified"
                    },
                    if self.large() {
                        " · large file mode"
                    } else {
                        ""
                    }
                ),
            ],
        );
    }
    pub(super) fn command_prompt(&mut self, text: &str) {
        let mut bar = CommandBar {
            history: self.history.clone(),
            ..Default::default()
        };
        bar.insert(text);
        self.menu = None;
        self.drag = None;
        self.quit_pending = false;
        self.expires = None;
        self.message.clear();
        self.input = Input::Commands(bar);
    }
    pub fn theme(&self) -> String {
        if let Input::Commands(bar) = &self.input {
            if let Some(preview) = bar.preview() {
                return preview;
            }
        }
        self.config.theme.clone()
    }
    pub fn apply_config(&mut self, next: Config) {
        self.syntax_dirty |=
            self.config.language != next.language || self.config.highlight != next.highlight;
        let indent_changed = self.config.indent != next.indent;
        self.config = next;
        if indent_changed {
            self.refresh_indent();
        }
        self.relayout();
    }
    pub(super) fn setting(&mut self, name: &'static str, value: &str) {
        let mut config = self.config.clone();
        if let Err(e) = config.set(name, value) {
            self.command_prompt(&format!("{name} {value}"));
            if let Input::Commands(bar) = &mut self.input {
                bar.error = Some(e);
            }
            return;
        }
        if name == "indent" && self.config.indent == "auto" && config.indent == "auto" {
            self.refresh_indent();
        }
        self.apply_config(config);
        let label = match name {
            "theme" => "Theme",
            "numbers" => "Line numbers",
            _ => name,
        };
        self.notice(format!("{label}: {}", self.config.value(name)));
    }
    pub fn jump(&mut self, pos: usize) {
        if pos != self.doc.cursor {
            self.doc.record_jump(self.doc.cursor);
        }
        self.go_to(pos);
    }
    pub(super) fn go_to(&mut self, pos: usize) {
        self.goal = None;
        self.select(pos, pos);
        self.reveal();
    }
    pub(super) fn repeat_find(&mut self, back: bool) {
        let hits = &self.last_matches;
        if hits.is_empty() {
            self.notice("Use / to search");
            return;
        }
        let start = self.doc.selection().start;
        let i = if back {
            (hits.partition_point(|r| r.start < start) + hits.len() - 1) % hits.len()
        } else {
            hits.partition_point(|r| r.start <= start) % hits.len()
        };
        if hits[i].end != self.doc.cursor {
            self.doc.record_jump(self.doc.cursor);
        }
        self.select(hits[i].start, hits[i].end);
        self.reveal();
    }
    pub(super) fn save(&mut self, path: Option<PathBuf>) {
        if path.is_none() && self.doc.path().as_os_str().is_empty() {
            self.command_prompt("saveas ");
            return;
        }
        let old = self.doc.path().to_owned();
        let result = match path {
            Some(path) => self.doc.save_as(&path),
            None => self.doc.save(),
        };
        match result {
            Ok(()) => {
                if old != self.doc.path() {
                    self.remember_path(old);
                    self.syntax_dirty = true;
                }
                self.external = false;
                self.changes.clear();
                self.notice("Saved");
            }
            Err(e) => self.message = format!("Save failed: {e}"),
        }
    }
    fn remember_path(&mut self, path: PathBuf) {
        if !path.as_os_str().is_empty() {
            self.recent.retain(|p| p != &path);
            self.recent.insert(0, path);
            self.recent.truncate(32);
        }
    }
    pub(super) fn reload(&mut self) {
        let path = self.doc.path();
        match Document::load(path) {
            Ok(doc) => {
                let mut pos = self.doc.cursor.min(doc.text.len());
                while !doc.text.is_char_boundary(pos) {
                    pos -= 1;
                }
                self.switch(doc);
                self.go_to(pos);
                self.notice("Reloaded");
            }
            Err(e) => self.message = format!("Reload failed: {e}"),
        }
    }
    pub(super) fn open(&mut self, path: PathBuf) {
        if path.is_dir() {
            self.input = Input::Pick(Picker::files(&path));
            return;
        }
        if self.doc.dirty() {
            self.message = "Unsaved · save or saveas before opening another file".into();
            return;
        }
        let (path, loc) = navigation::split_path(&path);
        match Document::open(&path) {
            Ok(doc) => {
                self.remember_position();
                self.remember_path(self.doc.path().to_owned());
                self.switch(doc);
                self.initial_position(loc.as_deref());
            }
            Err(e) => self.message = format!("Open failed: {e}"),
        }
    }
    fn switch(&mut self, doc: Document) {
        self.top = 0;
        self.left = 0;
        self.doc = doc;
        self.external = false;
        self.syntax_dirty = true;
        self.input = Input::Editing;
        self.refresh_indent();
        self.edited();
    }
    pub(super) fn refresh_indent(&mut self) {
        self.indent = if self.config.indent == "auto" {
            editing::detect(&self.doc.text)
        } else {
            self.config.indent.clone()
        };
    }
    pub(super) fn refresh_changes(&mut self) {
        self.changes =
            if self.doc.dirty() && self.doc.text.len().max(self.doc.original_len()) < 512 * 1024 {
                changes::markers(&self.doc.original(), &self.doc.text)
            } else {
                Vec::new()
            };
    }
    pub(super) fn next_change(&mut self, forward: bool) {
        if self.changes.is_empty() && self.doc.dirty() {
            self.changes = changes::markers(&self.doc.original(), &self.doc.text);
        }
        let line = self.layout.rows[self.layout.row_at(self.doc.cursor)].number;
        let hunk = if forward {
            self.changes
                .iter()
                .find(|h| h.line > line)
                .or(self.changes.first())
        } else {
            self.changes
                .iter()
                .rev()
                .find(|h| h.line < line)
                .or(self.changes.last())
        };
        if let Some(h) = hunk {
            let row = self
                .layout
                .rows
                .partition_point(|r| r.number < h.line)
                .min(self.layout.rows.len() - 1);
            self.jump(self.layout.rows[row].range.start);
        } else {
            self.notice("No changes");
        }
    }
    pub(super) fn diff(&mut self, base: &str) {
        let path = self.doc.path();
        let disk = || {
            if path.is_file() {
                fs::read_to_string(path)
            } else {
                Err(std::io::Error::other("not a regular file"))
            }
        };
        let (title, old) = match base {
            "changes" => ("Unsaved changes", Ok(self.doc.original().into_owned())),
            "disk" => ("Disk diff", disk()),
            "git" => ("Git HEAD diff", changes::git_head(path)),
            _ if self.doc.external_change().unwrap_or(true) => ("Disk diff", disk()),
            _ => ("Git HEAD diff", changes::git_head(path)),
        };
        match old {
            Ok(old) => {
                let old = if base != "changes" && old.contains("\r\n") {
                    old.replace("\r\n", "\n")
                } else {
                    old
                };
                let hunks = changes::compare(&old, &self.doc.text);
                if hunks.is_empty() {
                    self.notice("No changes");
                    return;
                }
                let mut rows = Vec::new();
                for h in hunks {
                    rows.push(format!("@@ line {} @@", h.line));
                    rows.extend(h.lines);
                }
                self.panel(title, rows);
            }
            Err(e) => self.message = format!("Diff failed: {e}"),
        }
    }
}
