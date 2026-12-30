mod document;
mod editor;
mod layout;
#[cfg(test)]
mod tests;

use base64::{engine::general_purpose::STANDARD, Engine};
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, Event, KeyEventKind,
    },
    execute, queue,
    style::{Print, ResetColor},
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use document::Document;
use editor::{Action, Editor};
use layout::{clipped, glyph};
use std::{
    env,
    io::{self, IsTerminal, Write},
    path::Path,
    time::Duration,
};
use unicode_segmentation::UnicodeSegmentation;

const START: &str = "\x1b]777;np;start\x07";
const END: &str = "\x1b]777;np;end\x07";
const LIMIT: usize = 1024 * 1024;
const ACCENT: &str = "\x1b[48;2;30;83;152;38;2;255;255;255m";
const RESET: &str = "\x1b[0m";

struct Terminal;
impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            Print(END),
            DisableMouseCapture,
            DisableBracketedPaste,
            ResetColor,
            Show,
            LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

fn enable_mouse(out: &mut impl Write) -> io::Result<()> {
    // Request press/drag rather than every pointer movement over SSH.
    #[cfg(not(windows))]
    queue!(out, Print("\x1b[?1002h\x1b[?1006h"))?;
    #[cfg(windows)]
    queue!(out, event::EnableMouseCapture)?;
    queue!(out, Print(START))
}

fn snapshot(text: &str) -> String {
    if text.len() > LIMIT {
        return "\x1b]777;np;large\x07".into();
    }
    format!("\x1b]777;np;sel;{}\x07", STANDARD.encode(text))
}

fn status(editor: &Editor, name: &str) -> String {
    let doc = &editor.doc;
    if let Some(query) = &editor.query {
        return format!(
            " Find: {query}   {}  Enter next · Esc close",
            editor.message
        );
    }
    if !editor.message.is_empty() {
        return format!(" {}", editor.message);
    }
    if editor.screen {
        return " Screen selection · F2 resume editing".into();
    }
    let (y, x) = editor.layout.locate(&doc.text, doc.cursor);
    let number = editor.layout.rows[y].number;
    let selected = &doc.text[doc.selection()];
    let info = if selected.is_empty() {
        "^S Save   ^F Find   ^C Exit".to_string()
    } else if selected.len() > LIMIT {
        "Selection > 1 MiB".to_string()
    } else {
        format!("{} selected", selected.chars().count())
    };
    let dirty = if doc.dirty() { "*" } else { "" };
    let right = format!(" {number}:{}   {info} ", x + 1);
    let width = editor.layout.width;
    let left_width = width.saturating_sub(clipped(&right, width).1);
    let (left, used) = clipped(&format!(" {dirty}{name}"), left_width);
    format!("{left}{}{right}", " ".repeat(left_width - used))
}

fn draw(editor: &Editor, name: &str, out: &mut impl Write) -> io::Result<()> {
    let doc = &editor.doc;
    let width = editor.layout.width;
    let selected = doc.selection();
    queue!(out, Hide)?;
    for y in 0..editor.height {
        queue!(out, MoveTo(0, y as u16), Print("\x1b[K"))?;
        let Some(row) = editor.layout.rows.get(editor.top + y) else {
            continue;
        };
        let mut highlighted = false;
        let mut col = 0;
        for (i, g) in doc.text[row.range.clone()].grapheme_indices(true) {
            let active = !editor.screen && selected.contains(&(row.range.start + i));
            if active != highlighted {
                out.write_all(if active {
                    ACCENT.as_bytes()
                } else {
                    RESET.as_bytes()
                })?;
                highlighted = active;
            }
            let (visible, len) = glyph(g, col);
            if col + len >= width {
                break;
            }
            out.write_all(visible.as_bytes())?;
            col += len;
        }
        if !editor.screen
            && selected.contains(&row.range.end)
            && doc.text[row.range.end..].starts_with('\n')
        {
            write!(out, "{ACCENT} ")?;
            highlighted = true;
        }
        if highlighted {
            out.write_all(RESET.as_bytes())?;
        }
    }
    let (label, len) = clipped(&status(editor, name), width);
    queue!(
        out,
        MoveTo(0, editor.height as u16),
        Print(ACCENT),
        Print(label),
        Print(" ".repeat(width - len)),
        Print(RESET)
    )?;
    let (y, x) = editor.layout.locate(&doc.text, doc.cursor);
    if !editor.screen && y >= editor.top && y < editor.top + editor.height {
        queue!(
            out,
            MoveTo(x.min(width - 1) as u16, (y - editor.top) as u16),
            Show
        )?;
    }
    Ok(())
}

fn run(path: &Path) -> io::Result<()> {
    let doc = Document::open(path)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let (cols, rows) = terminal::size()?;
    let mut editor = Editor::new(
        doc,
        cols.max(1) as usize,
        rows.saturating_sub(1).max(1) as usize,
    );
    terminal::enable_raw_mode()?;
    let _restore = Terminal;
    let mut out = io::BufWriter::new(io::stdout());
    queue!(out, EnterAlternateScreen, EnableBracketedPaste)?;
    enable_mouse(&mut out)?;
    loop {
        if editor.snapshot_ready() {
            out.write_all(snapshot(&editor.doc.text[editor.doc.selection()]).as_bytes())?;
            editor.selection_changed = false;
        }
        draw(&editor, &name, &mut out)?;
        out.flush()?;
        let action = loop {
            if editor.scrolling() && !event::poll(Duration::from_millis(70))? {
                editor.tick();
                break Action::Draw;
            }
            let action = match event::read()? {
                Event::Key(key) if key.kind != KeyEventKind::Release => editor.key(key),
                Event::Mouse(mouse) if !editor.screen => editor.mouse(mouse),
                Event::Paste(text) => {
                    editor.paste(&text);
                    Action::Draw
                }
                Event::Resize(w, h) => {
                    editor.resize(w.max(1) as usize, h.saturating_sub(1).max(1) as usize);
                    if !editor.screen {
                        out.write_all(START.as_bytes())?;
                    }
                    Action::Draw
                }
                _ => Action::Ignore,
            };
            if action != Action::Ignore {
                break action;
            }
        };
        match action {
            Action::Quit => break,
            Action::ToggleMouse if editor.screen => queue!(out, Print(END), DisableMouseCapture)?,
            Action::ToggleMouse => enable_mouse(&mut out)?,
            Action::Osc52 => {
                let selected = &editor.doc.text[editor.doc.selection()];
                editor.message = if selected.is_empty() {
                    "Nothing selected".into()
                } else if selected.len() > LIMIT {
                    "Selection > 1 MiB".into()
                } else {
                    write!(out, "\x1b]52;c;{}\x07", STANDARD.encode(selected))?;
                    "OSC 52 sent · not confirmed".into()
                };
            }
            _ => {}
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() != 1 || args[0] == "--help" || args[0] == "-h" {
        println!("Usage: np FILE\nCtrl+S save · Ctrl+F find · Ctrl+C exit · F2 screen selection · F6 OSC 52 copy");
        return Ok(());
    }
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(io::Error::other("np requires an interactive terminal"));
    }
    run(Path::new(&args[0]))
}

#[cfg(test)]
mod protocol_tests {
    use super::*;
    #[test]
    fn clipboard_protocol_is_bounded_and_not_an_osc52_write() {
        assert_eq!(snapshot(""), "\x1b]777;np;sel;\x07");
        assert_eq!(snapshot("中\t\n"), "\x1b]777;np;sel;5LitCQo=\x07");
        assert_eq!(snapshot(&"x".repeat(LIMIT + 1)), "\x1b]777;np;large\x07");
    }
}
