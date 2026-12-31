mod changes;
mod command;
mod config;
mod document;
mod editing;
mod editor;
mod layout;
mod menu;
mod navigation;
mod paste;
mod search;
mod selection;
mod syntax;
#[cfg(test)]
mod tests;
mod view;

use crossterm::{
    cursor::{SetCursorStyle, Show},
    event::{self, DisableMouseCapture, Event, KeyEventKind},
    execute, queue,
    style::ResetColor,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use document::Document;
use editor::{Action, Editor};
use selection::Selection;
use std::{
    env,
    io::{self, IsTerminal, Read, Write},
    path::Path,
    time::{Duration, Instant},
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
        let _ = execute!(
            io::stdout(),
            event::PopKeyboardEnhancementFlags,
            event::DisableBracketedPaste
        );
        let _ = execute!(
            io::stdout(),
            DisableMouseCapture,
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

fn run(
    doc: Document,
    position: Option<String>,
    locked: bool,
    directory: Option<&Path>,
) -> io::Result<()> {
    let mut view = View::default();
    let (cols, mut rows) = terminal::size()?;
    let mut editor = Editor::new(
        doc,
        cols.max(1) as usize,
        rows.saturating_sub(1).max(1) as usize,
    );
    let (mut config, snapshot) = config::Config::load().unwrap_or_else(|err| {
        editor.message = format!("Config: {err}");
        (config::Config::default(), None)
    });
    editor.config_snapshot = snapshot;
    if let Ok(theme) = env::var("JI_THEME") {
        if !theme.is_empty() {
            if let Err(err) = config.set("theme", &theme) {
                editor.message = err;
            }
        }
    }
    editor.apply_config(config);
    editor.locked = locked;
    editor.readonly = locked || (directory.is_none() && editor.doc.path().as_os_str().is_empty());
    editor.initial_position(position.as_deref());
    if let Some(dir) = directory {
        editor.input = editor::Input::Pick(navigation::Picker::files(dir));
    }
    let set = syntax::syntax_set();
    let mut theme_name = String::new();
    let mut theme;
    let mut syntax = None;
    let mut large = editor.large();
    let mut check = Instant::now() + Duration::from_millis(500);
    terminal::enable_raw_mode()?;
    let mut terminal = Terminal {
        selection: Selection::from_env(),
    };
    editor.right_click_menu = terminal.selection.app_menu;
    let mut out = io::BufWriter::new(io::stdout());
    queue!(out, EnterAlternateScreen, SetCursorStyle::BlinkingBar)?;
    // Crossterm's Windows console backend doesn't decode paste markers.
    // Push without querying: older terminals ignore the CSI sequence. The
    // alternate screen has its own Kitty keyboard stack; pop before leaving.
    #[cfg(not(windows))]
    queue!(
        out,
        event::EnableBracketedPaste,
        event::PushKeyboardEnhancementFlags(
            event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                | event::KeyboardEnhancementFlags::REPORT_EVENT_TYPES
        )
    )?;
    enable_mouse(&mut out)?;
    terminal.selection.begin(&mut out)?;
    let mut input = paste::Events::default();
    loop {
        let height = rows
            .saturating_sub(u16::from(editor.status_visible()))
            .max(1) as usize;
        if height != editor.height {
            editor.resize_body(editor.layout.width + editor.gutter, height);
        }
        if editor.snapshot_ready() {
            terminal
                .selection
                .update(&mut out, &editor.doc.selected_text())?;
            editor.selection_changed = false;
        }
        let next = editor.theme();
        if next != theme_name || editor.syntax_dirty || large != editor.large() {
            theme_name = next;
            syntax.take();
            theme = syntax::named_theme(&theme_name);
            large = editor.large();
            let new = Syntax::configured(
                set,
                editor.doc.path(),
                &theme,
                &editor.config.language,
                editor.config.highlight && !large,
            );
            editor.language = new.language.to_string();
            syntax = Some(new);
            editor.syntax_dirty = false;
        }
        let name = editor
            .doc
            .path()
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "[stdin]".into());
        let pending = view.draw(
            &mut editor,
            &name,
            syntax.as_mut().unwrap(),
            &theme_name,
            &mut out,
        )?;
        out.flush()?;
        let action = loop {
            if Instant::now() >= check {
                check = Instant::now() + Duration::from_millis(500);
                if editor.maintenance() {
                    break Action::Draw;
                }
            }
            if pending && !editor.scrolling() && !input.poll(Duration::ZERO)? {
                break Action::Draw;
            }
            if editor.scrolling() && !input.poll(Duration::from_millis(70))? {
                editor.tick();
                break Action::Draw;
            }
            if !editor.scrolling()
                && !input.poll(check.saturating_duration_since(Instant::now()))?
            {
                continue;
            }
            let action = match input.read(&editor.input)? {
                Event::Key(key) if key.kind != KeyEventKind::Release => editor.key(key),
                Event::Mouse(mouse) if !editor.screen => editor.mouse(mouse),
                Event::Paste(text) => {
                    editor.paste(&text);
                    Action::Draw
                }
                Event::Resize(w, h) => {
                    rows = h;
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
            Action::Quit => {
                editor.remember_position();
                break;
            }
            Action::ToggleMouse if editor.screen => {
                terminal.selection.end(&mut out)?;
                queue!(out, DisableMouseCapture)?;
            }
            Action::ToggleMouse => {
                enable_mouse(&mut out)?;
                terminal.selection.begin(&mut out)?;
            }
            Action::Osc52 => {
                editor.notice(selection::copy(&mut out, &editor.doc.selected_text())?);
            }
            Action::Paste => match selection::clipboard_text() {
                Some(text) => editor.paste(&text),
                None => editor.notice("Clipboard unavailable · Paste with Cmd+V or Ctrl+Shift+V"),
            },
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
    let mut args = args.as_slice();
    let locked = args.first().is_some_and(|arg| arg == "-R");
    if locked {
        args = &args[1..];
    }
    let mut location = None;
    if args.len() == 2 {
        if let Some(spec) = args[0].to_str().and_then(|s| s.strip_prefix('+')) {
            location = Some(spec.to_owned());
            args = &args[1..];
        }
    }
    let pipe = args.is_empty() && !io::stdin().is_terminal() && io::stdout().is_terminal();
    if !pipe && (args.len() != 1 || args[0] == "--help" || args[0] == "-h") {
        println!("Usage: ji [-R] [+LINE] FILE[:LINE[:COL]] · ji DIRECTORY · command | ji\nCtrl+P commands · Ctrl+S save · Ctrl+F find · Ctrl+C exit\nCommands: goto, @symbols, replace, open, saveas, reload, changes, diff, config, help\nConfig: ~/.ji.yaml · JI_THEME overrides theme · JI_RIGHT_CLICK_MENU=1/0 forces application/terminal menu\nTERM_SELECTION: unset declares capabilities · 1 also sends selection snapshots · other values disable the extension\n--licenses lists syntax credits");
        return Ok(());
    }
    if !io::stdout().is_terminal() {
        return Err(io::Error::other("ji requires an interactive terminal"));
    }
    if pipe || args[0] == "-" && !io::stdin().is_terminal() {
        let mut text = String::new();
        io::stdin().read_to_string(&mut text)?;
        return run(Document::from_stdin(text), location, locked, None);
    }
    let (path, suffix) = navigation::split_path(Path::new(&args[0]));
    if path.is_dir() {
        return run(
            Document::from_stdin(String::new()),
            None,
            locked,
            Some(&path),
        );
    }
    run(Document::open(&path)?, location.or(suffix), locked, None)
}
