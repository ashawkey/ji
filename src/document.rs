use std::fs;
use std::io::{self, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

struct Edit {
    cursor: usize,
    anchor: usize,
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
    crlf: bool,
    history: Vec<Edit>,
    applied: usize,
    saved: Option<usize>,
}

impl Document {
    pub fn open(path: &Path) -> io::Result<Self> {
        let disk = match fs::metadata(path) {
            Ok(meta) if meta.is_file() => Some(fs::read_to_string(path)?),
            Ok(_) => return Err(io::Error::other("not a regular file")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let raw = disk.as_deref().unwrap_or_default();
        let crlf = raw
            .split_once('\n')
            .is_some_and(|(line, _)| line.ends_with('\r'));
        Ok(Self {
            text: raw.replace("\r\n", "\n"),
            cursor: 0,
            anchor: 0,
            changed_from: None,
            path: path.to_owned(),
            disk,
            crlf,
            history: Vec::new(),
            applied: 0,
            saved: Some(0),
        })
    }

    pub fn dirty(&self) -> bool {
        self.saved != Some(self.applied)
    }

    pub fn selection(&self) -> Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }

    pub fn replace(&mut self, text: &str) {
        let range = self.selection();
        if &self.text[range.clone()] == text {
            self.cursor = range.end;
            self.anchor = range.end;
            return;
        }
        self.history.truncate(self.applied);
        // A new branch can never reach a save point in the discarded redo tail.
        self.saved = self.saved.filter(|&index| index <= self.applied);
        self.history.push(Edit {
            cursor: self.cursor,
            anchor: self.anchor,
            removed: self.text[range].to_owned(),
            inserted: text.to_owned(),
        });
        self.redo();
    }

    pub fn undo(&mut self) {
        if self.applied == 0 {
            return;
        }
        self.applied -= 1;
        let edit = &self.history[self.applied];
        let start = edit.cursor.min(edit.anchor);
        self.changed_from = Some(self.changed_from.unwrap_or(start).min(start));
        self.text
            .replace_range(start..start + edit.inserted.len(), &edit.removed);
        self.cursor = edit.cursor;
        self.anchor = edit.anchor;
    }

    pub fn redo(&mut self) {
        let Some(edit) = self.history.get(self.applied) else {
            return;
        };
        let start = edit.cursor.min(edit.anchor);
        self.changed_from = Some(self.changed_from.unwrap_or(start).min(start));
        self.text
            .replace_range(start..start + edit.removed.len(), &edit.inserted);
        self.cursor = start + edit.inserted.len();
        self.anchor = self.cursor;
        self.applied += 1;
    }

    pub fn save(&mut self) -> io::Result<()> {
        if self.disk.is_some() && !self.dirty() {
            return Ok(());
        }
        let output = if self.crlf {
            self.text.replace('\n', "\r\n")
        } else {
            self.text.clone()
        };
        let mut temp = NamedTempFile::new_in(self.path.parent().unwrap_or(Path::new(".")))?;
        temp.write_all(output.as_bytes())?;
        if let Some(original) = &self.disk {
            let meta = fs::symlink_metadata(&self.path)?;
            if !meta.is_file() {
                return Err(io::Error::other("refusing to replace a link or non-file"));
            }
            #[cfg(unix)]
            if std::os::unix::fs::MetadataExt::nlink(&meta) > 1 {
                return Err(io::Error::other("refusing to replace a hard-linked file"));
            }
            temp.as_file().set_permissions(meta.permissions())?;
            temp.as_file().sync_all()?;
            if fs::read(&self.path)? != original.as_bytes() {
                return Err(io::Error::other("file changed on disk"));
            }
            temp.persist(&self.path)?;
        } else {
            temp.as_file().sync_all()?;
            temp.persist_noclobber(&self.path)?;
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
        assert_eq!(fs::read_to_string(path)?, raw);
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
