use crate::layout::{next, previous};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::HashMap;
use std::path::{is_separator, MAIN_SEPARATOR};
use std::sync::LazyLock;

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Set(&'static str, String),
    Screen,
    Copy,
    Menu,
    Help,
    Save,
    Quit,
    Find,
    Undo,
    Redo,
    SelectAll,
    SelectNext,
    Paste,
    Back,
    Forward,
    Bracket,
    WordLeft,
    WordRight,
    SelectWordLeft,
    SelectWordRight,
    DeleteWordLeft,
    DeleteWordRight,
    Goto(String),
    Symbols(String),
    Info,
    Replace,
    Lines(&'static str),
    Changes,
    NextChange,
    PrevChange,
    Diff(String),
    Reload,
    SaveAs(String),
    Open(String),
    Recent,
    Config,
    ConfigSave,
    ConfigReset,
    Readonly,
    Zen,
    History,
}

use Command::*;

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub description: &'static str,
    pub hint: &'static str,
    pub command: Command,
}

fn entry(name: &str, description: &'static str, hint: &'static str, command: Command) -> Entry {
    Entry {
        name: name.into(),
        description,
        hint,
        command,
    }
}

fn setting(name: &'static str, description: &'static str, hint: &'static str) -> Entry {
    entry(name, description, hint, Set(name, String::new()))
}

static COMMANDS: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    vec![
        setting("theme", "Change color theme", ""),
        setting("numbers", "Show line numbers", ""),
        entry("screen", "Use terminal mouse selection", "", Screen),
        entry("copy", "Copy selection to clipboard", "^K", Copy),
        entry("menu", "Open context menu", "", Menu),
        entry("help", "Show keyboard shortcuts", "", Help),
        entry("save", "Save file", ":w  ^S", Save),
        entry("quit", "Exit editor", ":q  ^C", Quit),
        entry("find", "Find text", "^F", Find),
        entry("undo", "Undo edit", "^Z", Undo),
        entry("redo", "Redo edit", "^Y", Redo),
        entry("selectall", "Select all text", "^A", SelectAll),
        entry(
            "selectnext",
            "Select word or next match",
            "Ctrl+D",
            SelectNext,
        ),
        entry("paste", "Paste local text", "^V", Paste),
        entry("back", "Go back to previous location", "Alt+Left", Back),
        entry(
            "forward",
            "Go forward to next location",
            "Alt+Right",
            Forward,
        ),
        entry(
            "bracket",
            "Jump to matching bracket",
            "Ctrl+Shift+\\",
            Bracket,
        ),
        entry("wordleft", "Move one word left", "Ctrl+Left", WordLeft),
        entry("wordright", "Move one word right", "Ctrl+Right", WordRight),
        entry(
            "selectwordleft",
            "Select one word left",
            "Ctrl+Shift+Left",
            SelectWordLeft,
        ),
        entry(
            "selectwordright",
            "Select one word right",
            "Ctrl+Shift+Right",
            SelectWordRight,
        ),
        entry(
            "deletewordleft",
            "Delete word to the left",
            "Ctrl+Backspace",
            DeleteWordLeft,
        ),
        entry(
            "deletewordright",
            "Delete word to the right",
            "Ctrl+Delete",
            DeleteWordRight,
        ),
        entry(
            "goto",
            "Jump to line or percent",
            "42 +5 50%",
            Goto(String::new()),
        ),
        entry("symbols", "Find a symbol", "@", Symbols(String::new())),
        entry("info", "Show file information", "", Info),
        entry("replace", "Find and replace", "", Replace),
        entry(
            "comment",
            "Toggle line comments",
            "Ctrl+/",
            Lines("comment"),
        ),
        entry(
            "deleteline",
            "Delete lines",
            "Ctrl+Shift+K",
            Lines("deleteline"),
        ),
        entry(
            "duplicate",
            "Duplicate lines down",
            "Alt+Shift+Down",
            Lines("duplicate"),
        ),
        entry(
            "duplicateup",
            "Duplicate lines up",
            "Alt+Shift+Up",
            Lines("duplicateup"),
        ),
        entry("moveup", "Move lines up", "Alt+Up", Lines("moveup")),
        entry("movedown", "Move lines down", "Alt+Down", Lines("movedown")),
        entry("changes", "List changes", "", Changes),
        entry("nextchange", "Go to next change", "", NextChange),
        entry("prevchange", "Go to previous change", "", PrevChange),
        entry("diff", "Compare changes", "disk/git", Diff(String::new())),
        entry("reload", "Reload file from disk", "", Reload),
        entry(
            "saveas",
            "Save to another path",
            "path",
            SaveAs(String::new()),
        ),
        entry("open", "Browse or open file", "[path]", Open(String::new())),
        entry("recent", "Open a recent file", "", Recent),
        entry("config", "Show configuration", "save/reset", Config),
        entry("readonly", "Toggle read-only mode", "", Readonly),
        entry("zen", "Toggle distraction-free mode", "", Zen),
        entry("history", "Search command history", "^R", History),
        setting("wrap", "Wrap long lines", ""),
        setting("guides", "Show indentation guides", ""),
        setting("whitespace", "Show whitespace", ""),
        setting("highlight", "Highlight syntax", ""),
        setting("autoindent", "Indent new lines", ""),
        setting("pairs", "Insert matching pairs", ""),
        setting("completion", "Complete words with Tab in text", ""),
        setting("status", "Show status bar", ""),
        setting("remember", "Remember file position", ""),
        setting("language", "Set syntax language", "auto/name"),
        setting("tabsize", "Set tab width", "columns"),
        setting("scroll", "Set scroll distance", "rows"),
        setting("indent", "Set indentation", "auto/tab/spaces"),
    ]
});

const THEMES: &[&str] = &[
    "light",
    "dark",
    "nord",
    "dracula",
    "gruvbox",
    "solarized",
    "monochrome",
];

impl Entry {
    fn values(&self) -> &'static [&'static str] {
        match self.command {
            Set("theme", _) => THEMES,
            Set("numbers", _) => &["on", "off", "relative"],
            Set("language", _) => &["auto"],
            Set("indent", _) => &["auto", "tab", "2", "4", "8"],
            Set("tabsize" | "scroll", _) => &["2", "4", "8"],
            Set(..) => &["on", "off"],
            Diff(_) => &["disk", "git"],
            Config => &["save", "reset"],
            _ => &[],
        }
    }

    fn argument(&self, value: &str) -> Entry {
        let command = match self.command {
            Set(key, _) => Set(key, value.into()),
            Goto(_) => Goto(value.into()),
            Symbols(_) => Symbols(value.into()),
            Open(_) => Open(value.into()),
            SaveAs(_) => SaveAs(value.into()),
            Diff(_) => Diff(value.into()),
            Config if value == "save" => ConfigSave,
            Config if value == "reset" => ConfigReset,
            _ => unreachable!(),
        };
        Entry {
            name: format!("{} {value}", self.name),
            description: self.description,
            hint: "",
            command,
        }
    }

    fn arguments(&self, arg: &str) -> Vec<Entry> {
        match self.command {
            Open(_) | Symbols(_) => return vec![self.argument(arg)],
            SaveAs(_) | Goto(_) if !arg.is_empty() => return vec![self.argument(arg)],
            Set("language", _) => {
                let prefix = arg.to_lowercase();
                let mut choices = crate::syntax::languages()
                    .iter()
                    .filter(|name| name.to_lowercase().starts_with(&prefix))
                    .map(|name| self.argument(name))
                    .collect::<Vec<_>>();
                if !arg.is_empty() && (choices.is_empty() || crate::syntax::valid_language(arg)) {
                    let full = format!("language {arg}");
                    choices.retain(|e| !e.name.eq_ignore_ascii_case(&full));
                    choices.insert(0, self.argument(arg));
                }
                return choices;
            }
            _ => {}
        }
        let prefix = arg.to_ascii_lowercase();
        let choices: Vec<_> = self
            .values()
            .iter()
            .filter(|v| v.starts_with(&prefix))
            .map(|v| self.argument(v))
            .collect();
        // Value lists are suggestions. Leave validation (including numeric ranges) to Config::set.
        if choices.is_empty() && !arg.is_empty() && matches!(self.command, Set(..)) {
            return vec![self.argument(arg)];
        }
        choices
    }

    // Only a complete command, an alias or an unambiguous prefix can run
    // without an explicit arrow selection. Keywords are for filtering only.
    fn accepts(&self, input: &str, others: &[Entry]) -> bool {
        if input.starts_with('@') || location(input.trim_end()) {
            return true;
        }
        let input = input.to_ascii_lowercase();
        let prefix = match input.split_once(char::is_whitespace) {
            Some((name, arg)) => format!("{name} {}", arg.trim()),
            None => alias(&input).into(),
        };
        self.name.eq_ignore_ascii_case(&prefix)
            || (!prefix.is_empty()
                && !prefix.ends_with(' ')
                && self.name.to_ascii_lowercase().starts_with(&prefix)
                && !others
                    .iter()
                    .any(|e| e.name.to_ascii_lowercase().starts_with(&prefix)))
    }

    fn completion(&self) -> String {
        if !self.name.contains(' ')
            && (!self.values().is_empty()
                || matches!(
                    self.name.as_str(),
                    "goto" | "symbols" | "saveas" | "open" | "history"
                ))
        {
            format!("{} ", self.name)
        } else {
            self.name.clone()
        }
    }
}

pub const HELP: &[&str] = &[
    "Ctrl+P     Commands   |   Esc  Close",
    "Ctrl+S     Save       :save / :w",
    "Up/Down    Select     |   Tab  Complete",
    "Enter      Run command or find next",
    "Ctrl+R     :history in commands; Enter fills prompt",
    "Ctrl+C     Quit       :quit / :q",
    "Ctrl+F     Find       :find / :replace",
    "Find: Ctrl+T case, Ctrl+W word, Ctrl+R regex",
    "Replace: Tab switch, Enter one, Ctrl+A all",
    "Ctrl+A     Select all :selectall",
    "Ctrl+Z/Y   Undo/redo  :undo / :redo",
    "Tab at word end completes from current file,",
    "    repeat to cycle, Ctrl+Z undoes",
    "Shift+Arrow           Select text",
    "Ctrl+Left      Move one word left  :wordleft",
    "Ctrl+Right     Move one word right :wordright",
    "Ctrl+Shift+Left   Select by word :selectwordleft",
    "Ctrl+Shift+Right  Select by word :selectwordright",
    "Ctrl+Backspace Delete word left :deletewordleft",
    "Ctrl+Delete    Delete word right :deletewordright",
    "Ctrl+D  Select word, then next match :selectnext",
    "Multi-cursor: edit selected matches together",
    "Esc     Return to a single cursor",
    "Cmd+C / Ctrl+Shift+C  Copy if forwarded",
    "Cmd+V / Ctrl+Shift+V  Terminal paste",
    "Ctrl+V     Paste local clipboard (:paste)",
    ":screen    Terminal selection (Esc to resume)",
    "Ctrl+K     Copy selection via OSC 52 (:copy)",
    ":menu      Open context menu",
    "Alt+Left      Previous location :back",
    "Alt+Right     Next location     :forward",
    "Ctrl+Shift+\\  Jump to matching bracket :bracket",
    ":42 :3:5 :+5 :-3 :50% Jump to line / :goto",
    ":@name     Find a symbol / :symbols",
    ":open [path]  :saveas path  (Tab completes)",
    ":recent    Recent files    :info  File details",
    ":reload    Reload from disk   :readonly   :zen",
    "Ctrl+/         Toggle line comments :comment",
    "Ctrl+Shift+K   Delete lines         :deleteline",
    "Alt+Shift+Up   Duplicate lines up   :duplicateup",
    "Alt+Shift+Down Duplicate lines down :duplicate",
    "Alt+Up         Move lines up        :moveup",
    "Alt+Down       Move lines down      :movedown",
    ":changes   :nextchange  :prevchange",
    ":diff      Compare automatically or use disk/git",
    ":theme     Toggle; use Tab then arrows to preview",
    ":numbers   Toggle or specify on / off / relative",
    ":wrap :guides :whitespace :highlight  [on/off]",
    ":autoindent :pairs :status :remember  [on/off]",
    ":completion [on/off]  Text only, not command bar",
    ":language auto/name   :indent auto/tab/spaces",
    ":tabsize columns      :scroll rows",
    ":config    Settings   :config save / :config reset",
];

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn location(text: &str) -> bool {
    if let Some((line, column)) = text.split_once(':') {
        return digits(line) && digits(column);
    }
    digits(
        text.strip_prefix(['+', '-'])
            .or_else(|| text.strip_suffix('%'))
            .unwrap_or(text),
    )
}

fn alias(input: &str) -> &str {
    match input {
        "w" => "save",
        "q" => "quit",
        "n" => "numbers",
        "c" => "copy",
        _ => input,
    }
}

// Only read the directory on Tab, never on redraw or Enter. Complete a shared
// prefix first; if it cannot grow, offer the first match in lexical order.
fn complete_path(path: &str) -> Option<String> {
    let (dir, prefix) = path.split_at(path.rfind(is_separator).map_or(0, |i| i + 1));
    let folder = if let Some(relative) = dir.strip_prefix("~/") {
        std::env::home_dir()?.join(relative)
    } else if dir.is_empty() {
        ".".into()
    } else {
        dir.into()
    };
    let entries = std::fs::read_dir(folder).ok()?;
    let mut matches = entries.flatten().filter_map(|item| {
        let mut name = item.file_name().into_string().ok()?;
        if !name.starts_with(prefix) || name.chars().any(char::is_control) {
            return None;
        }
        if item.path().is_dir() {
            name.push(MAIN_SEPARATOR);
        }
        Some(name)
    });
    let mut first = matches.next()?;
    let mut common = first.clone();
    for name in matches {
        while !name.starts_with(&common) {
            common.pop();
        }
        first = first.min(name);
    }
    let suffix = if common.len() > prefix.len() {
        common
    } else {
        first
    };
    Some(format!("{dir}{suffix}"))
}

#[derive(Default)]
pub struct CommandBar {
    pub text: String,
    pub cursor: usize,
    pub selected: Option<usize>,
    pub error: Option<String>,
    pub history: Vec<String>,
}

impl CommandBar {
    pub fn candidates(&self, has_selection: bool) -> Vec<Entry> {
        let input = self.text.trim_start();
        let trimmed = input.trim_end();
        if let Some(query) = trimmed.strip_prefix('@') {
            return vec![entry(
                trimmed,
                "Find a symbol",
                "",
                Symbols(query.trim_start().into()),
            )];
        }
        if location(trimmed) {
            return vec![entry(
                trimmed,
                "Jump to line or percent",
                "",
                Goto(trimmed.into()),
            )];
        }
        if let Some((name, arg)) = input.split_once(char::is_whitespace) {
            let arg = arg.trim();
            if name.eq_ignore_ascii_case("history") {
                let query = arg.to_ascii_lowercase();
                return self
                    .history
                    .iter()
                    .filter(|s| s.to_ascii_lowercase().contains(&query))
                    .map(|s| entry(s, "Command history", "Fill", History))
                    .collect();
            }
            return COMMANDS
                .iter()
                .find(|e| e.name.eq_ignore_ascii_case(name))
                .map_or_else(Vec::new, |e| e.arguments(arg));
        }

        // Only rank commands within a match class. Keep parameter order fixed.
        let mut uses = HashMap::new();
        for name in self
            .history
            .iter()
            .filter_map(|line| line.split_whitespace().next())
        {
            *uses.entry(alias(name)).or_insert(0) += 1;
        }
        let input = input.to_ascii_lowercase();
        let mut results = Vec::new();
        for e in COMMANDS.iter() {
            if input.len() >= 2 {
                for value in e.values() {
                    if value.starts_with(&input) {
                        results.push((3, 0, e.argument(value)));
                    }
                }
            }
            let score = if input.is_empty() && has_selection && e.command == Copy {
                0
            } else if e.name == alias(&input) {
                1
            } else if e.name.starts_with(&input) {
                2
            } else if input.len() >= 2
                && (e.name.contains(&input) || e.description.to_ascii_lowercase().contains(&input))
            {
                4
            } else {
                continue;
            };
            let count = uses.get(e.name.as_str()).copied().unwrap_or(0);
            results.push((score, count, e.clone()));
        }
        results.sort_by_key(|(score, uses, _)| (*score, std::cmp::Reverse(*uses)));
        results.into_iter().map(|(_, _, e)| e).collect()
    }

    pub fn preview(&self) -> Option<String> {
        let index = self.selected?;
        let (name, arg) = self.text.trim_start().split_once(char::is_whitespace)?;
        if !name.eq_ignore_ascii_case("theme") {
            return None;
        }
        let prefix = arg.trim().to_ascii_lowercase();
        THEMES
            .iter()
            .filter(|value| value.starts_with(&prefix))
            .nth(index)
            .map(|value| value.to_string())
    }

    pub fn insert(&mut self, text: &str) {
        self.selected = None;
        self.error = None;
        self.text.insert_str(self.cursor, text);
        self.cursor += text.len();
    }

    fn fill(&mut self, text: String) {
        self.cursor = text.len();
        self.text = text;
        self.selected = None;
    }

    fn searching_history(&self) -> bool {
        self.text
            .trim_start()
            .split_once(char::is_whitespace)
            .is_some_and(|(name, _)| name.eq_ignore_ascii_case("history"))
    }

    fn choose(&mut self, key: KeyCode, has_selection: bool) -> Option<Command> {
        use KeyCode::*;
        let input = self.text.trim_start();
        let history = self.searching_history();
        if let (Tab, Some((name, path))) = (key, input.split_once(char::is_whitespace)) {
            if name.eq_ignore_ascii_case("open") || name.eq_ignore_ascii_case("saveas") {
                if let Some(path) = complete_path(path.trim_start()) {
                    self.fill(format!("{name} {path}"));
                } else {
                    self.error = Some("No matching path".into());
                }
                return None;
            }
        }
        let choices = self.candidates(has_selection);
        let index = self.selected.unwrap_or(0);
        let Some(choice) = choices.get(index) else {
            self.error = Some(
                if history {
                    "No matching history"
                } else {
                    "Unknown command or argument"
                }
                .into(),
            );
            return None;
        };
        match key {
            Up => self.selected = Some((index + choices.len() - 1) % choices.len()),
            Down => self.selected = Some((index + 1) % choices.len()),
            Tab | Enter if history => self.fill(choice.name.clone()),
            Tab => self.fill(choice.completion()),
            Enter => {
                if self.selected.is_none() && !choice.accepts(input, &choices[1..]) {
                    if !input.is_empty() {
                        self.error = Some("Select with arrows or Tab".into());
                    }
                } else {
                    // The editor records bar.text, not the unconfirmed filter or prefix.
                    self.fill(choice.name.clone());
                    return Some(choice.command.clone());
                }
            }
            _ => unreachable!(),
        }
        None
    }

    pub fn key(&mut self, key: KeyEvent, has_selection: bool) -> Option<Command> {
        use KeyCode::*;
        self.error = None;
        match key.code {
            Char('r' | 'R') if key.modifiers == KeyModifiers::CONTROL => {
                if self.searching_history() {
                    return self.choose(Down, has_selection);
                }
                self.fill(format!("history {}", self.text.trim_start()));
            }
            Up | Down | Enter | Tab => return self.choose(key.code, has_selection),
            Left => self.cursor = previous(&self.text, self.cursor),
            Right => self.cursor = next(&self.text, self.cursor),
            Home => self.cursor = 0,
            End => self.cursor = self.text.len(),
            Backspace => {
                let start = previous(&self.text, self.cursor);
                self.text.drain(start..self.cursor);
                self.cursor = start;
            }
            Delete => {
                self.text.drain(self.cursor..next(&self.text, self.cursor));
            }
            Char(c) if (key.modifiers - KeyModifiers::SHIFT).is_empty() && !c.is_control() => {
                self.insert(c.encode_utf8(&mut [0; 4]));
            }
            _ => return None,
        }
        self.selected = None;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use KeyCode::*;

    fn bar(text: &str) -> CommandBar {
        let mut bar = CommandBar::default();
        bar.insert(text);
        bar
    }

    fn enter(text: &str) -> Option<Command> {
        bar(text).key(Enter.into(), false)
    }

    #[test]
    fn aliases_do_not_turn_fuzzy_matches_into_commands() {
        assert_eq!(bar("").candidates(false)[0].name, "theme");
        assert_eq!(bar("").candidates(true)[0].name, "copy");
        assert_eq!(enter(""), None);
        for (input, expected) in [
            ("th", Set("theme", String::new())),
            ("n", Set("numbers", String::new())),
            ("NUM", Set("numbers", String::new())),
            ("c", Copy),
            ("comm", Lines("comment")),
            ("comp", Set("completion", String::new())),
            ("w", Save),
            ("q", Quit),
        ] {
            assert_eq!(enter(input), Some(expected), "{input}");
        }
        for (input, first) in [
            ("com", "comment"),
            ("color", "theme"),
            ("line", "numbers"),
            ("mouse", "screen"),
            ("clipboard", "copy"),
            ("dark", "theme dark"),
            ("numbers o", "numbers on"),
            ("s", "screen"),
            ("theme ", "theme light"),
        ] {
            let mut bar = bar(input);
            assert_eq!(bar.candidates(false)[0].name, first);
            assert_eq!(bar.key(Enter.into(), false), None);
            assert_eq!(bar.error.as_deref(), Some("Select with arrows or Tab"));
            bar.key(Tab.into(), false);
            assert!(bar.error.is_none());
            assert_eq!(bar.text.trim_end(), first);
        }
    }

    #[test]
    fn settings_keep_argument_order_and_only_arrows_preview_themes() {
        let mut b = bar("th");
        b.history = vec!["theme nord".into(), "theme dark".into()];
        b.key(Tab.into(), false);
        assert_eq!(b.text, "theme ");
        assert_eq!(b.preview(), None);
        for (index, value) in [
            "light",
            "dark",
            "nord",
            "dracula",
            "gruvbox",
            "solarized",
            "monochrome",
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(b.candidates(false)[index].name, format!("theme {value}"));
            assert_eq!(
                enter(&format!("theme {value}")),
                Some(Set("theme", (*value).into()))
            );
        }
        b.key(Down.into(), false);
        assert_eq!(b.preview().as_deref(), Some("dark"));
        b.key(Up.into(), false);
        assert_eq!(b.preview().as_deref(), Some("light"));
        b.key(Tab.into(), false);
        assert_eq!(b.preview(), None);
        assert_eq!(
            b.key(Enter.into(), false),
            Some(Set("theme", "light".into()))
        );
        for input in ["dark", "numbers ", "theme blue"] {
            let mut b = bar(input);
            b.key(Down.into(), false);
            assert_eq!(b.preview(), None);
        }
    }

    #[test]
    fn settings_pass_values_to_the_editor() {
        for key in [
            "wrap",
            "guides",
            "whitespace",
            "highlight",
            "autoindent",
            "pairs",
            "completion",
            "status",
            "remember",
        ] {
            assert_eq!(enter(key), Some(Set(key, String::new())));
            for value in ["on", "off"] {
                assert_eq!(
                    enter(&format!("{key} {value}")),
                    Some(Set(key, value.into()))
                );
            }
        }
        for (key, value) in [
            ("numbers", "relative"),
            ("language", "auto"),
            ("language", "Objective C++"),
            ("indent", "auto"),
            ("indent", "tab"),
            ("indent", "3"),
            ("scroll", "13"),
            ("tabsize", "999"),
            ("theme", "blue"),
        ] {
            assert_eq!(
                enter(&format!("{key} {value}")),
                Some(Set(key, value.into()))
            );
        }
        assert_eq!(enter("THEME  NO"), Some(Set("theme", "nord".into())));
    }

    #[test]
    fn navigation_and_file_arguments_preserve_case_and_spaces() {
        for target in ["12", "12:3", "+5", "-9", "40%"] {
            for input in [target.to_string(), format!("goto {target}")] {
                assert_eq!(enter(&input), Some(Goto(target.into())));
            }
        }
        for input in ["@", "symbols"] {
            assert_eq!(enter(input), Some(Symbols(String::new())));
        }
        for input in ["@Foo 中文", "symbols Foo 中文"] {
            assert_eq!(enter(input), Some(Symbols("Foo 中文".into())));
        }
        assert_eq!(enter("open"), Some(Open(String::new())));
        assert_eq!(
            enter("OPEN  Dir/文  件.txt"),
            Some(Open("Dir/文  件.txt".into()))
        );
        assert_eq!(enter("saveas New Name"), Some(SaveAs("New Name".into())));
        assert_eq!(enter("saveas"), Some(SaveAs(String::new())));
        assert_eq!(enter("goto"), Some(Goto(String::new())));
        assert_eq!(enter("saveas "), None);
    }

    #[test]
    fn path_tab_completes_directories_and_unicode_prefixes() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("Dir A");
        std::fs::create_dir(&dir).unwrap();
        for file in ["中文.txt", "中文.rs"] {
            std::fs::write(dir.join(file), "").unwrap();
        }
        for command in ["open", "saveas"] {
            let mut b = bar(&format!("{command} {}", root.path().join("Di").display()));
            b.key(Tab.into(), false);
            assert_eq!(
                b.text,
                format!("{command} {}{MAIN_SEPARATOR}", dir.display())
            );
            b.insert("中");
            b.key(Tab.into(), false);
            assert_eq!(b.text, format!("{command} {}", dir.join("中文.").display()));
            b.insert("t");
            b.key(Tab.into(), false);
            assert_eq!(
                b.text,
                format!("{command} {}", dir.join("中文.txt").display())
            );
            assert_eq!(b.cursor, b.text.len());
        }
    }

    #[test]
    fn history_filters_newest_first_and_only_fills_the_prompt() {
        let mut b = bar("THEME");
        b.history = vec![
            "open A".into(),
            "theme dark".into(),
            "theme nord".into(),
            "open B".into(),
            "open C".into(),
        ];
        let ctrl_r = KeyEvent::new(Char('r'), KeyModifiers::CONTROL);
        assert_eq!(b.key(ctrl_r, false), None);
        assert_eq!(b.candidates(false)[0].name, "theme dark");
        assert_eq!(b.key(ctrl_r, false), None);
        assert_eq!(b.key(Enter.into(), false), None);
        assert_eq!(b.text, "theme nord");
        assert_eq!(b.cursor, b.text.len());
        assert_eq!(
            b.key(Enter.into(), false),
            Some(Set("theme", "nord".into()))
        );
        b.fill(String::new());
        assert_eq!(b.candidates(false)[0].name, "open");
        assert_eq!(b.candidates(true)[0].name, "copy");
        b.insert("history ");
        assert_eq!(b.key(Tab.into(), false), None);
        assert_eq!(b.text, "open A");
        assert_eq!(enter("history"), Some(History));
        b.fill("history missing".into());
        assert_eq!(b.key(Enter.into(), false), None);
        assert!(b.error.is_some());
        assert_eq!(b.text, "history missing");
        b.fill("theme ".into());
        b.key(Down.into(), false);
        assert_eq!(
            b.key(Enter.into(), false),
            Some(Set("theme", "dark".into()))
        );
        assert_eq!(b.text, "theme dark");
    }

    #[test]
    fn editing_and_comparison_commands() {
        for name in [
            "comment",
            "deleteline",
            "duplicate",
            "duplicateup",
            "moveup",
            "movedown",
        ] {
            assert_eq!(enter(name), Some(Lines(name)));
        }
        for (input, expected) in [
            ("back", Back),
            ("forward", Forward),
            ("bracket", Bracket),
            ("selectnext", SelectNext),
            ("wordleft", WordLeft),
            ("wordright", WordRight),
            ("selectwordleft", SelectWordLeft),
            ("selectwordright", SelectWordRight),
            ("deletewordleft", DeleteWordLeft),
            ("deletewordright", DeleteWordRight),
            ("info", Info),
            ("replace", Replace),
            ("changes", Changes),
            ("nextchange", NextChange),
            ("prevchange", PrevChange),
            ("diff", Diff(String::new())),
            ("diff git", Diff("git".into())),
            ("diff disk", Diff("disk".into())),
            ("reload", Reload),
            ("recent", Recent),
            ("config", Config),
            ("config save", ConfigSave),
            ("config reset", ConfigReset),
            ("readonly", Readonly),
            ("zen", Zen),
            ("paste", Paste),
        ] {
            assert_eq!(enter(input), Some(expected), "{input}");
        }
        assert_eq!(enter("diff HEAD"), None);
        assert_eq!(enter("config unknown"), None);
    }
}
