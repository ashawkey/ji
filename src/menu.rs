use crate::command::Command;
use crossterm::event::KeyCode;

pub const ITEMS: [(Command, &str, &str); 4] = [
    (Command::Copy, "Copy", "^K"),
    (Command::Paste, "Paste", "^V"),
    (Command::SelectAll, "Select All", "^A"),
    (Command::Screen, "Screen Copy", ""),
];

#[derive(Clone, Copy)]
pub struct Menu {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub selected: usize,
}

impl Menu {
    pub fn new(x: usize, y: usize, width: usize, height: usize) -> Option<Self> {
        if width < 13 || height < ITEMS.len() {
            return None;
        }
        let menu_width = width.min(21);
        Some(Self {
            x: x.min(width - menu_width),
            y: y.min(height - ITEMS.len()),
            width: menu_width,
            selected: 0,
        })
    }

    pub fn click(self, x: usize, y: usize) -> Option<Command> {
        if !(self.x..self.x + self.width).contains(&x) {
            return None;
        }
        ITEMS
            .get(y.checked_sub(self.y)?)
            .map(|entry| entry.0.clone())
    }

    pub fn navigate(&mut self, key: KeyCode) {
        self.selected = match key {
            KeyCode::Up => (self.selected + ITEMS.len() - 1) % ITEMS.len(),
            KeyCode::Down => (self.selected + 1) % ITEMS.len(),
            _ => self.selected,
        };
    }
}
