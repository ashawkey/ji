use std::{
    path::Path,
    time::{Duration, Instant},
};
use two_face::re_exports::syntect::{
    highlighting::{
        Color, HighlightState, Highlighter, RangedHighlightIterator, StyleModifier, Theme,
        ThemeItem,
    },
    parsing::{ParseState, ScopeStack, SyntaxSet},
};

// Keep the UI and the syntax rules on the same pair of palettes. Scope names
// come from the bundled Sublime Text grammars, not regular expressions on raw text.
pub fn theme(dark: bool) -> Theme {
    let color = |light: u32, night: u32| {
        let [_, r, g, b] = if dark { night } else { light }.to_be_bytes();
        Color { r, g, b, a: 255 }
    };
    let mut theme = Theme::default();
    theme.settings.foreground = Some(color(0x243348, 0xd9e2f0));
    for (scope, light, night) in [
        ("comment, punctuation.definition.comment", 0x55775f, 0x85ac87),
        ("keyword, storage, constant.language, entity.name.tag", 0x185bbb, 0x7cb9ff),
        ("keyword.control, storage.modifier, markup.bold, markup.heading", 0x8c36ae, 0xd5a1fa),
        ("keyword.operator, punctuation.separator, punctuation.accessor", 0x53627a, 0xb1bfd2),
        ("string, markup.raw, markup.deleted", 0xab421f, 0xf3ae8e),
        ("constant.numeric, constant.other, constant.character, markup.inserted", 0x087559, 0xb1da9c),
        ("entity.name.function, support.function, variable.function, meta.function-call.python", 0x815408, 0xf1d58d),
        ("entity.name.type, entity.name.class, entity.other.inherited-class, support.type, support.class, storage.type.primitive", 0x007970, 0x59cfc0),
        ("variable, entity.other.attribute-name, meta.mapping.key, meta.mapping.key string, support.type.property-name, markup.underline.link", 0x075da2, 0x9dd9ff),
        ("variable.language, constant.language.boolean, constant.language.null", 0x235cca, 0x74b5ff),
    ] {
        theme.scopes.push(ThemeItem {
            scope: scope.parse().expect("valid built-in scope"),
            style: StyleModifier { foreground: Some(color(light, night)), ..Default::default() },
        });
    }
    theme
}

#[derive(Clone)]
struct Checkpoint {
    offset: usize,
    parser: ParseState,
    state: HighlightState,
}

pub struct Syntax<'a> {
    pub language: &'a str,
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
    pub fn new(set: &'a SyntaxSet, path: &Path, theme: &'a Theme) -> Self {
        let syntax = set
            .find_syntax_by_extension(path.file_name().and_then(|s| s.to_str()).unwrap_or(""))
            .or_else(|| set.find_syntax_by_extension(path.extension()?.to_str()?))
            .unwrap_or_else(|| set.find_syntax_plain_text());
        let colors = Highlighter::new(theme);
        let current = Checkpoint {
            offset: 0,
            parser: ParseState::new(syntax),
            state: HighlightState::new(&colors, ScopeStack::new()),
        };
        Self {
            language: &syntax.name,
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
        if self.language == "Plain Text" {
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
    fn multiline_state_survives_scrolling_and_is_invalidated_by_edits() {
        let set = two_face::syntax::extra_newlines();
        let theme = theme(true);
        let mut syntax = Syntax::new(&set, Path::new("test.rs"), &theme);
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
        let set = two_face::syntax::extra_newlines();
        let theme = theme(false);
        let mut syntax = Syntax::new(&set, Path::new("app.rs"), &theme);
        let text = format!("/*\n{}*/\nfn demo() {{}}", "a".repeat(17000));
        while syntax.update(&text, None, text.len()) {}
        assert_ne!(
            syntax.foreground(0),
            syntax.foreground(text.find("fn").unwrap())
        );
    }

    #[test]
    fn recognizes_code_and_config_files_without_reading_them() {
        let set = two_face::syntax::extra_newlines();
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
            let syntax = Syntax::new(&set, Path::new(name), &theme);
            assert_ne!(syntax.language, "Plain Text", "{name}");
        }
        let mut syntax = Syntax::new(&set, Path::new("test.py"), &theme);
        let text = "def greet():\n    return '你好' # greeting";
        while syntax.update(text, None, text.len()) {}
        assert_ne!(syntax.foreground(0), syntax.foreground(4));
        assert_ne!(
            syntax.foreground(text.find('你').unwrap()),
            syntax.foreground(text.len() - 1)
        );
    }
}
