use crate::{
    editor::Editor,
    layout::{clipped, glyph, line},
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
    bar: u32,
    label: u32,
    badge: u32,
}

const DARK: Palette = Palette {
    paper: 0x151922,
    active: 0x202837,
    numbers: 0x77869d,
    guide: 0x343f51,
    accent: 0x84bdff,
    selection: 0x234878,
    search: 0x65451b,
    bar: 0x252e3d,
    label: 0xc5d2e4,
    badge: 0x246bc5,
};
const LIGHT: Palette = Palette {
    paper: 0xfbfcfe,
    active: 0xeff4fb,
    numbers: 0x778499,
    guide: 0xdbe3ef,
    accent: 0x155eb9,
    selection: 0xc5dfff,
    search: 0xffdf93,
    bar: 0xe8eef7,
    label: 0x394d67,
    badge: 0x1e65c0,
};

fn ink(out: &mut Vec<u8>, fg: u32, bg: u32) {
    let [_, r, g, b] = fg.to_be_bytes();
    let [_, x, y, z] = bg.to_be_bytes();
    write!(out, "\x1b[38;2;{r};{g};{b};48;2;{x};{y};{z}m").unwrap();
}

// Compose the status bar in cells, before adding color sequences. Drop optional
// fields rather than wrapping into the last line of the document.
fn status(editor: &Editor, name: &str, language: &str, width: usize) -> String {
    if let Some(query) = &editor.query {
        return format!(
            "  Find: {query}   {}  Enter next · Esc close",
            editor.message
        );
    }
    if !editor.message.is_empty() {
        return format!("  {}", editor.message);
    }
    if editor.screen {
        return "  Screen selection · F2 resume editing".into();
    }
    let doc = &editor.doc;
    let y = editor.layout.row_at(doc.cursor);
    let number = editor.layout.rows[y].number;
    let start = line(&doc.text, doc.cursor).start;
    let col = doc.text[start..doc.cursor].graphemes(true).count() + 1;
    let selected = &doc.text[doc.selection()];
    let mut right = if selected.is_empty() {
        String::new()
    } else if selected.len() > LIMIT {
        "Selection > 1 MiB   ".into()
    } else {
        format!("{} selected   ", selected.chars().count())
    };
    if width >= 46 {
        right.push_str(&format!("Ln {number}, Col {col}"));
    } else if right.is_empty() {
        right.push_str(&format!("{number}:{col}"));
    }
    if width >= 76 {
        right.push_str("   UTF-8");
    }
    if width >= 60 && right.len() + language.len() + 20 < width {
        right.push_str("   ");
        right.push_str(language);
    }
    right.push_str("  ");
    let room = width.saturating_sub(right.len());
    let marker = if doc.dirty() { "● " } else { "" };
    let (left, used) = clipped(&format!("  {marker}{name}"), room);
    format!("{left}{}{right}", " ".repeat(room - used))
}

impl Palette {
    fn row(
        &self,
        editor: &Editor,
        syntax: &Syntax,
        index: usize,
        cursor: usize,
        out: &mut Vec<u8>,
    ) {
        let rows = &editor.layout.rows;
        let doc = &editor.doc;
        let selected = doc.selection();
        let active = index == cursor && !editor.screen && selected.is_empty();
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
                write!(out, "{:>width$}  ", row.number, width = editor.gutter - 2).unwrap();
            } else {
                out.extend(std::iter::repeat_n(b' ', editor.gutter));
            }
        }
        let selection = if editor.query.is_some() {
            self.search
        } else {
            self.selection
        };
        let mut prev = (fg, bg);
        let mut col = 0;
        let mut indent = first && !editor.screen && syntax.language != "Plain Text";
        for (i, g) in doc.text[row.range.clone()].grapheme_indices(true) {
            let pos = row.range.start + i;
            let (visible, len) = glyph(g, col);
            if col + len >= editor.layout.width {
                break;
            }
            let marked = !editor.screen && selected.contains(&pos);
            let c = syntax.foreground(pos);
            indent &= matches!(g, " " | "\t");
            let guide = indent && !marked && col > 0 && col % 4 == 0;
            let fg = if guide {
                self.guide
            } else {
                u32::from_be_bytes([0, c.r, c.g, c.b])
            };
            let fill = if marked { selection } else { bg };
            if prev != (fg, fill) {
                ink(out, fg, fill);
                prev = (fg, fill);
            }
            if guide {
                out.extend_from_slice("│".as_bytes());
                out.extend_from_slice(&visible.as_bytes()[1..]);
            } else {
                out.extend_from_slice(visible.as_bytes());
            }
            col += len;
        }
        if !editor.screen
            && selected.contains(&row.range.end)
            && doc.text[row.range.end..].starts_with('\n')
        {
            ink(out, fg, selection);
            out.push(b' ');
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
        dark: bool,
        out: &mut impl Write,
    ) -> io::Result<bool> {
        let palette = if dark { &DARK } else { &LIGHT };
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
        queue!(out, Hide)?;
        for (i, prev) in self.previous.iter_mut().enumerate() {
            buf.clear();
            palette.row(editor, syntax, editor.top + i, y, &mut buf);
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
        ink(&mut buf, palette.label, palette.bar);
        let room = width - badge.len();
        let (label, _) = clipped(&status(editor, name, syntax.language, room), room);
        queue!(out, MoveTo(0, editor.height as u16))?;
        out.write_all(&buf)?;
        queue!(out, Print("\x1b[K"), Print(label), Print("\x1b[0m"))?;
        if editor.menu.is_none()
            && !editor.screen
            && y >= editor.top
            && y < editor.top + editor.height
        {
            queue!(
                out,
                MoveTo(
                    (x + editor.gutter).min(width - 1) as u16,
                    (y - editor.top) as u16
                ),
                Show
            )?;
        }
        Ok(pending)
    }
}
