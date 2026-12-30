use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthChar;

pub fn previous(text: &str, pos: usize) -> usize {
    text[..pos]
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(i, _)| i)
}

pub fn next(text: &str, pos: usize) -> usize {
    pos + text[pos..].graphemes(true).next().map_or(0, str::len)
}

pub fn line(text: &str, pos: usize) -> Range<usize> {
    let start = text[..pos].rfind('\n').map_or(0, |i| i + 1);
    let end = text[pos..].find('\n').map_or(text.len(), |i| pos + i);
    start..end
}

pub fn word(text: &str, pos: usize) -> Range<usize> {
    let range = line(text, pos);
    let mut start = range.start;
    for part in text[range].split_word_bounds() {
        let end = start + part.len();
        if pos < end {
            return start..end;
        }
        start = end;
    }
    pos..pos
}

// Never forward control characters from the file, path or pasted text to the terminal.
pub fn glyph(g: &str, col: usize) -> (&str, usize) {
    cell(g, col, 4)
}

pub fn cell(g: &str, col: usize, tabsize: usize) -> (&str, usize) {
    if g == "\t" {
        let width = tabsize - col % tabsize;
        return (&"                                "[..width], width);
    }
    // xterm's Unicode11 provider adds codepoint widths even inside a ZWJ cluster.
    // Keep the cluster indivisible during navigation and selection.
    let width = g.chars().filter_map(UnicodeWidthChar::width).sum();
    if width == 0 || g.chars().any(char::is_control) {
        ("�", 1)
    } else {
        (g, width)
    }
}

pub fn clipped(text: &str, width: usize) -> (String, usize) {
    let mut value = String::new();
    let mut col = 0;
    for g in text.graphemes(true) {
        let (visible, len) = glyph(g, col);
        if col + len > width {
            break;
        }
        col += len;
        value.push_str(visible);
    }
    (value, col)
}

#[derive(Debug)]
pub struct Row {
    pub range: Range<usize>,
    pub number: usize,
    tabsize: usize,
}

impl Row {
    pub fn hit(&self, text: &str, x: usize) -> Range<usize> {
        let mut col = 0;
        for (offset, g) in text[self.range.clone()].grapheme_indices(true) {
            col += cell(g, col, self.tabsize).1;
            if col > x {
                let start = self.range.start + offset;
                return start..start + g.len();
            }
        }
        self.range.end..self.range.end
    }
}

#[derive(Debug)]
pub struct Layout {
    pub rows: Vec<Row>,
    pub width: usize,
    pub wrap: bool,
    pub tabsize: usize,
}

impl Layout {
    #[cfg(test)]
    pub fn new(text: &str, width: usize) -> Self {
        Self::configured(text, width, true, 4)
    }

    pub fn configured(text: &str, width: usize, wrap: bool, tabsize: usize) -> Self {
        let mut rows = Vec::new();
        if !wrap {
            let mut start = 0;
            for (i, line) in text.split('\n').enumerate() {
                let end = start + line.len();
                rows.push(Row {
                    range: start..end,
                    number: i + 1,
                    tabsize,
                });
                start = end + 1;
            }
            return Self {
                rows,
                width,
                wrap,
                tabsize,
            };
        }
        let (mut start, mut col, mut number) = (0, 0, 1);
        // Leave one cell for the insertion cursor on a full line.
        for (pos, g) in text.grapheme_indices(true) {
            if g == "\n" || g == "\r\n" {
                rows.push(Row {
                    range: start..pos,
                    number,
                    tabsize,
                });
                number += 1;
                start = pos + g.len();
                col = 0;
            } else {
                let len = cell(g, col, tabsize).1;
                if col != 0 && col + len >= width {
                    rows.push(Row {
                        range: start..pos,
                        number,
                        tabsize,
                    });
                    start = pos;
                    col = cell(g, 0, tabsize).1;
                } else {
                    col += len;
                }
            }
        }
        rows.push(Row {
            range: start..text.len(),
            number,
            tabsize,
        });
        Self {
            rows,
            width,
            wrap,
            tabsize,
        }
    }

    pub fn row_at(&self, pos: usize) -> usize {
        self.rows.partition_point(|row| row.range.start <= pos) - 1
    }

    pub fn locate(&self, text: &str, pos: usize) -> (usize, usize) {
        let y = self.row_at(pos);
        let x = text[self.rows[y].range.start..pos]
            .graphemes(true)
            .fold(0, |col, g| col + cell(g, col, self.tabsize).1);
        (y, x)
    }

    pub fn vertical(&self, text: &str, y: usize, col: usize) -> usize {
        let pos = self.rows[y].hit(text, col).start;
        if self.rows.get(y + 1).is_some_and(|r| r.range.start == pos) {
            previous(text, pos)
        } else {
            pos
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_testing_maps_tabs_and_wide_cells_back_to_source() {
        let s = "a\t中e\u{301}👩‍💻\n";
        let view = Layout::new(s, 8);
        assert_eq!(&s[view.rows[0].hit(s, 3)], "\t");
        assert_eq!(&s[view.rows[0].hit(s, 5)], "中");
        assert_eq!(&s[view.rows[0].hit(s, 6)], "e\u{301}");
        assert_eq!(&s[view.rows[1].hit(s, 3)], "👩‍💻");
        assert_eq!(view.locate(s, s.len()), (2, 0));
        assert_eq!(view.rows[1].number, 1);
        assert_eq!(view.vertical(s, 0, 7), 5);
    }

    #[test]
    fn controls_never_reach_the_terminal() {
        assert_eq!(clipped("x\x1b]52;\x07\u{9b}", 9).0, "x�]52;��");
    }
}
