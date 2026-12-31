use std::borrow::Cow;
use std::cell::Cell;
use std::fs;
use std::io::{self, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tempfile::NamedTempFile;

#[derive(Clone, Copy, PartialEq)]
struct Stamp {
    modified: SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

fn stamp(meta: &fs::Metadata) -> Option<Stamp> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    Some(Stamp {
        modified: meta.modified().ok()?,
        #[cfg(unix)]
        identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
    })
}

fn normalize(raw: Cow<'_, str>) -> Cow<'_, str> {
    if raw.contains("\r\n") {
        Cow::Owned(raw.replace("\r\n", "\n"))
    } else {
        raw
    }
}

struct Splice {
    start: usize,
    removed: String,
    inserted: String,
}

struct Carets {
    anchor: usize,
    cursor: usize,
    extra: Vec<Range<usize>>,
    whole_match: bool,
}

struct Edit {
    before: Carets,
    after: Carets,
    // Original offsets, in ascending order. Apply from right to left.
    changes: Vec<Splice>,
}

// Keep the original offset and revision so undoing a deletion also restores
// jump targets inside the deleted text. Resolve only when visiting a target.
#[derive(Clone, Copy, PartialEq)]
struct Location {
    pos: usize,
    revision: usize,
}

impl Location {
    fn resolve(self, history: &[Edit], revision: usize) -> usize {
        let mut pos = self.pos;
        let mut shift = |start: usize, old: usize, new: usize| {
            if pos > start {
                pos = if pos < start + old {
                    start
                } else {
                    pos - old + new
                };
            }
        };
        if self.revision <= revision {
            for edit in &history[self.revision..revision] {
                for c in edit.changes.iter().rev() {
                    shift(c.start, c.removed.len(), c.inserted.len());
                }
            }
        } else {
            for edit in history[revision..self.revision].iter().rev() {
                for c in &edit.changes {
                    shift(c.start, c.inserted.len(), c.removed.len());
                }
            }
        }
        pos
    }
}

pub struct Document {
    pub text: String,
    pub cursor: usize,
    pub anchor: usize,
    // Sorted secondary selections. The primary caret follows the newest match.
    pub extra: Vec<Range<usize>>,
    pub whole_match: bool,
    back: Vec<Location>,
    forward: Vec<Location>,
    // Earliest changed byte since the last syntax pass, including undo/redo.
    pub changed_from: Option<usize>,
    path: PathBuf,
    disk: Option<String>, // Exact bytes for conflict detection, not part of history.
    checked: Cell<Option<(Stamp, bool)>>, // Last poll and its result, never trusted by save.
    crlf: bool,
    history: Vec<Edit>,
    applied: usize,
    saved: Option<usize>,
}

impl Document {
    pub fn open(path: &Path) -> io::Result<Self> {
        match Self::load(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::new(path, Cow::Borrowed(""))),
            result => result,
        }
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        let meta = fs::metadata(path)?;
        if !meta.is_file() {
            return Err(io::Error::other("not a regular file"));
        }
        let disk = fs::read_to_string(path)?;
        let mut doc = Self::new(path, Cow::Borrowed(&disk));
        doc.disk = Some(disk);
        doc.checked.set(stamp(&meta).map(|s| (s, false)));
        Ok(doc)
    }

    pub fn from_stdin(text: String) -> Self {
        let mut doc = Self::new(Path::new(""), Cow::Borrowed(&text));
        doc.disk = Some(text);
        doc
    }

    fn new(path: &Path, raw: Cow<'_, str>) -> Self {
        let crlf = raw
            .split_once('\n')
            .is_some_and(|(line, _)| line.ends_with('\r'));
        Self {
            text: normalize(raw).into_owned(),
            cursor: 0,
            anchor: 0,
            extra: Vec::new(),
            whole_match: false,
            back: Vec::new(),
            forward: Vec::new(),
            changed_from: None,
            path: path.to_owned(),
            disk: None,
            checked: Cell::new(None),
            crlf,
            history: Vec::new(),
            applied: 0,
            saved: Some(0),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn original_len(&self) -> usize {
        self.disk.as_ref().map_or(0, String::len)
    }

    pub fn original(&self) -> Cow<'_, str> {
        normalize(Cow::Borrowed(self.disk.as_deref().unwrap_or_default()))
    }

    pub fn crlf(&self) -> bool {
        self.crlf
    }

    pub fn dirty(&self) -> bool {
        self.saved != Some(self.applied)
    }

    pub fn selection(&self) -> Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }

    fn selections(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        let current = self.selection();
        let i = self.extra.partition_point(|r| r.start < current.start);
        self.extra[..i]
            .iter()
            .cloned()
            .chain([current])
            .chain(self.extra[i..].iter().cloned())
    }

    pub fn selected_text(&self) -> Cow<'_, str> {
        let current = self.selection();
        if self.extra.is_empty() || current.is_empty() {
            return Cow::Borrowed(&self.text[current]);
        }
        let mut text = String::new();
        for range in self.selections() {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&self.text[range]);
            if text.len() > crate::selection::LIMIT {
                break; // Both clipboard protocols reject oversized selections.
            }
        }
        Cow::Owned(text)
    }

    pub fn record_jump(&mut self, origin: usize) {
        let origin = Location {
            pos: origin,
            revision: self.applied,
        };
        if self.back.last() != Some(&origin) {
            if self.back.len() == 100 {
                self.back.remove(0);
            }
            self.back.push(origin);
        }
        self.forward.clear();
    }

    pub fn revisit(&mut self, back: bool) -> Option<usize> {
        let (from, to) = if back {
            (&mut self.back, &mut self.forward)
        } else {
            (&mut self.forward, &mut self.back)
        };
        while let Some(location) = from.pop() {
            let pos = location.resolve(&self.history, self.applied);
            if pos != self.cursor {
                to.push(Location {
                    pos: self.cursor,
                    revision: self.applied,
                });
                return Some(pos);
            }
        }
        None
    }

    pub fn replace(&mut self, text: &str) {
        self.replace_many(text, |_, range| range);
    }

    /// `anchor` and `cursor` are absolute UTF-8 byte offsets after replacement.
    pub fn change(&mut self, range: Range<usize>, replacement: &str, anchor: usize, cursor: usize) {
        let after = Carets {
            anchor,
            cursor,
            extra: Vec::new(),
            whole_match: false,
        };
        let change = Splice {
            start: range.start,
            removed: self.text[range].to_owned(),
            inserted: replacement.to_owned(),
        };
        self.commit(vec![change], after);
    }

    pub fn replace_many(
        &mut self,
        text: &str,
        expand: impl Fn(&str, Range<usize>) -> Range<usize>,
    ) {
        let primary = self.selection();
        if self.extra.is_empty() {
            let range = expand(&self.text, primary);
            let end = range.start + text.len();
            self.change(range, text, end, end);
            return;
        }
        let mut merged: Vec<Range<usize>> = Vec::new();
        let mut active = 0;
        for range in self.selections() {
            let main = range == primary;
            let range = expand(&self.text, range);
            // Nearby cursors may delete overlapping words or meet after deletion.
            if let Some(last) = merged
                .last_mut()
                .filter(|r| text.is_empty() && r.end >= range.start)
            {
                last.end = last.end.max(range.end);
            } else {
                merged.push(range);
            }
            if main {
                active = merged.len() - 1;
            }
        }
        let mut changes = Vec::new();
        let mut extra = Vec::new();
        let mut cursor = 0;
        let mut removed = 0;
        for (i, range) in merged.into_iter().enumerate() {
            let end = range.start - removed + (i + 1) * text.len();
            if i == active {
                cursor = end;
            } else {
                extra.push(end..end);
            }
            removed += range.len();
            changes.push(Splice {
                start: range.start,
                removed: self.text[range].to_owned(),
                inserted: text.to_owned(),
            });
        }
        self.commit(
            changes,
            Carets {
                anchor: cursor,
                cursor,
                extra,
                whole_match: false,
            },
        );
    }

    fn commit(&mut self, mut changes: Vec<Splice>, after: Carets) {
        changes.retain(|c| c.removed != c.inserted);
        if changes.is_empty() {
            self.whole_match = after.whole_match;
            (self.anchor, self.cursor, self.extra) = (after.anchor, after.cursor, after.extra);
            return;
        }
        if self.applied < self.history.len() {
            // Rebase only targets on the redo branch we're about to discard.
            for target in self.back.iter_mut().chain(&mut self.forward) {
                if target.revision > self.applied {
                    target.pos = target.resolve(&self.history, self.applied);
                    target.revision = self.applied;
                }
            }
            self.history.truncate(self.applied);
        }
        // A new branch can never reach a save point in the discarded redo tail.
        self.saved = self.saved.filter(|&index| index <= self.applied);
        let before = Carets {
            anchor: self.anchor,
            cursor: self.cursor,
            extra: std::mem::take(&mut self.extra),
            whole_match: self.whole_match,
        };
        self.history.push(Edit {
            before,
            after,
            changes,
        });
        self.redo();
    }

    pub fn undo(&mut self) {
        if self.applied == 0 {
            return;
        }
        self.applied -= 1;
        self.apply_edit(true);
    }

    pub fn redo(&mut self) {
        if self.applied < self.history.len() {
            self.apply_edit(false);
            self.applied += 1;
        }
    }

    fn apply_edit(&mut self, undo: bool) {
        let edit = &self.history[self.applied];
        let start = edit.changes[0].start;
        self.changed_from = Some(self.changed_from.unwrap_or(start).min(start));
        let mut apply = |start: usize, old: &str, new: &str| {
            let end = start + old.len();
            self.text.replace_range(start..end, new);
        };
        let carets = if undo {
            for change in &edit.changes {
                apply(change.start, &change.inserted, &change.removed);
            }
            &edit.before
        } else {
            for change in edit.changes.iter().rev() {
                apply(change.start, &change.removed, &change.inserted);
            }
            &edit.after
        };
        (self.anchor, self.cursor) = (carets.anchor, carets.cursor);
        self.extra.clone_from(&carets.extra);
        self.whole_match = carets.whole_match;
    }

    pub fn external_change(&self) -> io::Result<bool> {
        self.disk_changed(true)
    }

    fn disk_changed(&self, use_cache: bool) -> io::Result<bool> {
        if self.path.as_os_str().is_empty() {
            return Ok(false);
        }
        let metadata = if self.disk.is_some() {
            fs::metadata(&self.path)
        } else {
            // Even a dangling link would prevent creating a new file.
            fs::symlink_metadata(&self.path)
        };
        let meta = match metadata {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(self.disk.is_some()),
            Err(e) => return Err(e),
        };
        let Some(original) = &self.disk else {
            return Ok(true);
        };
        if !meta.is_file() || meta.len() != original.len() as u64 {
            return Ok(true);
        }
        let current = stamp(&meta);
        if let Some((previous, changed)) = self.checked.get() {
            if use_cache && Some(previous) == current {
                return Ok(changed);
            }
        }
        let changed = fs::read(&self.path)? != original.as_bytes();
        self.checked.set(current.map(|s| (s, changed)));
        Ok(changed)
    }

    pub fn save(&mut self) -> io::Result<()> {
        if self.path.as_os_str().is_empty() {
            return Err(io::Error::other("no file path; use save as"));
        }
        if self.disk.is_some() && !self.dirty() {
            if self.disk_changed(false)? {
                return Err(io::Error::other("file changed on disk"));
            }
            return Ok(());
        }
        self.write_to(None)
    }

    pub fn save_as(&mut self, path: &Path) -> io::Result<()> {
        self.write_to(Some(path))
    }

    fn write_to(&mut self, new_path: Option<&Path>) -> io::Result<()> {
        let path = new_path.unwrap_or(&self.path);
        // Reject trailing separators and `/.` before absolute() can strip them.
        let raw = path.as_os_str().as_encoded_bytes();
        let name = raw.rsplit(|&b| std::path::is_separator(b as char)).next();
        if matches!(name, Some(b"" | b"." | b"..")) {
            return Err(io::Error::other("expected a file name"));
        }
        // Resolve bare names and Windows drive-relative paths without requiring
        // the file to exist. Keep the user's spelling in self.path.
        let path = &std::path::absolute(path)?;
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("no parent directory"))?;
        let original = self.disk.as_ref().filter(|_| new_path.is_none());
        if original.is_none() {
            fs::create_dir_all(parent)?;
        }
        let output = if let Some(raw) = self.disk.as_ref().filter(|_| !self.dirty()) {
            raw.clone()
        } else if self.crlf {
            self.text.replace('\n', "\r\n")
        } else {
            self.text.clone()
        };
        let mut temp = NamedTempFile::new_in(parent)?;
        temp.write_all(output.as_bytes())?;
        let file = if let Some(original) = original {
            let meta = fs::symlink_metadata(path)?;
            if !meta.is_file() {
                return Err(io::Error::other("refusing to replace a link or non-file"));
            }
            #[cfg(unix)]
            if std::os::unix::fs::MetadataExt::nlink(&meta) > 1 {
                return Err(io::Error::other("refusing to replace a hard-linked file"));
            }
            temp.as_file().set_permissions(meta.permissions())?;
            temp.as_file().sync_all()?;
            if fs::read(path)? != original.as_bytes() {
                return Err(io::Error::other("file changed on disk"));
            }
            temp.persist(path)?
        } else {
            temp.as_file().sync_all()?;
            temp.persist_noclobber(path)?
        };
        let current = file.metadata().ok().and_then(|meta| stamp(&meta));
        self.checked.set(current.map(|s| (s, false)));
        if let Some(path) = new_path {
            self.path = path.to_owned();
        }
        self.disk = Some(output);
        self.saved = Some(self.applied);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn change_keeps_selections_independent_of_the_edited_range() {
        let mut doc = Document::from_stdin("a猫b".into());
        (doc.anchor, doc.cursor) = (5, 4);
        doc.change(1..4, "🙂x", 6, 1);
        assert_eq!(doc.text, "a🙂xb");
        assert_eq!((doc.anchor, doc.cursor), (6, 1));
        assert_eq!(doc.changed_from.take(), Some(1));
        doc.undo();
        assert_eq!(doc.text, "a猫b");
        assert_eq!((doc.anchor, doc.cursor), (5, 4));
        assert_eq!(doc.changed_from.take(), Some(1));
        doc.change(0..1, "a", 0, 4);
        assert_eq!((doc.anchor, doc.cursor), (0, 4));
        assert_eq!(doc.changed_from, None);
        doc.redo();
        assert_eq!(doc.text, "a🙂xb");
        assert_eq!((doc.anchor, doc.cursor), (6, 1));
        assert_eq!(doc.changed_from, Some(1));
    }

    #[test]
    fn untouched_stdin_preserves_mixed_endings() -> io::Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("mixed.txt");
        let text = "a\r\nb\nc";
        let mut doc = Document::from_stdin(text.into());
        assert_eq!(doc.original(), doc.text);
        doc.save_as(&path)?;
        assert_eq!(fs::read_to_string(path)?, text);
        Ok(())
    }

    #[test]
    fn stdin_requires_a_new_path_and_save_as_tracks_the_new_snapshot() -> io::Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("copies").join("note");
        let taken = dir.path().join("existing");
        fs::write(&taken, "untouched")?;
        let mut doc = Document::from_stdin("a\r\nb".into());
        assert_eq!(doc.path(), Path::new(""));
        assert!(doc.crlf());
        assert_eq!(doc.text, "a\nb");
        assert_eq!(doc.original(), "a\nb");
        assert!(!doc.external_change()?);
        assert!(!doc.dirty());
        assert!(doc.save().is_err());
        doc.replace("x\n");
        doc.save_as(&path)?;
        assert_eq!(doc.path(), path);
        assert_eq!(doc.original(), "x\na\nb");
        assert_eq!(fs::read(&path)?, b"x\r\na\r\nb");
        assert!(!doc.dirty());
        doc.undo();
        assert!(doc.save_as(&taken).is_err());
        assert_eq!(fs::read(&taken)?, b"untouched");
        assert_eq!(doc.path(), path);
        assert_eq!(doc.original(), "x\na\nb");
        assert!(doc.dirty());
        doc.save()?;
        assert_eq!(fs::read(&path)?, b"a\r\nb");
        assert!(!doc.external_change()?);
        Ok(())
    }

    #[test]
    fn polling_checks_content_but_never_authorizes_overwriting() -> io::Result<()> {
        use std::time::Duration;
        let dir = tempdir()?;
        let path = dir.path().join("note");
        let mut doc = Document::open(&path)?;
        assert!(!doc.external_change()?);
        fs::write(&path, "old")?;
        assert!(doc.external_change()?);
        doc = Document::open(&path)?;
        doc.replace("local");
        assert!(!doc.external_change()?);
        assert!(matches!(doc.original(), Cow::Borrowed("old")));
        let file = fs::File::options().write(true).open(&path)?;
        let modified = file.metadata()?.modified()?;
        file.set_modified(modified + Duration::from_secs(10))?;
        assert!(!doc.external_change()?);
        fs::write(&path, "new")?;
        file.set_modified(modified + Duration::from_secs(20))?;
        assert!(doc.external_change()?);
        assert!(doc.external_change()?);
        // Simulate an undetectable metadata collision: save must still compare bytes.
        doc.checked
            .set(stamp(&file.metadata()?).map(|s| (s, false)));
        assert!(doc.save().is_err());
        assert_eq!(fs::read(&path)?, b"new");
        doc.undo();
        assert!(!doc.dirty());
        assert!(doc.save().is_err());
        drop(file);
        fs::remove_file(&path)?;
        assert!(doc.external_change()?);
        Ok(())
    }

    #[test]
    fn undo_restores_directed_utf8_selection_and_branch_discards_save_point() -> io::Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("note");
        fs::write(&path, "a猫b")?;
        let mut doc = Document::open(&path)?;
        doc.cursor = 1;
        doc.anchor = 4;
        assert_eq!(doc.selection(), 1..4);
        doc.replace("🙂\nx");
        doc.save()?;
        doc.undo();
        assert_eq!(doc.text, "a猫b");
        assert_eq!((doc.cursor, doc.anchor), (1, 4));
        assert!(doc.dirty());
        doc.redo();
        assert_eq!(doc.text, "a🙂\nxb");
        assert_eq!((doc.cursor, doc.anchor), (7, 7));
        assert!(!doc.dirty());
        doc.undo();
        doc.replace("");
        doc.redo();
        assert_eq!(doc.text, "ab");
        assert!(doc.dirty());
        Ok(())
    }

    #[test]
    fn preserves_crlf_and_presence_or_absence_of_final_newline() -> io::Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("note");
        for end in ["", "\r\n"] {
            fs::write(&path, format!("a\r\nb{end}"))?;
            let mut doc = Document::open(&path)?;
            assert!(!doc.text.contains('\r'));
            doc.replace("x\n");
            doc.save()?;
            assert_eq!(fs::read_to_string(&path)?, format!("x\r\na\r\nb{end}"));
        }
        Ok(())
    }

    #[test]
    fn clean_save_leaves_mixed_endings_untouched() -> io::Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("note");
        let raw = "\u{feff}a\r\nb\nc";
        fs::write(&path, raw)?;
        let mut doc = Document::open(&path)?;
        doc.replace("x");
        doc.undo();
        doc.save()?;
        assert_eq!(fs::read_to_string(&path)?, raw);
        assert_eq!(doc.original(), "\u{feff}a\nb\nc");
        assert!(doc.save_as(&path).is_err());
        let copy = dir.path().join("copy");
        doc.save_as(&copy)?;
        assert_eq!(fs::read_to_string(&copy)?, raw);
        fs::write(path, "external")?;
        assert!(!doc.external_change()?);
        Ok(())
    }

    #[test]
    fn saves_an_unedited_new_file_by_bare_name() -> io::Result<()> {
        let temp = NamedTempFile::new_in(".")?.into_temp_path();
        let path = Path::new(temp.file_name().unwrap());
        fs::remove_file(&temp)?;
        let mut doc = Document::open(path)?;
        assert!(!doc.dirty());
        assert!(!path.exists());
        doc.save()?;
        assert_eq!(fs::read(path)?, b"");
        assert_eq!(doc.path(), path);
        assert!(!doc.external_change()?);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn saves_a_drive_relative_path_on_the_current_drive() -> io::Result<()> {
        use std::path::{Component, Prefix};
        let dir = tempfile::tempdir_in(".")?;
        let Some(Component::Prefix(prefix)) = dir.path().components().next() else {
            return Ok(());
        };
        let (Prefix::Disk(drive) | Prefix::VerbatimDisk(drive)) = prefix.kind() else {
            return Ok(()); // No drive-relative equivalent for a UNC share.
        };
        let path = PathBuf::from(format!("{}:", drive as char))
            .join(dir.path().file_name().unwrap())
            .join(r"new folder\新文件.txt");
        assert!(path.is_relative());
        let mut doc = Document::open(&path)?;
        doc.save()?;
        assert_eq!(fs::read(dir.path().join(r"new folder\新文件.txt"))?, b"");
        assert_eq!(doc.path(), path);
        Ok(())
    }

    #[test]
    fn only_first_save_creates_missing_relative_directories() -> io::Result<()> {
        let dir = tempfile::tempdir_in(".")?;
        let root = Path::new(dir.path().file_name().unwrap());
        let parent = root.join("new folder").join("子目录");
        let path = parent.join("note.txt");
        let mut doc = Document::open(&path)?;
        doc.replace("hello");
        assert!(!parent.exists());
        doc.save()?;
        assert_eq!(fs::read(&path)?, b"hello");
        assert_eq!(doc.path(), path);
        assert_eq!(doc.original(), "hello");
        assert!(!doc.dirty());
        assert!(!doc.external_change()?);

        fs::remove_file(&path)?;
        fs::remove_dir(&parent)?;
        doc.replace("!");
        assert!(doc.save().is_err());
        assert!(!parent.exists());
        assert!(doc.dirty());
        Ok(())
    }

    #[test]
    fn directory_syntax_never_creates_a_regular_file() -> io::Result<()> {
        let dir = tempdir()?;
        let mut doc = Document::from_stdin(String::new());
        for name in ["missing/.", "missing/", "missing/.."] {
            assert!(doc.save_as(&dir.path().join(name)).is_err());
            assert!(!dir.path().join("missing").exists());
        }
        Ok(())
    }

    #[test]
    fn creates_empty_file_and_refuses_external_edits_or_deletion() -> io::Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("new").join("note");
        let mut doc = Document::open(&path)?;
        assert!(!path.exists());
        doc.save()?;
        assert_eq!(fs::read(&path)?, b"");
        doc.replace("one");
        doc.save()?;
        doc.replace("!");
        fs::write(&path, "two")?;
        assert!(doc.save().is_err());
        assert_eq!(fs::read(&path)?, b"two");
        fs::remove_file(&path)?;
        assert!(doc.save().is_err());
        assert!(!path.exists());
        assert!(doc.dirty());
        assert_eq!(doc.text, "one!");
        Ok(())
    }

    #[test]
    fn never_clobbers_a_new_arrival_or_loads_invalid_utf8() -> io::Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("note");
        let mut doc = Document::open(&path)?;
        fs::write(&path, [0xff])?;
        assert!(doc.save().is_err());
        assert_eq!(fs::read(&path)?, [0xff]);
        assert!(Document::open(&path).is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn preserves_mode_and_refuses_to_break_links() -> io::Result<()> {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir = tempdir()?;
        let path = dir.path().join("note");
        let link = dir.path().join("link");
        fs::write(&path, "a")?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o750))?;
        let mut doc = Document::open(&path)?;
        doc.replace("b");
        doc.save()?;
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o750);
        symlink(&path, &link)?;
        let mut linked = Document::open(&link)?;
        linked.replace("c");
        assert!(linked.save().is_err());
        assert!(link.is_symlink());
        fs::hard_link(&path, dir.path().join("hard"))?;
        doc.replace("d");
        assert!(doc.save().is_err());
        assert_eq!(fs::read(path)?, b"ba");
        Ok(())
    }
}
