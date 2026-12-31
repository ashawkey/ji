use crate::{
    command::{Command, Entry},
    editor::{Editor, Input},
    layout::{cell, clipped, glyph, line},
    menu::ITEMS,
    selection::LIMIT,
    syntax::Syntax,
};
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    queue,
    style::Print,
};
use std::io::{self, Write};
use unicode_segmentation::UnicodeSegmentation;

// Use explicit foreground/background pairs: a remote terminal may not report
// its background, and a user may choose a different theme just for ji.
struct Palette {
    paper: u32,
    active: u32,
    numbers: u32,
    guide: u32,
    accent: u32,
    selection: u32,
    search: u32,
    other: u32,
    bar: u32,
    label: u32,
    badge: u32,
    error: u32,
}

const DARK: Palette = Palette {
    paper: 0x151922,
    active: 0x202837,
    numbers: 0x77869d,
    guide: 0x343f51,
    accent: 0x84bdff,
    selection: 0x234878,
    search: 0x65451b,
    other: 0x383d54,
    bar: 0x252e3d,
    label: 0xc5d2e4,
    badge: 0x246bc5,
    error: 0xffa29a,
};
const LIGHT: Palette = Palette {
    paper: 0xfbfcfe,
    active: 0xeff4fb,
    numbers: 0x778499,
    guide: 0xdbe3ef,
    accent: 0x155eb9,
    selection: 0xc5dfff,
    search: 0xffdf93,
    other: 0xdce5f8,
    bar: 0xe8eef7,
    label: 0x394d67,
    badge: 0x1e65c0,
    error: 0xb32a21,
};

fn ink(out: &mut Vec<u8>, fg: u32, bg: u32) {
    let [_, r, g, b] = fg.to_be_bytes();
    let [_, x, y, z] = bg.to_be_bytes();
    write!(out, "\x1b[38;2;{r};{g};{b};48;2;{x};{y};{z}m").unwrap();
}

// Compose the status bar in cells, before adding color sequences. Drop optional
// fields rather than wrapping into the last line of the document.
fn status(editor: &mut Editor, name: &str, language: &str, width: usize, badge: usize) -> String {
    match &editor.input {
        Input::Panel(p) => {
            return format!(
                "  {}: {}   ↑↓ ←→ scroll · type to filter · Esc close",
                p.title, p.filter
            )
        }
        Input::Settings(_) => {
            return "  Settings · ↑↓ select · ←→ change · ^S save · Esc close".into()
        }
        Input::ConfirmReload => return "Discard edits and reload? y confirm · Esc cancel".into(),
        _ => {}
    }
    if !editor.message.is_empty() {
        return format!("  {}", editor.message);
    }
    if editor.screen {
        return if width < 32 {
            "Esc resume"
        } else {
            "  Screen selection · Esc resume · ^P Commands"
        }
        .into();
    }
    if editor.external {
        return "  File changed on disk · :diff disk · :reload · :saveas".into();
    }
    let doc = &editor.doc;
    let y = editor.layout.row_at(doc.cursor);
    let number = editor.layout.rows[y].number;
    let start = line(&doc.text, doc.cursor).start;
    let col = doc.text[start..doc.cursor].graphemes(true).count() + 1;
    let selected = &doc.text[doc.selection()];
    let mut right = if !doc.extra.is_empty() {
        format!("{} cursors   ", doc.extra.len() + 1)
    } else if selected.is_empty() {
        String::new()
    } else if selected.len() > LIMIT {
        "Selection > 1 MiB   ".into()
    } else {
        format!("{} selected   ", selected.chars().count())
    };
    let coord_start = right.len();
    if width >= 46 {
        right.push_str(&format!("Ln {number}, Col {col}"));
    } else if right.is_empty() {
        right.push_str(&format!("{number}:{col}"));
    }
    let coord_end = right.len();
    if editor.readonly && width >= 46 {
        right.push_str(&format!(
            "   {}%",
            100 * number / editor.layout.rows.last().unwrap().number
        ));
    }
    if width >= 92 {
        if editor.indent == "tab" {
            right.push_str("   Tabs");
        } else {
            right.push_str(&format!("   Spaces:{}", editor.indent));
        }
    }
    if width >= 76 {
        right.push_str("   UTF-8");
    }
    let mut language_start = None;
    if width >= 60 && right.len() + language.len() + 20 < width {
        right.push_str("   ");
        language_start = Some(right.len());
        right.push_str(language);
    }
    right.push_str("  ");
    let room = width.saturating_sub(right.len());
    let marker = if editor.readonly {
        "READ ONLY "
    } else if doc.dirty() {
        "● "
    } else if editor.large() {
        "LARGE "
    } else {
        ""
    };
    let hint = if room >= 30 { "   ^P Commands" } else { "" };
    let (left, used) = clipped(&format!("  {marker}{name}"), room - hint.len());
    let base = badge + room;
    if coord_end > coord_start {
        editor
            .status_hits
            .push((base + coord_start..base + coord_end, "goto "));
    }
    if let Some(i) = language_start {
        editor
            .status_hits
            .push((base + i..base + i + language.len(), "language "));
    }
    if !hint.is_empty() {
        editor
            .status_hits
            .push((badge + used + 3..badge + used + hint.len(), ""));
    }
    format!(
        "{left}{hint}{}{right}",
        " ".repeat(room - used - hint.len())
    )
}

// Keep one cell for the caret, scrolling the input rather than truncating its end.
fn prompt(
    prefix: &str,
    text: &str,
    cursor: usize,
    hints: &[&str],
    width: usize,
) -> (String, Option<usize>) {
    let (mut label, prefix_width) = clipped(prefix, width.saturating_sub(1));
    let room = width - prefix_width;
    let mut start = cursor;
    let mut col = 0;
    for (i, g) in text[..cursor].grapheme_indices(true).rev() {
        // Pasted tabs in a single-line prompt occupy one cell.
        let cells = if g == "\t" { 1 } else { glyph(g, 0).1 };
        if col + cells >= room {
            break;
        }
        col += cells;
        start = i;
    }
    let (visible, used) = clipped(&text[start..].replace('\t', " "), room);
    label.push_str(&visible);
    let available = room.saturating_sub(used + 3);
    for &hint in hints {
        let (shown, cells) = clipped(hint, available);
        if !hint.is_empty() && shown == hint {
            label.push_str(&" ".repeat(room - used - cells - 1));
            label.push_str(hint);
            break;
        }
    }
    (label, Some(prefix_width + col))
}

fn candidate(entry: &Entry, editor: &Editor, width: usize) -> String {
    use Command::*;
    let hint = match &entry.command {
        Set(name, value) if value.is_empty() => editor.config.value(name),
        Set(name, value) if editor.config.value(name) == *value => "current".into(),
        Screen => if editor.screen { "on" } else { "off" }.into(),
        Copy if editor.doc.selection().is_empty() => "No selection".into(),
        Readonly => if editor.readonly { "on" } else { "off" }.into(),
        _ => entry.hint.into(),
    };
    let left = if width >= 42 {
        format!("  {:<17}{}", entry.name, entry.description)
    } else {
        format!("  {}", entry.name)
    };
    if hint.is_empty() || width < entry.name.len() + hint.len() + 5 {
        return left;
    }
    let room = width - hint.len() - 2;
    let (label, used) = clipped(&left, room - 1);
    format!("{label}{}{hint}", " ".repeat(room - used))
}

fn suggestions(editor: &Editor, width: usize) -> Vec<(String, bool)> {
    let count = editor.height.saturating_sub(1).min(6);
    match &editor.input {
        Input::Commands(bar) if count > 0 => {
            let choices = bar.candidates(!editor.doc.selection().is_empty());
            let selected = bar.selected.unwrap_or(0);
            let start = (selected + 1).saturating_sub(count);
            choices
                .iter()
                .enumerate()
                .skip(start)
                .take(count)
                .map(|(i, entry)| (candidate(entry, editor, width), i == selected))
                .collect()
        }
        Input::Pick(p) => {
            let rows = p.rows(count.max(1));
            if rows.is_empty() {
                vec![("  No matches".into(), false)]
            } else {
                rows
            }
        }
        Input::Settings(selected) => {
            let start = (selected + 1).saturating_sub(editor.height);
            crate::config::SETTINGS
                .iter()
                .enumerate()
                .skip(start)
                .take(editor.height)
                .map(|(i, key)| {
                    (
                        format!("  {key:<16}  {}", editor.config.value(key)),
                        i == *selected,
                    )
                })
                .collect()
        }
        Input::Panel(p) => p
            .filtered()
            .skip(p.offset)
            .take(editor.height)
            .map(|line| {
                let start = line
                    .grapheme_indices(true)
                    .nth(p.left)
                    .map_or(line.len(), |(i, _)| i);
                (format!("  {}", &line[start..]), false)
            })
            .collect(),
        Input::Find(s) if s.replacement.is_some() && editor.height > 1 => {
            let other = if s.replacing {
                format!("  Find: {}", s.query)
            } else {
                format!("  Replace: {}", s.replacement.as_deref().unwrap())
            };
            vec![(other, false)]
        }
        _ => Vec::new(),
    }
}

struct Marks<'a> {
    hits: &'a [std::ops::Range<usize>],
    brackets: Option<(usize, usize)>,
}

impl Palette {
    fn row(
        &self,
        editor: &Editor,
        syntax: &Syntax,
        index: usize,
        cursor: usize,
        marks: &Marks,
        out: &mut Vec<u8>,
    ) {
        let rows = &editor.layout.rows;
        let doc = &editor.doc;
        let selected = doc.selection();
        let active = index == cursor && !editor.screen && selected.is_empty() && !editor.zen;
        let bg = if active { self.active } else { self.paper };
        let fg = if !editor.screen
            && rows
                .get(index)
                .is_some_and(|r| r.number == rows[cursor].number)
        {
            self.accent
        } else {
            self.numbers
        };
        ink(out, fg, bg);
        out.extend_from_slice(b"\x1b[K");
        let Some(row) = rows.get(index) else {
            return;
        };
        let first = index == 0 || rows[index - 1].number != row.number;
        if editor.gutter > 0 {
            if first {
                let number =
                    if editor.config.numbers == "relative" && row.number != rows[cursor].number {
                        row.number.abs_diff(rows[cursor].number)
                    } else {
                        row.number
                    };
                write!(out, "{:>width$} ", number, width = editor.gutter - 2).unwrap();
                let i = editor.changes.partition_point(|h| h.line <= row.number);
                if let Some(h) = i
                    .checked_sub(1)
                    .map(|i| &editor.changes[i])
                    .filter(|h| row.number < h.line + h.count.max(1))
                {
                    ink(
                        out,
                        match h.kind {
                            '+' => 0x30aa65,
                            '-' => self.error,
                            _ => self.accent,
                        },
                        bg,
                    );
                    out.extend_from_slice(if h.kind == '-' { "▔" } else { "▌" }.as_bytes());
                    ink(out, fg, bg);
                } else {
                    out.push(b' ');
                }
            } else {
                out.extend(std::iter::repeat_n(b' ', editor.gutter));
            }
        }
        let selection = if matches!(editor.input, Input::Find(_)) {
            self.search
        } else {
            self.selection
        };
        let mut prev = (fg, bg);
        let mut col = 0;
        let decor = !editor.screen && !editor.zen;
        let mut indent = first && decor && editor.config.guides && syntax.language != "Plain Text";
        let step = editor
            .indent
            .parse::<usize>()
            .unwrap_or(editor.config.tabsize);
        let mut hit = marks.hits.partition_point(|m| m.end <= row.range.start);
        let mut extra = doc.extra.partition_point(|r| r.end < row.range.start);
        for (i, g) in doc.text[row.range.clone()].grapheme_indices(true) {
            let pos = row.range.start + i;
            let (visible, len) = cell(g, col, editor.config.tabsize);
            indent &= matches!(g, " " | "\t");
            if col < editor.left {
                col += len;
                if col > editor.left {
                    out.extend(std::iter::repeat_n(
                        b' ',
                        (col - editor.left).min(editor.layout.width.saturating_sub(1)),
                    ));
                }
                continue;
            }
            if col + len >= editor.left + editor.layout.width {
                return;
            }
            while doc
                .extra
                .get(extra)
                .is_some_and(|r| r.end < pos || (r.end == pos && !r.is_empty()))
            {
                extra += 1;
            }
            let secondary = doc.extra.get(extra);
            let caret = !editor.screen && secondary.is_some_and(|r| r.is_empty() && r.start == pos);
            let marked = !editor.screen
                && (selected.contains(&pos) || secondary.is_some_and(|r| r.contains(&pos)));
            while hit < marks.hits.len() && marks.hits[hit].end <= pos {
                hit += 1;
            }
            let other = marks.hits.get(hit).is_some_and(|m| m.contains(&pos));
            let bracket = marks.brackets.is_some_and(|(a, b)| a == pos || b == pos);
            let fill = if caret {
                self.accent
            } else if marked {
                selection
            } else if decor && bracket {
                self.badge
            } else if decor && other {
                self.other
            } else {
                bg
            };
            let symbol = if decor && editor.config.whitespace && g == "\t" {
                Some("→")
            } else if indent && !marked && col > 0 && col % step == 0 {
                Some("│")
            } else if decor && editor.config.whitespace && g == " " {
                Some("·")
            } else {
                None
            };
            let c = syntax.foreground(pos);
            let fg = if caret {
                self.paper
            } else if symbol.is_some() {
                self.guide
            } else if bracket && decor {
                0xffffff
            } else {
                u32::from_be_bytes([0, c.r, c.g, c.b])
            };
            if prev != (fg, fill) {
                ink(out, fg, fill);
                prev = (fg, fill);
            }
            if let Some(symbol) = symbol {
                out.extend_from_slice(symbol.as_bytes());
                out.extend(std::iter::repeat_n(b' ', len - 1));
            } else {
                out.extend_from_slice(visible.as_bytes());
            }
            col += len;
        }
        let end = row.range.end;
        if col >= editor.left
            && !editor.screen
            && (end == doc.text.len() || doc.text[end..].starts_with('\n'))
        {
            let i = doc
                .extra
                .partition_point(|r| r.end < end || (r.end == end && !r.is_empty()));
            let secondary = doc.extra.get(i);
            if secondary.is_some_and(|r| r.is_empty() && r.start == end) {
                ink(out, fg, self.accent);
                out.push(b' ');
            } else if selected.contains(&end) || secondary.is_some_and(|r| r.contains(&end)) {
                ink(out, fg, selection);
                out.push(b' ');
            }
        }
    }
}

#[derive(Default)]
pub struct View {
    // Coloring multiplies the bytes per row. Avoid sending the entire viewport
    // over the PTY on each mouse movement or caret blink.
    previous: Vec<Vec<u8>>,
}

impl View {
    pub fn reset(&mut self) {
        self.previous.clear();
    }

    pub fn draw(
        &mut self,
        editor: &mut Editor,
        name: &str,
        syntax: &mut Syntax,
        theme: &str,
        out: &mut impl Write,
    ) -> io::Result<bool> {
        let palette = match theme {
            "light" => LIGHT,
            "nord" => Palette {
                paper: 0x2e3440,
                active: 0x3b4252,
                bar: 0x434c5e,
                badge: 0x526990,
                accent: 0x88c0d0,
                ..DARK
            },
            "dracula" => Palette {
                paper: 0x282a36,
                active: 0x343746,
                bar: 0x44475a,
                badge: 0x714fa0,
                accent: 0xbd93f9,
                ..DARK
            },
            "gruvbox" => Palette {
                paper: 0x282828,
                active: 0x3c3836,
                bar: 0x504945,
                badge: 0x875526,
                accent: 0xfabd2f,
                ..DARK
            },
            "solarized" => Palette {
                paper: 0x002b36,
                active: 0x073642,
                bar: 0x104553,
                badge: 0x22629a,
                accent: 0x2aa198,
                ..DARK
            },
            "monochrome" => Palette {
                paper: 0x151515,
                active: 0x242424,
                bar: 0x313131,
                badge: 0x595959,
                accent: 0xeeeeee,
                selection: 0x505050,
                other: 0x333333,
                search: 0x606060,
                numbers: 0x888888,
                guide: 0x555555,
                label: 0xdddddd,
                error: 0xffffff,
            },
            _ => DARK,
        };
        let width = editor.layout.width + editor.gutter;
        let doc = &mut editor.doc;
        let (y, x) = editor.layout.locate(&doc.text, doc.cursor);
        let last = (editor.top + editor.height).min(editor.layout.rows.len()) - 1;
        let pending = syntax.update(
            &doc.text,
            doc.changed_from.take(),
            editor.layout.rows[last].range.end,
        );
        self.previous.resize_with(editor.height, Vec::new);
        let mut buf = Vec::new();
        let visible =
            editor.layout.rows[editor.top].range.start..editor.layout.rows[last].range.end;
        let occurrences;
        let hits = if let Input::Find(s) = &editor.input {
            &s.matches[..]
        } else if !editor.large() && !editor.screen && !editor.zen {
            occurrences =
                crate::search::occurrences(&editor.doc.text, editor.doc.selection(), visible);
            &occurrences[..]
        } else {
            &[]
        };
        let brackets = if !editor.large() && editor.doc.selection().is_empty() {
            crate::editing::brackets(&editor.doc.text, editor.doc.cursor)
        } else {
            None
        };
        let marks = Marks { hits, brackets };
        let overlay = suggestions(editor, width);
        let start = editor.height - overlay.len();
        queue!(out, Hide)?;
        for (i, prev) in self.previous.iter_mut().enumerate() {
            buf.clear();
            if i < start {
                palette.row(editor, syntax, editor.top + i, y, &marks, &mut buf);
            } else {
                let (label, selected) = &overlay[i - start];
                if *selected {
                    ink(&mut buf, 0xffffff, palette.badge);
                } else {
                    let color = if matches!(&editor.input,Input::Panel(p) if p.title.ends_with("diff") || p.title=="Unsaved changes")
                    {
                        if label.starts_with("  + ") {
                            if theme == "light" {
                                0x116142
                            } else {
                                0x86d498
                            }
                        } else if label.starts_with("  - ") {
                            palette.error
                        } else {
                            palette.accent
                        }
                    } else {
                        palette.label
                    };
                    ink(&mut buf, color, palette.bar);
                }
                buf.extend_from_slice(b"\x1b[K");
                buf.extend_from_slice(clipped(label, width).0.as_bytes());
            }
            if *prev != buf {
                queue!(out, MoveTo(0, i as u16))?;
                out.write_all(&buf)?;
                std::mem::swap(prev, &mut buf);
            }
        }
        if let Some(menu) = editor.menu {
            for (i, (_, label, hint)) in ITEMS.iter().enumerate() {
                let y = menu.y + i;
                // The overlay isn't part of the document row. Repaint underneath
                // it on the next frame, even if only the menu changed.
                self.previous[y].clear();
                buf.clear();
                if menu.selected == i {
                    ink(&mut buf, 0xffffff, palette.badge);
                } else {
                    ink(&mut buf, palette.label, palette.bar);
                }
                let hint = if menu.width >= 17 { hint } else { "" };
                write!(
                    buf,
                    " {label:<width$}{hint} ",
                    width = menu.width - 2 - hint.len()
                )
                .unwrap();
                queue!(out, MoveTo(menu.x as u16, y as u16))?;
                out.write_all(&buf)?;
            }
        }
        buf.clear();
        let badge = if width >= 34 { " ji " } else { "" };
        ink(&mut buf, 0xffffff, palette.badge);
        buf.extend_from_slice(badge.as_bytes());
        let color = match &editor.input {
            Input::Commands(bar) if bar.error.is_some() => palette.error,
            Input::Find(s) if s.error.is_some() => palette.error,
            Input::ConfirmReload => palette.error,
            Input::Editing if editor.external => palette.error,
            Input::Commands(_) => palette.accent,
            _ => palette.label,
        };
        ink(&mut buf, color, palette.bar);
        let room = width - badge.len();
        editor.status_hits.clear();
        let (label, caret) = match &editor.input {
            Input::Commands(bar) => {
                let choices;
                let hints: &[&str] = if let Some(error) = &bar.error {
                    &[error, "Invalid", "!"]
                } else if editor.height == 1 {
                    choices = bar.candidates(!editor.doc.selection().is_empty());
                    &[choices
                        .get(bar.selected.unwrap_or(0))
                        .map_or("", |e| e.name.as_str())]
                } else {
                    &[
                        "↑↓ select   Tab complete   Enter run   Esc close",
                        "↑↓ select   Tab complete   Esc",
                        "↑↓  Tab  Esc",
                        "Tab",
                    ]
                };
                prompt(":", &bar.text, bar.cursor, hints, room)
            }
            Input::Find(s) => {
                let hint = s.hint(&editor.doc);
                let short = hint.split_whitespace().next().unwrap_or("");
                let compact = format!("{short}  {}", s.actions());
                let (prefix, text) = if s.replacing {
                    ("Replace: ", s.replacement.as_deref().unwrap_or_default())
                } else {
                    ("Find: ", s.query.as_str())
                };
                prompt(prefix, text, text.len(), &[&hint, &compact, short], room)
            }
            Input::Pick(p) => {
                let text = p.prompt();
                prompt(
                    "",
                    &text,
                    text.len(),
                    &["↑↓ select   Enter open   Esc close"],
                    room,
                )
            }
            _ => (
                clipped(
                    &status(editor, name, syntax.language, room, badge.len()),
                    room,
                )
                .0,
                None,
            ),
        };
        if editor.status_visible() {
            queue!(out, MoveTo(0, editor.height as u16))?;
            out.write_all(&buf)?;
            queue!(out, Print("\x1b[K"), Print(label), Print("\x1b[0m"))?;
        } else {
            queue!(out, Print("\x1b[0m"))?;
        }
        if let Some(col) = caret {
            queue!(
                out,
                MoveTo((badge.len() + col) as u16, editor.height as u16),
                Show
            )?;
        } else if editor.menu.is_none()
            && matches!(editor.input, Input::Editing)
            && !editor.screen
            && y >= editor.top
            && y < editor.top + editor.height
        {
            queue!(
                out,
                MoveTo(
                    (x.saturating_sub(editor.left) + editor.gutter).min(width - 1) as u16,
                    (y - editor.top) as u16
                ),
                Show
            )?;
        }
        Ok(pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_keeps_caret_and_graphemes_inside_narrow_rows() {
        let text = "theme 中\te\u{301}文";
        for width in 1..40 {
            for cursor in text
                .grapheme_indices(true)
                .map(|(i, _)| i)
                .chain([text.len()])
            {
                let (label, caret) = prompt(":", text, cursor, &["Tab complete", "Tab"], width);
                assert!(caret.unwrap() < width);
                assert_eq!(clipped(&label, width).0, label);
            }
        }
        assert_eq!(
            prompt(":", text, text.len(), &[], 5),
            (":e\u{301}文".into(), Some(4))
        );
        let (label, _) = prompt(":", "theme blue", 10, &["Use light/dark"], 30);
        assert!(label.ends_with("Use light/dark"));
    }
}
