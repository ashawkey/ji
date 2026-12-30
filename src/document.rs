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

struct Edit {
    start: usize,
    before: (usize, usize),
    after: (usize, usize),
    removed: String,
    inserted: String,
}

pub struct Document {
    pub text: String,
    pub cursor: usize,
    pub anchor: usize,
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

    pub fn replace(&mut self, text: &str) {
        let range = self.selection();
        let end = range.start + text.len();
        self.change(range, text, end, end);
    }

    /// `anchor` and `cursor` are absolute UTF-8 byte offsets after replacement.
    pub fn change(&mut self, range: Range<usize>, replacement: &str, anchor: usize, cursor: usize) {
        if &self.text[range.clone()] == replacement {
            (self.anchor, self.cursor) = (anchor, cursor);
            return;
        }
        self.history.truncate(self.applied);
        // A new branch can never reach a save point in the discarded redo tail.
        self.saved = self.saved.filter(|&index| index <= self.applied);
        self.history.push(Edit {
            start: range.start,
            before: (self.anchor, self.cursor),
            after: (anchor, cursor),
            removed: self.text[range].to_owned(),
            inserted: replacement.to_owned(),
        });
        self.redo();
    }

    pub fn undo(&mut self) {
        if self.applied == 0 {
            return;
        }
        self.applied -= 1;
        let edit = &self.history[self.applied];
        let start = edit.start;
        self.changed_from = Some(self.changed_from.unwrap_or(start).min(start));
        self.text
            .replace_range(start..start + edit.inserted.len(), &edit.removed);
        (self.anchor, self.cursor) = edit.before;
    }

    pub fn redo(&mut self) {
        let Some(edit) = self.history.get(self.applied) else {
            return;
        };
        let start = edit.start;
        self.changed_from = Some(self.changed_from.unwrap_or(start).min(start));
        self.text
            .replace_range(start..start + edit.removed.len(), &edit.inserted);
        (self.anchor, self.cursor) = edit.after;
        self.applied += 1;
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
        let output = if let Some(raw) = self.disk.as_ref().filter(|_| !self.dirty()) {
            raw.clone()
        } else if self.crlf {
            self.text.replace('\n', "\r\n")
        } else {
            self.text.clone()
        };
        let mut temp = NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        temp.write_all(output.as_bytes())?;
        let file = if let (Some(original), None) = (&self.disk, new_path) {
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
        let path = dir.path().join("note");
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
    fn creates_empty_file_and_refuses_external_edits_or_deletion() -> io::Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("note");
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
