mod document;
mod editor;
mod layout;
mod menu;
mod selection;
mod syntax;
#[cfg(test)]
mod tests;
mod view;

use crossterm::{
    cursor::{SetCursorStyle, Show},
    event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, Event, KeyCode,
        KeyEventKind,
    },
    execute, queue,
    style::ResetColor,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use document::Document;
use editor::{Action, Editor};
use selection::Selection;
use std::{
    env,
    io::{self, IsTerminal, Write},
    path::Path,
    time::Duration,
};
use syntax::Syntax;
use view::View;

struct Terminal {
    selection: Selection,
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.selection.end(&mut io::stdout());
        #[cfg(not(windows))]
        let _ = execute!(io::stdout(), event::PopKeyboardEnhancementFlags);
        let _ = execute!(
            io::stdout(),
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
    out.write_all(b"\x1b[?1002h\x1b[?1006h")?;
    #[cfg(windows)]
    queue!(out, event::EnableMouseCapture)?;
    Ok(())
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
    let mut terminal = Terminal {
        selection: Selection::from_env(),
    };
    let mut out = io::BufWriter::new(io::stdout());
    queue!(
        out,
        EnterAlternateScreen,
        EnableBracketedPaste,
        SetCursorStyle::BlinkingBar
    )?;
    // Push without querying: older terminals ignore the CSI sequence. The
    // alternate screen has its own Kitty keyboard stack; pop before leaving.
    #[cfg(not(windows))]
    queue!(
        out,
        event::PushKeyboardEnhancementFlags(
            event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                | event::KeyboardEnhancementFlags::REPORT_EVENT_TYPES
        )
    )?;
    enable_mouse(&mut out)?;
    terminal.selection.begin(&mut out)?;
    loop {
        if editor.snapshot_ready() {
            terminal
                .selection
                .update(&mut out, &editor.doc.text[editor.doc.selection()])?;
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
                        terminal.selection.begin(&mut out)?;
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
            Action::ToggleMouse if editor.screen => {
                terminal.selection.end(&mut out)?;
                queue!(out, DisableMouseCapture)?;
            }
            Action::ToggleMouse => {
                enable_mouse(&mut out)?;
                terminal.selection.begin(&mut out)?;
            }
            Action::Osc52 => {
                editor.message =
                    selection::copy(&mut out, &editor.doc.text[editor.doc.selection()])?.into();
            }
            _ => {}
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() == 1 && matches!(args[0].to_str(), Some("--version" | "-V")) {
        println!("ji {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.len() == 1 && args[0] == "--licenses" {
        print!("{}", two_face::acknowledgement::listing().to_md());
        return Ok(());
    }
    if args.len() != 1 || args[0] == "--help" || args[0] == "-h" {
        println!("Usage: ji FILE\nCtrl+S save · Ctrl+F find · Ctrl+C exit · F2 screen selection · F3 line numbers · F4 theme · F6 OSC 52 copy · F7 menu\nJI_THEME=light|dark · TERM_SELECTION=1 enables application selection · --licenses lists syntax credits");
        return Ok(());
    }
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(io::Error::other("ji requires an interactive terminal"));
    }
    run(Path::new(&args[0]))
}
