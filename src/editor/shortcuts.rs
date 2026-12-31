use super::*;

/// Only active in the document, never while typing in a prompt.
pub(super) fn shortcut(key: KeyEvent) -> Option<Command> {
    use Command::*;
    use KeyCode::*;
    use KeyModifiers as M;
    let shift = key.modifiers.contains(M::SHIFT);
    // On Unix crossterm decodes the legacy bytes 0x1f and 0x1c as
    // Ctrl+7 and Ctrl+4. Plain Ctrl+K must remain Copy.
    Some(match (key.modifiers - M::SHIFT, key.code) {
        (M::CONTROL, Char('d')) if !shift => SelectNext,
        (M::CONTROL, Char('/' | '7')) if !shift => Lines("comment"),
        (M::CONTROL, Char('k' | 'K')) if shift => Lines("deleteline"),
        (M::CONTROL, Char('K')) => Copy,
        (M::CONTROL, Char('\\')) if shift => Bracket,
        (M::CONTROL, Char('|' | '4')) => Bracket,
        (M::CONTROL, Left) if shift => SelectWordLeft,
        (M::CONTROL, Right) if shift => SelectWordRight,
        (M::CONTROL, Left) => WordLeft,
        (M::CONTROL, Right) => WordRight,
        (M::CONTROL, Backspace) if !shift => DeleteWordLeft,
        (M::CONTROL, Delete) if !shift => DeleteWordRight,
        (M::ALT, Left) if !shift => Back,
        (M::ALT, Right) if !shift => Forward,
        (M::ALT, Up) => Lines(if shift { "duplicateup" } else { "moveup" }),
        (M::ALT, Down) => Lines(if shift { "duplicate" } else { "movedown" }),
        (M::SUPER | M::META, Char('d')) if !shift => SelectNext,
        (M::SUPER | M::META, Char('/')) if !shift => Lines("comment"),
        _ => return None,
    })
}

impl Editor {
    pub(super) fn select_next(&mut self) {
        let current = self.doc.selection();
        if current.is_empty() {
            let Some(range) = crate::search::word_at(&self.doc.text, self.doc.cursor) else {
                self.notice("No word at cursor");
                return;
            };
            self.select(range.start, range.end);
            self.doc.whole_match = true;
        } else {
            let Some(range) = crate::search::next_selection(&self.doc) else {
                self.notice("No more matches");
                return;
            };
            let i = self.doc.extra.partition_point(|r| r.start < current.start);
            self.doc.extra.insert(i, current);
            self.doc.anchor = range.start;
            self.doc.cursor = range.end;
            self.selection_changed = true;
        }
        self.goal = None;
        self.reveal();
    }

    pub(super) fn move_word(&mut self, backwards: bool, extend: bool) {
        let pos = editing::word_target(&self.doc.text, self.doc.cursor, backwards);
        self.goal = None;
        self.select(if extend { self.doc.anchor } else { pos }, pos);
        self.reveal();
    }

    pub(super) fn delete(&mut self, backwards: bool, by_word: bool) {
        self.doc.replace_many("", |text, range| {
            if !range.is_empty() {
                return range;
            }
            let pos = range.start;
            let target = if by_word {
                editing::word_target(text, pos, backwards)
            } else if backwards {
                previous(text, pos)
            } else {
                next(text, pos)
            };
            pos.min(target)..pos.max(target)
        });
        self.edited();
    }

    pub(super) fn jump_bracket(&mut self) {
        let pos = self.doc.cursor;
        if let Some((open, close)) = editing::brackets(&self.doc.text, pos) {
            self.jump(if pos >= close { open } else { close });
        } else {
            self.notice("No matching bracket");
        }
    }
}
