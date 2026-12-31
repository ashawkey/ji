//! Optional local cursor history. Store logical positions, never file contents.
use super::*;
use std::fs;
use unicode_segmentation::UnicodeSegmentation;

type Positions = Vec<(PathBuf, String)>;

fn read_positions(file: &Path) -> Option<(PathBuf, PathBuf, Positions)> {
    if file.as_os_str().is_empty() {
        return None;
    }
    let path = std::env::home_dir()?.join(".ji-positions.yaml");
    let file = file.canonicalize().ok()?;
    if file == path || file.to_str().is_none() {
        return None;
    }
    let positions = match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => serde_yaml_ng::from_slice(&fs::read(&path).ok()?).ok()?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
        _ => return None,
    };
    Some((file, path, positions))
}

impl Editor {
    pub fn initial_position(&mut self, explicit: Option<&str>) {
        let stored = if self.config.remember && explicit.is_none() {
            read_positions(self.doc.path()).and_then(|(file, _, list)| {
                list.into_iter().find(|(f, _)| *f == file).map(|(_, s)| s)
            })
        } else {
            None
        };
        if let Some(spec) = explicit.or(stored.as_deref()) {
            if let Some(pos) = navigation::location(&self.doc.text, 0, spec) {
                self.go_to(pos);
            } else {
                self.message = "Invalid position".into();
            }
        }
    }
    pub fn remember_position(&self) {
        if !self.config.remember {
            return;
        }
        let Some((file, path, mut list)) = read_positions(self.doc.path()) else {
            return;
        };
        let row = self.layout.rows[self.layout.row_at(self.doc.cursor)].number;
        let start = line(&self.doc.text, self.doc.cursor).start;
        let col = self.doc.text[start..self.doc.cursor]
            .graphemes(true)
            .count()
            + 1;
        list.retain(|(p, _)| *p != file);
        list.insert(0, (file, format!("{row}:{col}")));
        list.truncate(100);
        if let Ok(mut tmp) = tempfile::NamedTempFile::new_in(path.parent().unwrap()) {
            if serde_yaml_ng::to_writer(&mut tmp, &list).is_ok() {
                let _ = tmp.persist(path);
            }
        }
    }
}
