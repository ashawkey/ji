//! Announce editing capabilities by default. Only TERM_SELECTION=1 allows
//! automatic selection snapshots in the terminal output.
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{
    env,
    ffi::OsStr,
    io::{self, Write},
};

pub const LIMIT: usize = 1024 * 1024;
const BEGIN: &str = "\x1b]777;selection;begin;edit-keys\x07";
const COPY_KEY: &str = "\x1b]777;selection;copy-key\x07";
const APP_MENU: &str = "\x1b]777;selection;app-menu\x07";
const END: &str = "\x1b]777;selection;end\x07";

#[derive(PartialEq)]
enum Mode {
    Disabled,
    Declare,
    Snapshots,
}

pub struct Selection {
    mode: Mode,
    active: bool,
    pub app_menu: bool,
}

impl Selection {
    pub fn from_env() -> Self {
        Self::new(
            env::var_os("TERM_SELECTION").as_deref(),
            env::var_os("JI_RIGHT_CLICK_MENU").as_deref(),
        )
    }

    fn new(term: Option<&OsStr>, menu: Option<&OsStr>) -> Self {
        let mode = match term {
            None => Mode::Declare,
            Some(value) if value == "1" => Mode::Snapshots,
            Some(_) => Mode::Disabled,
        };
        let app_menu = match menu.and_then(OsStr::to_str) {
            Some("1") => true,
            Some("0") => false,
            _ => mode != Mode::Disabled,
        };
        Self {
            mode,
            active: false,
            app_menu,
        }
    }

    // Reannounce after a resize: a terminal receiving partial scrollback may
    // have missed the beginning of the alternate-screen session.
    pub fn begin(&mut self, out: &mut impl Write) -> io::Result<()> {
        if self.mode != Mode::Disabled {
            out.write_all(BEGIN.as_bytes())?;
            // Unix crossterm decodes the CSI-u Ctrl+Shift+C sequence.
            if cfg!(unix) {
                out.write_all(COPY_KEY.as_bytes())?;
            }
            if self.app_menu {
                out.write_all(APP_MENU.as_bytes())?;
            }
            self.active = true;
        }
        Ok(())
    }

    pub fn end(&mut self, out: &mut impl Write) -> io::Result<()> {
        if self.active {
            out.write_all(END.as_bytes())?;
            self.active = false;
        }
        Ok(())
    }

    pub fn update(&self, out: &mut impl Write, text: &str) -> io::Result<()> {
        if !self.active || self.mode != Mode::Snapshots {
            return Ok(());
        }
        if text.is_empty() {
            return out.write_all(b"\x1b]777;selection;clear\x07");
        }
        if text.len() > LIMIT {
            return out.write_all(b"\x1b]777;selection;large\x07");
        }
        write!(out, "\x1b]777;selection;set;{}\x07", STANDARD.encode(text))
    }
}

// Only called on an explicit paste. The SSH server's clipboard is not the
// user's clipboard; leave remote paste to the terminal instead.
pub fn clipboard_text() -> Option<String> {
    if env::var_os("SSH_TTY").is_some() || env::var_os("SSH_CONNECTION").is_some() {
        return None;
    }
    #[cfg(windows)]
    return clipboard_win::get_clipboard_string().ok();
    #[cfg(not(windows))]
    {
        fn read(program: &str, args: &[&str]) -> Option<String> {
            let output = std::process::Command::new(program)
                .args(args)
                .output()
                .ok()?;
            if !output.status.success() {
                return None;
            }
            String::from_utf8(output.stdout).ok()
        }
        #[cfg(target_os = "macos")]
        return read("/usr/bin/pbpaste", &[]);
        #[cfg(not(target_os = "macos"))]
        {
            if env::var_os("WAYLAND_DISPLAY").is_some() {
                if let Some(text) = read("wl-paste", &["--no-newline", "--type", "text"]) {
                    return Some(text);
                }
            }
            env::var_os("DISPLAY")?;
            read("xclip", &["-selection", "clipboard", "-out"])
                .or_else(|| read("xsel", &["--clipboard", "--output"]))
        }
    }
}

// Standard terminal copy is an explicit user action, independent of the
// extension. OSC 52 doesn't confirm that the host accepted the write.
pub fn copy(out: &mut impl Write, text: &str) -> io::Result<&'static str> {
    if text.is_empty() {
        return Ok("Nothing selected");
    }
    if text.len() > LIMIT {
        return Ok("Selection > 1 MiB");
    }
    write!(out, "\x1b]52;c;{}\x07", STANDARD.encode(text))?;
    Ok("OSC 52 sent · not confirmed · ^P screen for screen copy")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(mut selection: Selection) -> String {
        let mut out = Vec::new();
        selection.update(&mut out, "before").unwrap();
        selection.begin(&mut out).unwrap();
        selection.update(&mut out, "中\t\n").unwrap();
        selection.update(&mut out, "").unwrap();
        selection.update(&mut out, &"x".repeat(LIMIT + 1)).unwrap();
        selection.end(&mut out).unwrap();
        selection.update(&mut out, "after").unwrap();
        selection.end(&mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    const KEY: &str = if cfg!(unix) { COPY_KEY } else { "" };

    #[test]
    fn default_only_declares_capabilities() {
        assert_eq!(
            session(Selection::new(None, None)),
            format!("{BEGIN}{KEY}{APP_MENU}{END}")
        );
        let no_menu = Selection::new(None, Some(OsStr::new("0")));
        assert!(!no_menu.app_menu);
        assert_eq!(session(no_menu), format!("{BEGIN}{KEY}{END}"));
    }

    #[test]
    fn disabled_stays_silent_even_with_local_menu() {
        for value in ["0", "", "true", "01"] {
            let term = Some(OsStr::new(value));
            assert!(!Selection::new(term, None).app_menu);
            let forced = Selection::new(term, Some(OsStr::new("1")));
            assert!(forced.app_menu);
            assert!(session(forced).is_empty());
        }
    }

    #[test]
    fn snapshots_are_scoped_and_never_write_the_clipboard() {
        let selection = Selection::new(Some(OsStr::new("1")), None);
        let updates = "\x1b]777;selection;set;5LitCQo=\x07\x1b]777;selection;clear\x07\x1b]777;selection;large\x07";
        assert_eq!(
            session(selection),
            format!("{BEGIN}{KEY}{APP_MENU}{updates}{END}")
        );
    }

    #[test]
    fn explicit_copy_is_bounded() {
        let mut out = Vec::new();
        copy(&mut out, "").unwrap();
        copy(&mut out, &"x".repeat(LIMIT + 1)).unwrap();
        copy(&mut out, "中\t\n").unwrap();
        assert_eq!(out, b"\x1b]52;c;5LitCQo=\x07");
    }
}
