mod document;
mod editor;
mod layout;
mod syntax;
#[cfg(test)]
mod tests;
mod view;

use base64::{engine::general_purpose::STANDARD, Engine};
use crossterm::{
    cursor::{SetCursorStyle, Show},
    event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, Event, KeyCode,
        KeyEventKind,
    },
    execute, queue,
    style::{Print, ResetColor},
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use document::Document;
use editor::{Action, Editor};
use std::{
    env,
    io::{self, IsTerminal, Write},
    path::Path,
    time::Duration,
};
use syntax::Syntax;
use view::View;

const START: &str = "\x1b]777;ji;start\x07";
const END: &str = "\x1b]777;ji;end\x07";
const LIMIT: usize = 1024 * 1024;

struct Terminal;
impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            Print(END),
            DisableMouseCapture,
            DisableBracketedPaste,
            ResetColor,
            SetCursorStyle::DefaultUserShape,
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
        return "\x1b]777;ji;large\x07".into();
    }
    format!("\x1b]777;ji;sel;{}\x07", STANDARD.encode(text))
}

fn run(path: &Path) -> io::Result<()> {
    let doc = Document::open(path)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    // Do not query OSC 11: late replies over SSH can arrive as editor input.
    let mut dark = env::var("JI_THEME").as_deref() != Ok("light");
    let themes = [syntax::theme(false), syntax::theme(true)];
    let set = two_face::syntax::extra_newlines();
    let mut syntax = Syntax::new(&set, path, &themes[dark as usize]);
    let mut view = View::default();
    let (cols, rows) = terminal::size()?;
    let mut editor = Editor::new(
        doc,
        cols.max(1) as usize,
        rows.saturating_sub(1).max(1) as usize,
    );
    terminal::enable_raw_mode()?;
    let _restore = Terminal;
    let mut out = io::BufWriter::new(io::stdout());
    queue!(
        out,
        EnterAlternateScreen,
        EnableBracketedPaste,
        SetCursorStyle::BlinkingBar
    )?;
    enable_mouse(&mut out)?;
    loop {
        if editor.snapshot_ready() {
            out.write_all(snapshot(&editor.doc.text[editor.doc.selection()]).as_bytes())?;
            editor.selection_changed = false;
        }
        let pending = view.draw(&mut editor, &name, &mut syntax, dark, &mut out)?;
        out.flush()?;
        let action = loop {
            if pending && !editor.scrolling() && !event::poll(Duration::ZERO)? {
                break Action::Draw;
            }
            if editor.scrolling() && !event::poll(Duration::from_millis(70))? {
                editor.tick();
                break Action::Draw;
            }
            let action = match event::read()? {
                Event::Key(key) if key.code == KeyCode::F(4) && key.kind == KeyEventKind::Press => {
                    dark = !dark;
                    syntax = Syntax::new(&set, path, &themes[dark as usize]);
                    Action::Draw
                }
                Event::Key(key) if key.kind != KeyEventKind::Release => editor.key(key),
                Event::Mouse(mouse) if !editor.screen => editor.mouse(mouse),
                Event::Paste(text) => {
                    editor.paste(&text);
                    Action::Draw
                }
                Event::Resize(w, h) => {
                    view.reset();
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
    if args.len() == 1 && args[0] == "--licenses" {
        print!("{}", two_face::acknowledgement::listing().to_md());
        return Ok(());
    }
    if args.len() != 1 || args[0] == "--help" || args[0] == "-h" {
        println!("Usage: ji FILE\nCtrl+S save · Ctrl+F find · Ctrl+C exit · F2 screen selection · F3 line numbers · F4 theme · F6 OSC 52 copy\nJI_THEME=light|dark · --licenses lists syntax credits");
        return Ok(());
    }
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(io::Error::other("ji requires an interactive terminal"));
    }
    run(Path::new(&args[0]))
}

#[cfg(test)]
mod protocol_tests {
    use super::*;
    #[test]
    fn clipboard_protocol_is_bounded_and_not_an_osc52_write() {
        assert_eq!(snapshot(""), "\x1b]777;ji;sel;\x07");
        assert_eq!(snapshot("中\t\n"), "\x1b]777;ji;sel;5LitCQo=\x07");
        assert_eq!(snapshot(&"x".repeat(LIMIT + 1)), "\x1b]777;ji;large\x07");
    }
}
