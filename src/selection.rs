//! Optional application selection extension. Terminals opt in via the shell
//! environment; don't probe stdin or send raw selections to ordinary terminals.
use base64::{engine::general_purpose::STANDARD, Engine};
use std::io::{self, Write};

pub const LIMIT: usize = 1024 * 1024;
const BEGIN: &str = "\x1b]777;selection;begin;edit-keys\x07";
const END: &str = "\x1b]777;selection;end\x07";

#[derive(Default)]
pub struct Selection {
    enabled: bool,
    active: bool,
}

impl Selection {
    pub fn from_env() -> Self {
        Self {
            enabled: std::env::var("TERM_SELECTION").as_deref() == Ok("1"),
            active: false,
        }
    }

    // Reannounce after a resize: a terminal receiving partial scrollback may
    // have missed the beginning of the alternate-screen session.
    pub fn begin(&mut self, out: &mut impl Write) -> io::Result<()> {
        if self.enabled {
            out.write_all(BEGIN.as_bytes())?;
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
        if !self.active {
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
    Ok("OSC 52 sent · not confirmed · F2 for screen copy")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opt_in_is_scoped_and_never_writes_the_clipboard() {
        let mut out = Vec::new();
        let mut selection = Selection::default();
        selection.begin(&mut out).unwrap();
        selection.update(&mut out, "private").unwrap();
        selection.end(&mut out).unwrap();
        assert!(out.is_empty());
        selection.enabled = true;
        selection.begin(&mut out).unwrap();
        selection.update(&mut out, "中\t\n").unwrap();
        selection.update(&mut out, "").unwrap();
        selection.update(&mut out, &"x".repeat(LIMIT + 1)).unwrap();
        selection.end(&mut out).unwrap();
        selection.update(&mut out, "ignored").unwrap();
        assert_eq!(out, b"\x1b]777;selection;begin;edit-keys\x07\x1b]777;selection;set;5LitCQo=\x07\x1b]777;selection;clear\x07\x1b]777;selection;large\x07\x1b]777;selection;end\x07");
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
