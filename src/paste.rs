use crate::editor::Input;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use std::{collections::VecDeque, io, time::Duration};

// Windows console input and some older terminals deliver pasted lines as
// individual keys. Inspect queued text without interpreting shortcuts as text.
#[derive(Default)]
pub struct Events(VecDeque<Event>);

impl Events {
    pub fn poll(&self, timeout: Duration) -> io::Result<bool> {
        if self.0.is_empty() {
            event::poll(timeout)
        } else {
            Ok(true)
        }
    }

    pub fn read(&mut self, mode: &Input) -> io::Result<Event> {
        if let Some(event) = self.0.pop_front() {
            return Ok(event);
        }
        let first = event::read()?;
        let prompt = matches!(mode, Input::Commands(_) | Input::Pick(_) | Input::Find(_));
        if !(prompt || matches!(mode, Input::Editing)) || plain(&first).is_none() {
            return Ok(first);
        }
        self.0.push_back(first);
        // Windows can interleave modifier records. A zero-time poll would
        // stop at the first such record and split a pasted line.
        loop {
            let timeout =
                if self.0.len() > 1 && matches!(self.0.back().and_then(plain), Some('\r' | '\n')) {
                    // A terminal may flush one line at a time.
                    Duration::from_millis(10)
                } else if cfg!(windows) {
                    Duration::from_millis(2)
                } else {
                    Duration::ZERO
                };
            if !event::poll(timeout)? {
                break;
            }
            let next = event::read()?;
            if matches!(&next, Event::Key(key) if key.kind == KeyEventKind::Release) {
                continue;
            }
            let stop = plain(&next).is_none();
            self.0.push_back(next);
            if stop {
                break;
            }
        }
        if self.0.len() == 1 {
            return Ok(self.0.pop_front().unwrap());
        }
        let text: String = self.0.iter().map_while(plain).collect();
        // Enter followed by a typed character isn't enough evidence. Look for
        // an indented line, a raw LF or multiple lines in the same burst.
        if text.split_once(['\r', '\n']).is_some_and(|(head, tail)| {
            !tail.trim().is_empty()
                && (prompt
                    || head.starts_with([' ', '\t'])
                    || tail.starts_with([' ', '\t'])
                    || tail.contains('\r')
                    || text.contains('\n'))
        }) {
            self.0.drain(..text.chars().count());
            return Ok(Event::Paste(text));
        }
        Ok(self.0.pop_front().unwrap())
    }
}

fn plain(event: &Event) -> Option<char> {
    let Event::Key(key) = event else { return None };
    if key.kind != KeyEventKind::Press {
        return None;
    }
    // In Unix raw mode crossterm reports LF as Ctrl+J.
    if key.modifiers == KeyModifiers::CONTROL && key.code == KeyCode::Char('j') {
        return Some('\n');
    }
    match key.code {
        KeyCode::Char(c) if KeyModifiers::SHIFT.contains(key.modifiers) => Some(c),
        KeyCode::Enter if key.modifiers.is_empty() => Some('\r'),
        KeyCode::Tab if key.modifiers.is_empty() => Some('\t'),
        _ => None,
    }
}
