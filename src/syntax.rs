use std::{
    path::Path,
    sync::LazyLock,
    time::{Duration, Instant},
};
use two_face::re_exports::syntect::{
    highlighting::{
        Color, HighlightState, Highlighter, RangedHighlightIterator, StyleModifier, Theme,
        ThemeItem,
    },
    parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet},
};

#[cfg(test)]
pub fn theme(dark: bool) -> Theme {
    named_theme(if dark { "dark" } else { "light" })
}

fn color(rgb: u32) -> Color {
    let [_, r, g, b] = rgb.to_be_bytes();
    Color { r, g, b, a: 255 }
}

pub fn named_theme(name: &str) -> Theme {
    // All palettes use the same Sublime Text scopes, in this order.
    const SCOPES: [&str; 10] = [
        "comment, punctuation.definition.comment",
        "keyword, storage, constant.language, entity.name.tag",
        "keyword.control, storage.modifier, markup.bold, markup.heading",
        "keyword.operator, punctuation.separator, punctuation.accessor",
        "string, markup.raw, markup.deleted",
        "constant.numeric, constant.other, constant.character, markup.inserted",
        "entity.name.function, support.function, variable.function, meta.function-call.python",
        "entity.name.type, entity.name.class, entity.other.inherited-class, support.type, support.class, storage.type.primitive",
        "variable, entity.other.attribute-name, meta.mapping.key, meta.mapping.key string, support.type.property-name, markup.underline.link",
        "variable.language, constant.language.boolean, constant.language.null",
    ];
    #[rustfmt::skip]
    let (foreground, palette): (u32, [u32; SCOPES.len()]) = match name {
        //                        comment   keyword   control   operator  string    number    function  type      variable  boolean
        "light"      => (0x243348, [0x55775f, 0x185bbb, 0x8c36ae, 0x53627a, 0xab421f, 0x087559, 0x815408, 0x007970, 0x075da2, 0x235cca]),
        "nord"       => (0xd8dee9, [0x8292ad, 0x81a1c1, 0xb48ead, 0xeceff4, 0xa3be8c, 0xb48ead, 0x88c0d0, 0x8fbcbb, 0xe5e9f0, 0xd08770]),
        "dracula"    => (0xf8f8f2, [0x8996c6, 0xff79c6, 0xff79c6, 0xf8f8f2, 0xf1fa8c, 0xbd93f9, 0x50fa7b, 0x8be9fd, 0xffb86c, 0xbd93f9]),
        "gruvbox"    => (0xebdbb2, [0xa89984, 0xfb4934, 0xd3869b, 0xebdbb2, 0xb8bb26, 0xd3869b, 0xfabd2f, 0x8ec07c, 0x83a598, 0xfe8019]),
        "solarized"  => (0x93a1a1, [0x788d92, 0x859900, 0xcb4b16, 0x93a1a1, 0x2aa198, 0xd33682, 0x268bd2, 0xb58900, 0x93a1a1, 0x9696dc]),
        "monochrome" => (0xe0e0e0, [0x999999, 0xffffff, 0xeeeeee, 0xaaaaaa, 0xbcbcbc, 0xd0d0d0, 0xe0e0e0, 0xcccccc, 0xdddddd, 0xffffff]),
        _            => (0xd9e2f0, [0x85ac87, 0x7cb9ff, 0xd5a1fa, 0xb1bfd2, 0xf3ae8e, 0xb1da9c, 0xf1d58d, 0x59cfc0, 0x9dd9ff, 0x74b5ff]),
    };
    let mut theme = Theme::default();
    theme.settings.foreground = Some(color(foreground));
    for (scope, rgb) in SCOPES.into_iter().zip(palette) {
        theme.scopes.push(ThemeItem {
            scope: scope.parse().expect("valid built-in scope"),
            style: StyleModifier {
                foreground: Some(color(rgb)),
                ..Default::default()
            },
        });
    }
    theme
}

// Share the bundled grammars between validation, the settings panel and the editor.
pub fn syntax_set() -> &'static SyntaxSet {
    static SET: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);
    &SET
}

fn find_language<'a>(set: &'a SyntaxSet, name: &str) -> Option<&'a SyntaxReference> {
    if name.eq_ignore_ascii_case("plain") || name.eq_ignore_ascii_case("text") {
        return Some(set.find_syntax_plain_text());
    }
    // Prefer a grammar's actual name to a conflicting extension (e.g. TeX).
    set.syntaxes()
        .iter()
        .rev()
        .find(|s| s.name.eq_ignore_ascii_case(name))
        .or_else(|| set.find_syntax_by_extension(name))
}

pub fn valid_language(name: &str) -> bool {
    name.eq_ignore_ascii_case("auto")
        || (!name.is_empty() && find_language(syntax_set(), name).is_some())
}

pub fn languages() -> &'static [&'static str] {
    static NAMES: LazyLock<Vec<&str>> = LazyLock::new(|| {
        let mut names: Vec<_> = syntax_set()
            .syntaxes()
            .iter()
            .filter(|s| !s.hidden)
            .map(|s| s.name.as_str())
            .collect();
        names.sort_unstable();
        names.dedup();
        names.insert(0, "auto");
        names
    });
    &NAMES
}

pub(crate) fn cycle_language(name: &str, forward: bool) -> &'static str {
    let names = languages();
    let index = find_language(syntax_set(), name)
        .and_then(|syntax| names.iter().position(|&n| n == syntax.name))
        .unwrap_or(0);
    let len = names.len();
    names[if forward {
        (index + 1) % len
    } else {
        (index + len - 1) % len
    }]
}

#[derive(Clone)]
struct Checkpoint {
    offset: usize,
    parser: ParseState,
    state: HighlightState,
}

pub struct Syntax<'a> {
    pub language: &'a str,
    enabled: bool,
    set: &'a SyntaxSet,
    colors: Highlighter<'a>,
    current: Checkpoint,
    checkpoints: Vec<Checkpoint>,
    lines: usize,
    // Each run is (exclusive end byte in the source, foreground). Soft wrapping
    // never changes these offsets and never restarts the parser mid-string.
    runs: Vec<(usize, Color)>,
}

const INTERVAL: usize = 32;

impl<'a> Syntax<'a> {
    #[cfg(test)]
    pub fn new(set: &'a SyntaxSet, path: &Path, theme: &'a Theme) -> Self {
        Self::configured(set, path, theme, "auto", true)
    }

    pub fn configured(
        set: &'a SyntaxSet,
        path: &Path,
        theme: &'a Theme,
        language: &str,
        enabled: bool,
    ) -> Self {
        let syntax = if language.eq_ignore_ascii_case("auto") {
            set.find_syntax_by_extension(path.file_name().and_then(|s| s.to_str()).unwrap_or(""))
                .or_else(|| set.find_syntax_by_extension(path.extension()?.to_str()?))
        } else {
            find_language(set, language)
        }
        .unwrap_or_else(|| set.find_syntax_plain_text());
        let colors = Highlighter::new(theme);
        let current = Checkpoint {
            offset: 0,
            parser: ParseState::new(syntax),
            state: HighlightState::new(&colors, ScopeStack::new()),
        };
        Self {
            language: &syntax.name,
            enabled: enabled && syntax.name != "Plain Text",
            set,
            colors,
            checkpoints: vec![current.clone()],
            current,
            lines: 0,
            runs: Vec::new(),
        }
    }

    // Return true if a long jump needs another slice. Render plain text in the
    // meantime so scrolling and input need not wait for the whole file.
    pub fn update(&mut self, text: &str, changed: Option<usize>, through: usize) -> bool {
        if !self.enabled {
            return false;
        }
        if let Some(at) = changed.filter(|at| *at <= self.current.offset) {
            let keep = self.checkpoints.partition_point(|p| p.offset <= at);
            self.checkpoints.truncate(keep);
            self.current = self.checkpoints[keep - 1].clone();
            self.lines = (keep - 1) * INTERVAL;
            self.runs.truncate(
                self.runs
                    .partition_point(|&(end, _)| end <= self.current.offset),
            );
        }
        if self.current.offset >= through {
            return false;
        }
        let deadline = Instant::now() + Duration::from_millis(10);
        let default = self.colors.get_default().foreground;
        for line in text[self.current.offset..].split_inclusive('\n') {
            let start = self.current.offset;
            // Don't feed minified bundles or giant log records to a regex grammar.
            let parsed = (line.len() <= 16 * 1024)
                .then(|| self.current.parser.parse_line(line, self.set).ok())
                .flatten();
            if let Some(ops) = parsed {
                for (style, _, range) in
                    RangedHighlightIterator::new(&mut self.current.state, &ops, line, &self.colors)
                {
                    if !range.is_empty() {
                        self.runs.push((start + range.end, style.foreground));
                    }
                }
            } else {
                // The skipped line might have closed an open comment or string.
                self.current.parser = self.checkpoints[0].parser.clone();
                self.current.state = self.checkpoints[0].state.clone();
                self.runs.push((start + line.len(), default));
            }
            self.current.offset += line.len();
            self.lines += 1;
            if self.lines % INTERVAL == 0 && line.ends_with('\n') {
                self.checkpoints.push(self.current.clone());
            }
            if self.current.offset >= through || Instant::now() >= deadline {
                break;
            }
        }
        self.current.offset < through
    }

    pub fn foreground(&self, pos: usize) -> Color {
        let i = self.runs.partition_point(|&(end, _)| end <= pos);
        self.runs
            .get(i)
            .map_or_else(|| self.colors.get_default().foreground, |r| r.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_palettes_have_distinct_foregrounds_and_scopes() {
        let mut seen = Vec::new();
        for name in [
            "dark",
            "light",
            "nord",
            "dracula",
            "gruvbox",
            "solarized",
            "monochrome",
        ] {
            let theme = named_theme(name);
            let foreground = theme.settings.foreground.unwrap();
            assert!(!seen.contains(&foreground));
            seen.push(foreground);
            assert_ne!(theme.scopes[0].style.foreground, Some(foreground));
            if name == "monochrome" {
                for item in theme.scopes {
                    let c = item.style.foreground.unwrap();
                    assert!(c.r == c.g && c.g == c.b);
                }
            }
        }
    }

    #[test]
    fn manual_language_overrides_the_path_even_when_highlighting_is_off() {
        let set = syntax_set();
        let theme = named_theme("nord");
        let path = Path::new("test.py");
        for (name, expected) in [
            ("auto", "Python"),
            ("rUsT", "Rust"),
            ("rs", "Rust"),
            ("Plain Text", "Plain Text"),
        ] {
            assert!(valid_language(name));
            let mut syntax = Syntax::configured(set, path, &theme, name, false);
            assert_eq!(syntax.language, expected);
            assert!(!syntax.update("fn f()", None, 6));
            assert!(syntax.runs.is_empty());
            assert_eq!(syntax.foreground(0), theme.settings.foreground.unwrap());
        }
        let mut syntax = Syntax::configured(set, path, &theme, "rust", true);
        while syntax.update("fn f()", None, 6) {}
        assert_ne!(syntax.foreground(0), syntax.foreground(3));
        assert!(!valid_language(""));
        assert!(!valid_language("not-a-grammar"));
    }

    #[test]
    fn multiline_state_survives_scrolling_and_is_invalidated_by_edits() {
        let set = syntax_set();
        let theme = theme(true);
        let mut syntax = Syntax::new(set, Path::new("test.rs"), &theme);
        let mut text = format!("/*\n{}fn demo() {{}}", "line\n".repeat(40));
        syntax.update(&text, None, 10);
        while syntax.update(&text, None, text.len()) {}
        let pos = text.find("fn").unwrap();
        assert_eq!(syntax.foreground(0), syntax.foreground(pos));
        text.replace_range(0..2, "//");
        syntax.update(&text, Some(0), text.len());
        while syntax.update(&text, None, text.len()) {}
        assert_ne!(syntax.foreground(0), syntax.foreground(pos));
        assert_ne!(syntax.foreground(pos), syntax.foreground(pos + 3));
        text.truncate(pos);
        syntax.update(&text, Some(pos), text.len());
        assert!(syntax.runs.last().unwrap().0 <= text.len());
    }

    #[test]
    fn skipped_long_line_does_not_leave_following_source_inside_comment() {
        let set = syntax_set();
        let theme = theme(false);
        let mut syntax = Syntax::new(set, Path::new("app.rs"), &theme);
        let text = format!("/*\n{}*/\nfn demo() {{}}", "a".repeat(17000));
        while syntax.update(&text, None, text.len()) {}
        assert_ne!(
            syntax.foreground(0),
            syntax.foreground(text.find("fn").unwrap())
        );
    }

    #[test]
    fn recognizes_code_and_config_files_without_reading_them() {
        let set = syntax_set();
        let theme = theme(false);
        for name in [
            "test.py",
            "src/main.rs",
            "settings.json",
            "config.yaml",
            "Cargo.toml",
            "app.ts",
            "test.sh",
            "README.md",
        ] {
            let syntax = Syntax::new(set, Path::new(name), &theme);
            assert_ne!(syntax.language, "Plain Text", "{name}");
        }
        let mut syntax = Syntax::new(set, Path::new("test.py"), &theme);
        let text = "def greet():\n    return '你好' # greeting";
        while syntax.update(text, None, text.len()) {}
        assert_ne!(syntax.foreground(0), syntax.foreground(4));
        assert_ne!(
            syntax.foreground(text.find('你').unwrap()),
            syntax.foreground(text.len() - 1)
        );
    }
}
