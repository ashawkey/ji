use crate::document::Document;
use crate::layout::previous;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use regex::{Regex, RegexBuilder};
use std::ops::Range;
use std::sync::LazyLock;

#[derive(Default)]
pub struct Search {
    pub query: String,
    pub replacement: Option<String>,
    pub replacing: bool,
    pub matches: Vec<Range<usize>>,
    pub error: Option<String>,
    prefilled: bool,
    case_sensitive: bool,
    whole_word: bool,
    regex: bool,
    pattern: Option<Regex>,
}

impl Search {
    pub fn new(doc: &mut Document, replace: bool) -> Self {
        let mut search = Self {
            replacement: replace.then(String::new),
            ..Self::default()
        };
        let selected = &doc.text[doc.selection()];
        if !selected.is_empty() && !selected.contains(['\r', '\n']) {
            search.query = selected.to_owned();
            search.prefilled = true;
            search.refresh(doc);
        }
        search
    }

    fn refresh(&mut self, doc: &mut Document) {
        self.matches.clear();
        self.error = None;
        self.pattern = None;
        let from = doc.selection().start;
        let previous_anchor = doc.anchor;
        doc.anchor = from;
        doc.cursor = from;
        if self.query.is_empty() {
            return;
        }
        let mut source = if self.regex {
            self.query.clone()
        } else {
            regex::escape(&self.query)
        };
        if self.whole_word {
            source = format!(r"\b(?:{source})\b");
        }
        let pattern = match RegexBuilder::new(&source)
            .case_insensitive(!self.case_sensitive)
            .multi_line(true)
            .build()
        {
            Ok(pattern) => pattern,
            Err(err) => {
                self.error = Some(
                    err.to_string()
                        .lines()
                        .last()
                        .unwrap_or("Invalid regex")
                        .into(),
                );
                return;
            }
        };
        self.matches
            .extend(pattern.find_iter(&doc.text).map(|m| m.range()));
        self.pattern = Some(pattern);
        let i = self.matches.partition_point(|m| m.start < from);
        if let Some(m) = self.matches.get(i).or_else(|| self.matches.first()) {
            // Preserve the direction of a prefilled selection for undo.
            if previous_anchor == m.end && from == m.start {
                doc.anchor = m.end;
                doc.cursor = m.start;
            } else {
                doc.anchor = m.start;
                doc.cursor = m.end;
            }
        }
    }

    fn current(&self, doc: &Document) -> Option<usize> {
        let selection = doc.selection();
        self.matches
            .binary_search_by_key(&selection.start, |m| m.start)
            .ok()
            .filter(|&i| self.matches[i] == selection)
    }

    fn navigate(&mut self, doc: &mut Document, backwards: bool) {
        let count = self.matches.len();
        if count == 0 {
            return;
        }
        self.prefilled = false;
        let from = doc.selection().start;
        let i = if backwards {
            (self.matches.partition_point(|m| m.start < from) + count - 1) % count
        } else {
            self.matches.partition_point(|m| m.start <= from) % count
        };
        doc.anchor = self.matches[i].start;
        doc.cursor = self.matches[i].end;
    }

    fn replace(&self, doc: &mut Document, all: bool) -> Option<String> {
        let current = self.current(doc)?;
        let replacement = self.replacement.as_deref()?;
        let ranges = if all {
            &self.matches[..]
        } else {
            &self.matches[current..=current]
        };
        // Build just the affected span, keeping the active match selected even
        // when earlier replacements change its absolute byte offset.
        let start = ranges[0].start;
        let mut end = start;
        let mut result = String::new();
        let mut selected = start..start;
        let expand = self.regex && replacement.contains('$');
        for range in ranges {
            result.push_str(&doc.text[end..range.start]);
            let anchor = start + result.len();
            if expand {
                // Match against the original document so anchors retain context.
                let captures = self.pattern.as_ref()?.captures_at(&doc.text, range.start)?;
                captures.expand(replacement, &mut result);
            } else {
                result.push_str(replacement);
            }
            if range == &self.matches[current] {
                selected = anchor..start + result.len();
            }
            end = range.end;
        }
        doc.change(start..end, &result, selected.start, selected.end);
        Some(format!("Replaced {}", ranges.len()))
    }

    pub fn key(&mut self, doc: &mut Document, key: KeyEvent) -> Option<String> {
        use KeyCode::*;
        let ctrl = key.modifiers == KeyModifiers::CONTROL;
        match key.code {
            Char('t') if ctrl => self.case_sensitive = !self.case_sensitive,
            Char('w') if ctrl => self.whole_word = !self.whole_word,
            Char('r') if ctrl => self.regex = !self.regex,
            Char('a') if ctrl && self.replacing => return self.replace(doc, true),
            Enter if self.replacing && key.modifiers.is_empty() => return self.replace(doc, false),
            Up | Down | Enter => {
                let backwards = key.code == Up
                    || (key.code == Enter && key.modifiers.contains(KeyModifiers::SHIFT));
                self.navigate(doc, backwards);
                return None;
            }
            Tab | BackTab if self.replacement.is_some() => {
                self.replacing = !self.replacing;
                return None;
            }
            Backspace => {
                if self.replacing {
                    let text = self.replacement.as_mut()?;
                    text.truncate(previous(text, text.len()));
                    return None;
                }
                if self.prefilled {
                    self.query.clear();
                    self.prefilled = false;
                } else {
                    self.query.truncate(previous(&self.query, self.query.len()));
                }
            }
            Char(c) if (key.modifiers - KeyModifiers::SHIFT).is_empty() && !c.is_control() => {
                self.paste(doc, c.encode_utf8(&mut [0; 4]));
                return None;
            }
            _ => return None,
        }
        self.refresh(doc);
        None
    }

    pub fn paste(&mut self, doc: &mut Document, text: &str) {
        let first = text.split(['\r', '\n']).next().unwrap();
        if first.is_empty() {
            return;
        }
        if self.replacing {
            if let Some(replacement) = &mut self.replacement {
                replacement.push_str(first);
            }
        } else {
            if self.prefilled {
                self.query.clear();
                self.prefilled = false;
            }
            self.query.push_str(first);
            self.refresh(doc);
        }
    }

    pub fn actions(&self) -> &'static str {
        if self.error.is_some() {
            "Invalid regex"
        } else if self.matches.is_empty() && !self.query.is_empty() {
            "No match"
        } else if self.replacing {
            "Enter one ^A all Tab find"
        } else if self.replacement.is_some() {
            "Enter next Tab replace"
        } else {
            "Enter next Esc close"
        }
    }

    pub fn hint(&self, doc: &Document) -> String {
        let index = self.current(doc).map_or(0, |i| i + 1);
        let action = self.actions();
        let flag = |on| if on { '+' } else { '-' };
        format!(
            "{index}/{} ^T case{} ^W word{} ^R regex{}  {action}",
            self.matches.len(),
            flag(self.case_sensitive),
            flag(self.whole_word),
            flag(self.regex)
        )
    }
}

/// Other exact, case-sensitive words intersecting the viewport. Include one
/// word's worth of context so soft wraps never create artificial boundaries.
pub fn occurrences(
    text: &str,
    selection: Range<usize>,
    visible: Range<usize>,
) -> Vec<Range<usize>> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\w+").unwrap());
    if selection.is_empty() || visible.is_empty() {
        return Vec::new();
    }
    let needle = &text[selection.clone()];
    let before = text.floor_char_boundary(selection.start.saturating_sub(1));
    let after = text.ceil_char_boundary(selection.end + 1);
    if WORD
        .find(&text[before..after])
        .is_none_or(|m| before + m.start() != selection.start || before + m.end() != selection.end)
    {
        return Vec::new();
    }
    let start = text.floor_char_boundary(visible.start.saturating_sub(needle.len()));
    let end = text.ceil_char_boundary(visible.end + needle.len());
    WORD.find_iter(&text[start..end])
        .filter(|m| m.as_str() == needle)
        .map(|m| start + m.start()..start + m.end())
        .filter(|r| r != &selection && r.start < visible.end && r.end > visible.start)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use KeyCode::*;

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(Char(c), KeyModifiers::CONTROL)
    }

    #[test]
    fn prefill_overwrite_and_grapheme_backspace() {
        let mut doc = Document::from_stdin("cat 猫e\u{301}\ncat".into());
        doc.cursor = 3;
        let mut search = Search::new(&mut doc, false);
        assert_eq!(search.query, "cat");
        assert_eq!(search.matches, [0..3, 11..14]);
        search.key(&mut doc, Tab.into());
        assert!(!search.replacing);
        assert!(search.replacement.is_none());
        search.key(&mut doc, Char('猫').into());
        search.paste(&mut doc, "e\u{301}\r\nignored");
        assert_eq!(doc.selection(), 4..10);
        search.key(&mut doc, Backspace.into());
        assert_eq!(search.query, "猫");
        assert_eq!(doc.selection(), 4..7);
        doc.cursor = doc.text.len();
        let mut search = Search::new(&mut doc, false);
        assert!(search.query.is_empty());
        search.paste(&mut doc, "cat");
        assert_eq!(doc.selection(), 11..14);
        let mut search = Search::new(&mut doc, false);
        search.paste(&mut doc, "猫");
        assert_eq!(search.query, "猫");
    }

    #[test]
    fn navigation_wraps_and_toggles_recompute_unicode_matches() {
        let mut doc = Document::from_stdin("É é é_ é".into());
        let mut search = Search::new(&mut doc, false);
        search.paste(&mut doc, "é");
        assert_eq!(search.matches, [0..2, 3..5, 6..8, 10..12]);
        search.key(&mut doc, Up.into());
        assert!(search.hint(&doc).starts_with("4/4"));
        search.key(&mut doc, Enter.into());
        assert_eq!(doc.selection(), 0..2);
        search.key(&mut doc, KeyEvent::new(Enter, KeyModifiers::SHIFT));
        assert_eq!(doc.selection(), 10..12);
        search.key(&mut doc, Down.into());
        search.key(&mut doc, ctrl('t'));
        assert_eq!(doc.selection(), 3..5);
        search.key(&mut doc, ctrl('w'));
        assert_eq!(search.matches, [3..5, 10..12]);
        for hint in ["1/2", "^T case+", "^W word+", "^R regex-"] {
            assert!(search.hint(&doc).contains(hint));
        }
    }

    #[test]
    fn invalid_regex_and_no_match_cannot_replace() {
        let mut doc = Document::from_stdin("[a]".into());
        let mut search = Search::new(&mut doc, true);
        search.paste(&mut doc, "[");
        assert_eq!(doc.selection(), 0..1);
        search.key(&mut doc, ctrl('r'));
        assert!(search.error.is_some());
        assert!(search.matches.is_empty());
        search.key(&mut doc, Tab.into());
        assert_eq!(search.key(&mut doc, ctrl('a')), None);
        search.key(&mut doc, Tab.into());
        search.paste(&mut doc, "z]");
        assert!(search.error.is_none());
        assert!(search.hint(&doc).contains("No match"));
        search.key(&mut doc, Tab.into());
        assert_eq!(search.key(&mut doc, Enter.into()), None);
        assert_eq!(doc.text, "[a]");
    }

    #[test]
    fn literal_replace_one_respects_navigation_and_dollars() {
        let mut doc = Document::from_stdin("a.b axb a.b".into());
        let mut search = Search::new(&mut doc, true);
        search.paste(&mut doc, "a.b");
        search.key(&mut doc, Tab.into());
        search.paste(&mut doc, "$1👩‍💻\nignored");
        search.key(&mut doc, Backspace.into());
        search.key(&mut doc, Down.into());
        assert_eq!(
            search.key(&mut doc, Enter.into()).as_deref(),
            Some("Replaced 1")
        );
        assert_eq!(doc.text, "a.b axb $1");
        assert_eq!(doc.selection(), 8..10);
        doc.undo();
        assert_eq!(doc.text, "a.b axb a.b");
        assert_eq!(doc.selection(), 8..11);
    }

    #[test]
    fn replace_all_expands_captures_and_maps_active_selection_in_one_edit() {
        let mut doc = Document::from_stdin("# 1 中 23 !".into());
        let mut search = Search::new(&mut doc, true);
        search.key(&mut doc, ctrl('r'));
        search.paste(&mut doc, r"(?<n>\d+)");
        search.key(&mut doc, Enter.into());
        search.key(&mut doc, Tab.into());
        search.paste(&mut doc, "猫${n}=$1");
        assert_eq!(
            search.key(&mut doc, ctrl('a')).as_deref(),
            Some("Replaced 2")
        );
        assert_eq!(doc.text, "# 猫1=1 中 猫23=23 !");
        assert_eq!(&doc.text[doc.selection()], "猫23=23");
        doc.undo();
        assert_eq!(doc.text, "# 1 中 23 !");
        assert_eq!(doc.selection(), 8..10);
        doc.redo();
        assert_eq!(&doc.text[doc.selection()], "猫23=23");
    }

    #[test]
    fn empty_replacement_deletes_and_undo_restores_backwards_selection() {
        let mut doc = Document::from_stdin("猫b猫".into());
        doc.anchor = 3;
        let mut search = Search::new(&mut doc, true);
        search.key(&mut doc, Tab.into());
        search.key(&mut doc, ctrl('a'));
        assert_eq!(doc.text, "b");
        assert_eq!(doc.selection(), 0..0);
        doc.undo();
        assert_eq!((doc.anchor, doc.cursor), (3, 0));
    }

    #[test]
    fn zero_width_navigation_and_replace_use_original_line_boundaries() {
        let mut doc = Document::from_stdin("猫\nx".into());
        let mut search = Search::new(&mut doc, true);
        search.key(&mut doc, ctrl('r'));
        search.paste(&mut doc, "^");
        assert_eq!(search.matches, [0..0, 4..4]);
        search.key(&mut doc, Enter.into());
        assert_eq!(doc.selection(), 4..4);
        search.key(&mut doc, Tab.into());
        search.paste(&mut doc, ">");
        search.key(&mut doc, ctrl('a'));
        assert_eq!(doc.text, ">猫\n>x");
        assert_eq!(doc.selection(), 5..6);
    }

    #[test]
    fn occurrences_require_whole_selected_word_and_real_viewport_boundaries() {
        let text = "cat catx cat Cat cat_cat cat";
        assert_eq!(occurrences(text, 0..3, 0..text.len()), [9..12, 25..28]);
        assert_eq!(occurrences(text, 0..3, 10..20), vec![9..12]);
        assert!(occurrences(text, 0..3, 4..7).is_empty());
        for selection in [0..0, 0..4, 4..7, 3..4] {
            assert!(occurrences(text, selection, 0..text.len()).is_empty());
        }
        assert_eq!(occurrences("猫 猫 猫咪", 0..3, 4..14), vec![4..7]);
    }
}
