use similar::{capture_diff_slices_deadline, Algorithm, DiffTag};
use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq, Eq)]
pub struct Hunk {
    /// One-based position in the new document. Deletions mark one adjacent line.
    pub line: usize,
    pub count: usize,
    pub kind: char,
    pub lines: Vec<String>,
}

pub fn compare(old: &str, new: &str) -> Vec<Hunk> {
    diff(old, new, true)
}

pub fn markers(old: &str, new: &str) -> Vec<Hunk> {
    diff(old, new, false)
}

fn diff(old: &str, new: &str, details: bool) -> Vec<Hunk> {
    if old == new {
        return Vec::new();
    }
    // Match the editor's LF boundaries (a lone CR is content), retaining EOF changes.
    let eof_changed =
        !old.is_empty() && !new.is_empty() && old.ends_with('\n') != new.ends_with('\n');
    let old: Vec<_> = old.split_inclusive('\n').collect();
    let new: Vec<_> = new.split_inclusive('\n').collect();
    // Keep interactive edits responsive even when Myers encounters unrelated files.
    let deadline = Instant::now() + Duration::from_millis(50);
    let ops = capture_diff_slices_deadline(Algorithm::Myers, &old, &new, Some(deadline));
    let mut hunks = Vec::new();
    for op in ops {
        let (tag, before, after) = op.as_tag_tuple();
        let kind = match tag {
            DiffTag::Equal => continue,
            DiffTag::Insert => '+',
            DiffTag::Delete => '-',
            DiffTag::Replace => '~',
        };
        let line = (after.start + 1).min(new.len().max(1));
        let count = after.len().max(1);
        let mut lines = Vec::new();
        if details {
            lines.reserve(before.len() + after.len());
            for (prefix, rows) in [('-', &old[before]), ('+', &new[after])] {
                for row in rows {
                    let content = row.strip_suffix('\n');
                    lines.push(format!("{prefix} {}", content.unwrap_or(row)));
                    if eof_changed && content.is_none() {
                        lines.push("\\ No newline at end of file".into());
                    }
                }
            }
        }
        hunks.push(Hunk {
            line,
            count,
            kind,
            lines,
        });
    }
    hunks
}

/// Read the raw UTF-8 blob, not the index, working tree, or a textconv filter.
pub fn git_head(path: &Path) -> io::Result<String> {
    let name = path.file_name().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "Git diff requires a file path")
    })?;
    // HEAD:./ is relative to Git's working directory, even in a nested directory.
    let mut object = OsString::from("HEAD:./");
    object.push(name);
    let output = Command::new("git")
        .arg("-C")
        .arg(path.parent().unwrap_or(Path::new(".")))
        .args(["--no-replace-objects", "cat-file", "blob"])
        .arg(object)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .output()
        .map_err(|e| io::Error::new(e.kind(), format!("cannot run git: {e}")))?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr);
        let reason: String = message
            .lines()
            .next()
            .unwrap_or("cannot read file from Git HEAD")
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        return Err(io::Error::other(reason));
    }
    String::from_utf8(output.stdout)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Git HEAD file is not UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hunks_use_new_line_numbers_and_include_both_sides() {
        let hunks = compare("a\nkeep\nremove\nend\n", "猫\nx\nkeep\nend\nlast\n");
        assert_eq!(hunks.len(), 3);
        let positions: Vec<_> = hunks.iter().map(|h| (h.line, h.count, h.kind)).collect();
        assert_eq!(positions, [(1, 2, '~'), (4, 1, '-'), (5, 1, '+')]);
        assert_eq!(hunks[0].lines, ["- a", "+ 猫", "+ x"]);
        assert_eq!(hunks[1].lines, ["- remove"]);
        assert_eq!(hunks[2].lines, ["+ last"]);
    }

    #[test]
    fn deletion_anchors_and_empty_inputs_are_in_bounds() {
        assert!(compare("", "").is_empty());
        assert!(compare("same", "same").is_empty());
        assert_eq!(compare("", "a\nb\n")[0].count, 2);
        for (old, new, line) in [
            ("a\nb\n", "", 1),
            ("a\nb\n", "b\n", 1),
            ("a\nb\nc\n", "a\nb\n", 2),
        ] {
            let hunks = compare(old, new);
            assert_eq!(hunks.len(), 1);
            assert_eq!(
                (hunks[0].kind, hunks[0].line, hunks[0].count),
                ('-', line, 1)
            );
        }
    }

    #[test]
    fn lone_cr_is_not_a_line_break_and_final_newline_matters() {
        let hunks = compare("a\rb\nc", "a\rb\nc\n");
        assert_eq!(hunks.len(), 1);
        assert_eq!(hunks[0].line, 2);
        assert_eq!(
            hunks[0].lines,
            ["- c", "\\ No newline at end of file", "+ c"]
        );
    }

    #[test]
    fn git_requires_a_filename() {
        assert_eq!(
            git_head(Path::new("")).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
}
