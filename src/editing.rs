use crate::document::Document;
use crate::layout::{cell, line};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

fn leading(s: &str) -> &str {
    &s[..s.len() - s.trim_start_matches([' ', '\t']).len()]
}

pub fn detect(text: &str) -> String {
    let (mut tabs, mut spaces) = (0, 0);
    let mut previous = None;
    let mut shallowest = usize::MAX;
    let mut steps = [0; 9];
    // Long headers and blank lines shouldn't exhaust the indentation sample.
    for s in text.lines().take(4096) {
        if tabs + spaces == 512 {
            break;
        }
        let prefix = leading(s);
        if prefix.len() == s.len() {
            continue;
        }
        if prefix.starts_with('\t') {
            tabs += 1;
            previous = None;
        } else {
            let n = prefix.len();
            if n > 0 {
                spaces += 1;
                shallowest = shallowest.min(n);
            }
            // A fragment may start nested. Only compare real neighbors, and
            // favor increases since dedents can close several levels at once.
            if let Some(last) = previous {
                let step = n.abs_diff(last);
                if (2..=8).contains(&step) {
                    steps[step] += if n > last { 2 } else { 1 };
                }
            }
            previous = Some(n);
        }
    }
    if tabs > spaces {
        return "tab".into();
    }
    // The shallowest indent is a clue even when all lines have equal depth.
    if (2..=8).contains(&shallowest) {
        steps[shallowest] += 1;
    }
    // Prefer common widths on ties, then the smaller step.
    (2..=8)
        .rev()
        .filter(|&i| steps[i] > 0)
        .max_by_key(|&i| (steps[i], matches!(i, 2 | 4)))
        .unwrap_or(4)
        .to_string()
}

pub fn unit(indent: &str) -> &'static str {
    if indent == "tab" {
        "\t"
    } else {
        let n = indent
            .parse()
            .ok()
            .filter(|n| (1..=8).contains(n))
            .unwrap_or(4);
        &"        "[..n]
    }
}

pub fn edit(
    doc: &mut Document,
    key: KeyEvent,
    indent: &str,
    autoindent: bool,
    pairs: bool,
    language: &str,
    tabsize: usize,
) -> bool {
    use KeyCode::*;
    if key.kind == KeyEventKind::Release || !KeyModifiers::SHIFT.contains(key.modifiers) {
        return false;
    }
    let range = doc.selection();
    let pos = range.start;
    let text = &doc.text;
    let before = || text[..pos].rsplit('\n').next().unwrap();
    match key.code {
        Enter if autoindent => {
            let left = before();
            let base = leading(left);
            let mut insert = format!("\n{base}");
            let code = left.trim_end();
            let brace = code.ends_with('{');
            if brace || (language == "Python" && code.ends_with(':')) {
                insert.push_str(unit(indent));
            }
            let caret = pos + insert.len();
            if brace && text[range.end..].starts_with('}') {
                insert.push('\n');
                insert.push_str(base);
            }
            doc.change(range, &insert, caret, caret);
        }
        Tab if range.is_empty() && !key.modifiers.contains(KeyModifiers::SHIFT) => {
            let mut insert = unit(indent);
            if indent != "tab" {
                let col = before()
                    .graphemes(true)
                    .fold(0, |col, g| col + cell(g, col, tabsize).1);
                insert = &insert[col % insert.len()..];
            }
            doc.replace(insert);
        }
        Tab | BackTab => {
            let outdent = key.code == BackTab || key.modifiers.contains(KeyModifiers::SHIFT);
            let unit = unit(indent);
            prefixes(doc, block(doc), |s| {
                if !outdent {
                    (0..0, unit)
                } else if s.starts_with('\t') {
                    (0..1, "")
                } else {
                    let n = s
                        .bytes()
                        .take(unit.len())
                        .take_while(|&b| b == b' ')
                        .count();
                    (0..n, "")
                }
            });
        }
        Backspace if range.is_empty() && pos > 0 => {
            if pairs
                && closing(text.as_bytes()[pos - 1])
                    .is_some_and(|c| text.as_bytes().get(pos) == Some(&c))
            {
                doc.change(pos - 1..pos + 1, "", pos - 1, pos - 1);
            } else {
                let left = before();
                if left.is_empty() || leading(left) != left {
                    return false;
                }
                let spaces = left.len() - left.trim_end_matches(' ').len();
                let n = if spaces == 0 {
                    1
                } else {
                    1 + (spaces - 1) % unit(indent).len()
                };
                doc.change(pos - n..pos, "", pos - n, pos - n);
            }
        }
        Char(c) if pairs && "()[]{}\"'`".contains(c) => {
            let quote = matches!(c, '\'' | '"' | '`');
            if range.is_empty() {
                if quote
                    && text[..pos]
                        .bytes()
                        .rev()
                        .take_while(|&b| b == b'\\')
                        .count()
                        % 2
                        == 1
                {
                    return false;
                }
                if (quote || matches!(c, ')' | ']' | '}')) && text[pos..].starts_with(c) {
                    doc.anchor = pos + 1;
                    doc.cursor = pos + 1;
                    return true;
                }
                if text[pos..].starts_with(is_word) || (quote && text[..pos].ends_with(is_word)) {
                    return false;
                }
            }
            let Some(end) = closing(c as u8) else {
                return false;
            };
            let insert = format!("{c}{}{}", &text[range.clone()], end as char);
            doc.change(range, &insert, doc.anchor + 1, doc.cursor + 1);
        }
        _ => return false,
    }
    true
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Skip whitespace, then cross one run of word characters or punctuation.
pub fn word_target(text: &str, pos: usize, backwards: bool) -> usize {
    fn distance<'a>(parts: impl Iterator<Item = &'a str>) -> usize {
        let mut bytes = 0;
        let mut group = None;
        for g in parts {
            let c = g.chars().next().unwrap();
            let kind = (!c.is_whitespace()).then(|| is_word(c));
            if group.is_some() && group != kind {
                break;
            }
            group = kind;
            bytes += g.len();
        }
        bytes
    }

    if backwards {
        pos - distance(text[..pos].graphemes(true).rev())
    } else {
        pos + distance(text[pos..].graphemes(true))
    }
}

// Exclude the separator and an unselected line at the far endpoint.
fn block(doc: &Document) -> Range<usize> {
    let sel = doc.selection();
    let last = if doc.text[sel.clone()].ends_with('\n') {
        sel.end - 1
    } else {
        sel.end
    };
    line(&doc.text, sel.start).start..line(&doc.text, last).end
}

// Map both selection endpoints through the prefix edits, then commit once.
fn prefixes<'a>(
    doc: &mut Document,
    block: Range<usize>,
    edit: impl Fn(&str) -> (Range<usize>, &'a str),
) {
    let (mut anchor, mut cursor) = (doc.anchor, doc.cursor);
    let mut out = String::new();
    for (i, s) in doc.text[block.clone()].split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let (remove, insert) = edit(s);
        let at = block.start + out.len() + remove.start;
        for p in [&mut anchor, &mut cursor] {
            if *p >= at && !(*p == block.start && doc.anchor != doc.cursor) {
                *p = at + insert.len() + p.saturating_sub(at + remove.len());
            }
        }
        out.push_str(&s[..remove.start]);
        out.push_str(insert);
        out.push_str(&s[remove.end..]);
    }
    doc.change(block, &out, anchor, cursor);
}

pub fn lines(doc: &mut Document, action: &str, language: &str) -> Result<(), &'static str> {
    let range = block(doc);
    let text = &doc.text;
    let selected = &text[range.clone()];
    let (start, end) = (range.start, range.end);
    match action {
        "comment" => {
            let prefix = match language {
                "Python"
                | "Ruby"
                | "Perl"
                | "R"
                | "Julia"
                | "Elixir"
                | "YAML"
                | "TOML"
                | "Dockerfile"
                | "Makefile"
                | "Bourne Again Shell (bash)"
                | "Shell"
                | "PowerShell" => "# ",
                "Rust" | "C" | "C++" | "C#" | "Objective-C" | "Java" | "Kotlin" | "Scala"
                | "Go" | "Swift" | "JavaScript" | "TypeScript" | "TypeScriptReact" | "PHP"
                | "Dart" | "Zig" | "SCSS" | "Sass" | "Less" => "// ",
                "SQL" | "Lua" | "Haskell" => "-- ",
                "INI" | "Lisp" | "Clojure" => "; ",
                "LaTeX" | "TeX" | "Erlang" => "% ",
                _ => return Err("No line comment for this language"),
            };
            let marker = prefix.trim_end();
            let uncomment = selected
                .lines()
                .map(str::trim_start)
                .all(|s| s.is_empty() || s.starts_with(marker));
            prefixes(doc, range, |s| {
                let rest = s.trim_start();
                let at = s.len() - rest.len();
                if rest.is_empty() {
                    (at..at, "")
                } else if uncomment {
                    let n = if rest.starts_with(prefix) {
                        prefix.len()
                    } else {
                        marker.len()
                    };
                    (at..at + n, "")
                } else {
                    (at..at, prefix)
                }
            });
        }
        "deleteline" => {
            // Take the following newline, or the preceding one at EOF.
            let remove = if end < text.len() {
                start..end + 1
            } else {
                start.saturating_sub(1)..end
            };
            let caret = remove.start;
            doc.change(remove, "", caret, caret);
        }
        "duplicate" | "duplicateup" => {
            let insert = format!("\n{selected}");
            let shift = if action == "duplicate" {
                insert.len()
            } else {
                0
            };
            doc.change(end..end, &insert, doc.anchor + shift, doc.cursor + shift);
        }
        "moveup" => {
            if start == 0 || start == text.len() {
                return Err("Cannot move line up");
            }
            let prev = line(text, start - 1);
            let shift = start - prev.start;
            let insert = format!("{selected}\n{}", &text[prev.clone()]);
            doc.change(
                prev.start..end,
                &insert,
                doc.anchor - shift,
                doc.cursor - shift,
            );
        }
        "movedown" => {
            if end + 1 >= text.len() {
                return Err("Cannot move line down");
            }
            let next = line(text, end + 1);
            let shift = |p: usize| (p + next.len() + 1).min(text.len());
            let insert = format!("{}\n{selected}", &text[next.clone()]);
            doc.change(
                start..next.end,
                &insert,
                shift(doc.anchor),
                shift(doc.cursor),
            );
        }
        _ => return Err("Unknown line action"),
    }
    Ok(())
}

fn closing(c: u8) -> Option<u8> {
    match c {
        b'(' => Some(b')'),
        b'[' => Some(b']'),
        b'{' => Some(b'}'),
        b'\'' | b'"' | b'`' => Some(c),
        _ => None,
    }
}

// Called while drawing. Scan only beside the caret, with a fixed byte budget.
pub fn brackets(text: &str, pos: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let at = [pos, pos.saturating_sub(1)]
        .into_iter()
        .find(|&i| bytes.get(i).is_some_and(|c| b"()[]{}".contains(c)))?;
    let forward = closing(bytes[at]).is_some();
    let mut stack = Vec::new();
    for distance in 0..64 * 1024 {
        let i = if forward {
            at + distance
        } else {
            at.checked_sub(distance)?
        };
        let c = *bytes.get(i)?;
        if !b"()[]{}".contains(&c) {
            continue;
        }
        let close = closing(c);
        let kind = close.unwrap_or(c);
        if close.is_some() == forward {
            stack.push(kind);
        } else if stack.pop()? != kind {
            return None;
        } else if stack.is_empty() {
            return Some((at.min(i), at.max(i)));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(
        doc: &mut Document,
        key: KeyEvent,
        indent: &str,
        autoindent: bool,
        pairs: bool,
        language: &str,
    ) -> bool {
        super::edit(doc, key, indent, autoindent, pairs, language, 4)
    }
    use KeyCode::*;

    fn sample(text: &str, anchor: usize, cursor: usize) -> Document {
        let mut doc = Document::from_stdin(text.into());
        doc.anchor = anchor;
        doc.cursor = cursor;
        doc
    }

    fn check(doc: &Document, text: &str, anchor: usize, cursor: usize) {
        assert_eq!(
            (doc.text.as_str(), doc.anchor, doc.cursor),
            (text, anchor, cursor)
        );
    }

    #[test]
    fn detects_indentation_steps_not_absolute_depths() {
        assert_eq!(detect("plain\n    \n\t\n"), "4");
        assert_eq!(detect("a\n  b\n    c\n    d\n    e"), "2");
        assert_eq!(detect("a\n    b\n        c"), "4");
        assert_eq!(detect("a\n\tb\n\t\tc\n  d"), "tab");
        assert_eq!(detect("            a\n          b\n        c"), "2");
        assert_eq!(detect("        work()\n    done()"), "4");
        assert_eq!(detect("    child()\n  sibling()"), "2");
        assert_eq!(detect("  a\n  b"), "2");
        assert_eq!(detect("    a\n       aligned\n    b\n        c"), "4");
        assert_eq!(
            detect(&format!("{}root\n  body", "# header\n".repeat(600))),
            "2"
        );
    }

    #[test]
    fn enter_replaces_selection_and_splits_braces_in_one_edit() {
        let mut d = sample("  {猫}", 6, 3);
        assert!(edit(&mut d, Enter.into(), "2", true, false, "Rust"));
        check(&d, "  {\n    \n  }", 8, 8);
        d.undo();
        check(&d, "  {猫}", 6, 3);
        d.redo();
        check(&d, "  {\n    \n  }", 8, 8);
    }

    #[test]
    fn python_colon_and_literal_indent() {
        for (language, expected) in [("Python", "\tif x:\n\t\t"), ("Rust", "\tif x:\n\t")] {
            let mut d = sample("\tif x:", 6, 6);
            assert!(!edit(&mut d, Enter.into(), "tab", false, false, language));
            assert!(edit(&mut d, Enter.into(), "tab", true, false, language));
            check(&d, expected, expected.len(), expected.len());
        }
    }

    #[test]
    fn tab_stops_and_backspace_only_in_leading_whitespace() {
        let mut d = sample("猫", 3, 3);
        assert!(edit(&mut d, Tab.into(), "4", true, false, ""));
        check(&d, "猫  ", 5, 5);
        assert!(!edit(&mut d, Backspace.into(), "4", true, false, ""));
        let mut d = sample("      x", 6, 6);
        assert!(edit(&mut d, Backspace.into(), "4", true, false, ""));
        check(&d, "    x", 4, 4);
        assert!(edit(&mut d, Backspace.into(), "4", true, false, ""));
        check(&d, "x", 0, 0);
        d.undo();
        check(&d, "    x", 4, 4);
    }

    #[test]
    fn indent_keeps_reversed_selection_and_excludes_next_line() {
        let mut d = sample("猫\nx\ny", 6, 0);
        assert!(edit(&mut d, Tab.into(), "2", true, false, ""));
        check(&d, "  猫\n  x\ny", 10, 0);
        assert!(edit(&mut d, BackTab.into(), "2", true, false, ""));
        check(&d, "猫\nx\ny", 6, 0);
        d.undo();
        check(&d, "  猫\n  x\ny", 10, 0);
        d.undo();
        check(&d, "猫\nx\ny", 6, 0);
    }

    #[test]
    fn pairs_wrap_skip_and_delete_without_extra_undo_steps() {
        let mut d = sample("猫", 3, 0);
        assert!(!edit(&mut d, Char('"').into(), "4", true, false, ""));
        assert!(edit(&mut d, Char('"').into(), "4", true, true, ""));
        check(&d, "\"猫\"", 4, 1);
        d.undo();
        check(&d, "猫", 3, 0);
        let mut d = sample("", 0, 0);
        for (open, close) in [
            ('(', ')'),
            ('[', ']'),
            ('{', '}'),
            ('\'', '\''),
            ('"', '"'),
            ('`', '`'),
        ] {
            let pair = format!("{open}{close}");
            assert!(edit(&mut d, Char(open).into(), "4", true, true, ""));
            check(&d, &pair, 1, 1);
            assert!(edit(&mut d, Backspace.into(), "4", true, true, ""));
            check(&d, "", 0, 0);
            d.undo();
            check(&d, &pair, 1, 1);
            assert!(edit(&mut d, Char(close).into(), "4", true, true, ""));
            check(&d, &pair, 2, 2);
            d.undo();
            check(&d, "", 0, 0);
        }
    }

    #[test]
    fn ordinary_typing_and_shortcuts_fall_through() {
        for (text, key) in [
            ("don", Char('\'').into()),
            ("\\", Char('"').into()),
            ("", Char('a').into()),
            ("", KeyEvent::new(Tab, KeyModifiers::CONTROL)),
        ] {
            let mut d = sample(text, text.len(), text.len());
            assert!(!edit(&mut d, key, "4", true, true, ""));
            check(&d, text, text.len(), text.len());
        }
    }

    #[test]
    fn word_targets_skip_whitespace_and_group_punctuation_across_lines() {
        let text = "  foo_2::猫\n\tbar  ";
        for (pos, left, right) in [
            (0, 0, 7),
            (4, 2, 7),
            (7, 2, 9),
            (9, 7, 12),
            (12, 9, 17),
            (14, 9, 17),
            (19, 14, 19),
        ] {
            assert_eq!(word_target(text, pos, true), left);
            assert_eq!(word_target(text, pos, false), right);
        }
    }

    #[test]
    fn word_targets_keep_combining_marks_and_emoji_intact() {
        let word = "e\u{301}x";
        let text = format!("{word}👩‍💻!");
        assert_eq!(word_target(&text, 0, false), word.len());
        assert_eq!(word_target(&text, word.len(), true), 0);
        assert_eq!(word_target(&text, word.len(), false), text.len());
        assert_eq!(word_target(&text, text.len(), true), word.len());
    }

    #[test]
    fn comments_toggle_nonblank_lines_and_preserve_direction() {
        let text = "  猫\n\n\tx\ny";
        let mut d = sample(text, 9, 0);
        lines(&mut d, "comment", "Rust").unwrap();
        check(&d, "  // 猫\n\n\t// x\ny", 15, 0);
        lines(&mut d, "comment", "Rust").unwrap();
        check(&d, text, 9, 0);
        assert!(lines(&mut d, "comment", "JSON").is_err());
        check(&d, text, 9, 0);
        let mut d = sample("  #x", 4, 4);
        lines(&mut d, "comment", "Python").unwrap();
        check(&d, "  x", 3, 3);
        d.undo();
        check(&d, "  #x", 4, 4);
    }

    #[test]
    fn delete_line_removes_one_separator_and_undo_restores_selection() {
        for (text, anchor, cursor, expected, caret) in [
            ("", 0, 0, "", 0),
            ("abc", 1, 1, "", 0),
            ("a\nb", 0, 0, "b", 0),
            ("a\n\nb", 2, 2, "a\nb", 2),
            ("猫\nx", 5, 5, "猫", 3),
            ("猫\nx\n", 4, 4, "猫\n", 4),
            ("猫\nx\n", 6, 6, "猫\nx", 5),
            ("a\n猫\nx\ny", 8, 5, "a\ny", 2),
            ("a\n猫\nx", 2, 7, "a", 1),
            ("a\nb\n", 0, 4, "", 0),
        ] {
            let mut d = sample(text, anchor, cursor);
            lines(&mut d, "deleteline", "").unwrap();
            check(&d, expected, caret, caret);
            d.undo();
            check(&d, text, anchor, cursor);
        }
    }

    #[test]
    fn duplicate_up_keeps_caret_or_reversed_selection_on_upper_copy() {
        for (text, anchor, cursor, expected) in [
            ("a\n猫x", 5, 5, "a\n猫x\n猫x"),
            ("猫\nx\ny", 6, 0, "猫\nx\n猫\nx\ny"),
            ("a\n", 2, 2, "a\n\n"),
        ] {
            let mut d = sample(text, anchor, cursor);
            lines(&mut d, "duplicateup", "").unwrap();
            check(&d, expected, anchor, cursor);
            d.undo();
            check(&d, text, anchor, cursor);
        }
    }

    #[test]
    fn duplicate_and_move_multiline_blocks_with_or_without_final_newline() {
        for tail in ["", "\n"] {
            let text = format!("猫\nx\ny{tail}");
            let mut d = sample(&text, 4, 7);
            assert!(lines(&mut d, "movedown", "").is_err());
            lines(&mut d, "moveup", "").unwrap();
            check(&d, &format!("x\ny\n猫{tail}"), 0, 3);
            assert!(lines(&mut d, "moveup", "").is_err());
            lines(&mut d, "movedown", "").unwrap();
            check(&d, &text, 4, 7);
            lines(&mut d, "duplicate", "").unwrap();
            check(&d, &format!("猫\nx\ny\nx\ny{tail}"), 8, 11);
            d.undo();
            check(&d, &text, 4, 7);
            d.undo();
            check(&d, &format!("x\ny\n猫{tail}"), 0, 3);
        }
    }

    #[test]
    fn brackets_are_bounded_nested_and_byte_based() {
        let text = "猫{[()]}";
        assert_eq!(brackets(text, 3), Some((3, 8)));
        assert_eq!(brackets(text, 9), Some((3, 8)));
        assert_eq!(brackets(text, 7), Some((4, 7)));
        assert_eq!(brackets(text, 0), None);
        assert_eq!(brackets("([)]", 0), None);
        assert_eq!(brackets("(", 1), None);
        assert_eq!(brackets(&format!("({})", "x".repeat(65536)), 0), None);
    }
}
