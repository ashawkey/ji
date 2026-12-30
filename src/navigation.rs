use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use regex::Regex;
use std::fs;
use std::path::{is_separator, Path, PathBuf, MAIN_SEPARATOR};
use std::sync::LazyLock;
use unicode_segmentation::UnicodeSegmentation;

fn number(s: &str) -> Option<usize> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // A decimal too large for usize is still a valid out-of-range location.
    Some(s.parse().unwrap_or(usize::MAX))
}

/// Resolve a command (with or without its leading colon) to a byte offset.
/// Percentages interpolate between the first and last logical line starts.
pub fn location(text: &str, cursor: usize, spec: &str) -> Option<usize> {
    let spec = spec.trim();
    let spec = spec.strip_prefix(':').unwrap_or(spec);
    let (row, col) = if let Some(n) = spec.strip_prefix(['+', '-']) {
        let delta = number(n)?;
        let current = text.as_bytes()[..cursor.min(text.len())]
            .iter()
            .filter(|&&b| b == b'\n')
            .count();
        let row = if spec.starts_with('+') {
            current.saturating_add(delta)
        } else {
            current.saturating_sub(delta)
        };
        (row, 0)
    } else if let Some(n) = spec.strip_suffix('%') {
        let percent = number(n)?.min(100);
        let last = text.matches('\n').count();
        ((last as u128 * percent as u128 / 100) as usize, 0)
    } else {
        let (line, column) = spec.split_once(':').unwrap_or((spec, "1"));
        (
            number(line)?.saturating_sub(1),
            number(column)?.saturating_sub(1),
        )
    };
    let start = text
        .match_indices('\n')
        .take(row)
        .last()
        .map_or(0, |(i, _)| i + 1);
    if col == 0 {
        return Some(start);
    }
    let rest = &text[start..];
    let line = rest
        .split_once('\n')
        .map_or(rest, |(line, _)| line.strip_suffix('\r').unwrap_or(line));
    Some(
        start
            + line
                .grapheme_indices(true)
                .nth(col)
                .map_or(line.len(), |(i, _)| i),
    )
}

/// Parse only trailing ASCII fields; the path itself need not be UTF-8.
pub fn split_path(path: &Path) -> (PathBuf, Option<String>) {
    fn suffix(bytes: &[u8]) -> Option<usize> {
        let i = bytes.iter().rposition(|&b| b == b':')?;
        let digits = &bytes[i + 1..];
        (!digits.is_empty() && digits.iter().all(u8::is_ascii_digit)).then_some(i)
    }

    let unchanged = || (path.to_owned(), None);
    let bytes = path.as_os_str().as_encoded_bytes();
    let Some(last) = suffix(bytes) else {
        return unchanged();
    };
    let end = suffix(&bytes[..last]).unwrap_or(last);
    if end == 0
        || is_separator(bytes[end - 1] as char)
        || bytes[end - 1] == b':'
        || fs::symlink_metadata(path).is_ok()
    {
        return unchanged();
    }
    #[cfg(windows)]
    if end == 1 && bytes[0].is_ascii_alphabetic() {
        return unchanged(); // A drive-relative path, e.g. C:123.
    }
    #[cfg(unix)]
    let base = {
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(std::ffi::OsStr::from_bytes(&bytes[..end]))
    };
    #[cfg(not(unix))]
    let base = match std::str::from_utf8(&bytes[..end]) {
        Ok(s) => PathBuf::from(s),
        Err(_) => return unchanged(),
    };
    (
        base,
        Some(String::from_utf8(bytes[end + 1..].to_vec()).unwrap()),
    )
}

pub fn expand(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = std::env::home_dir() {
            return home.join(rest.trim_start_matches(is_separator));
        }
    }
    PathBuf::from(path)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    File(PathBuf),
    Position(usize),
}

enum Source {
    Symbols,
    Files(PathBuf),
    Recent,
}

struct Entry {
    name: String,
    item: Item,
}

enum Item {
    Symbol { line: usize, start: usize },
    Directory(PathBuf),
    File(PathBuf),
}

impl Entry {
    fn path(name: &std::ffi::OsStr, path: PathBuf, directory: bool) -> Self {
        Self {
            name: name.to_string_lossy().into_owned(),
            item: if directory {
                Item::Directory(path)
            } else {
                Item::File(path)
            },
        }
    }

    fn is_dir(&self) -> bool {
        matches!(self.item, Item::Directory(_))
    }
}

// Match declarations, not arbitrary occurrences or calls. This is an outline,
// not a language parser; keep scanning independent of syntax highlighting.
fn symbol(line: &str) -> Option<&str> {
    static DECL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?x)^
        (?:(?:pub(?:\([^)]*\))?|export|default|declare|abstract|async|unsafe|static|public|private|protected|const)\s+)*
        (?:
            (?:def|class|fn|struct|enum|trait|mod|type|interface|namespace|function\s*\*?|func(?:\s+\([^)]*\))?)\s+
          | impl(?:<[^>]+>)?\s+
          | (?:const|let|var)\s+
        )
        ([\w$]+)").unwrap()
    });
    let line = line.trim();
    let heading = line.trim_start_matches('#');
    if (1..=6).contains(&(line.len() - heading.len())) && heading.starts_with(char::is_whitespace) {
        return Some(heading.trim_start());
    }
    // Ignore ordinary Rust/JS locals, but retain assigned JS functions.
    if (line.starts_with("let ") || line.starts_with("var "))
        && !line.contains("=>")
        && !line.contains("function")
    {
        return None;
    }
    Some(DECL.captures(line)?.get(1)?.as_str())
}

pub struct Picker {
    source: Source,
    entries: Vec<Entry>,
    query: String,
    matches: Vec<usize>,
    selected: usize,
}

impl Picker {
    fn new(source: Source, entries: Vec<Entry>) -> Self {
        Self {
            source,
            matches: (0..entries.len()).collect(),
            entries,
            query: String::new(),
            selected: 0,
        }
    }

    pub fn symbols(text: &str, query: &str) -> Self {
        let mut entries = Vec::new();
        let mut start = 0;
        for (i, line) in text.split_inclusive('\n').enumerate() {
            if let Some(name) = symbol(line) {
                entries.push(Entry {
                    name: name.into(),
                    item: Item::Symbol { line: i + 1, start },
                });
            }
            start += line.len();
        }
        let mut picker = Self::new(Source::Symbols, entries);
        if !query.is_empty() {
            picker.paste(query);
        }
        picker
    }

    pub fn files(dir: &Path) -> Self {
        let mut entries = Vec::new();
        if let Ok(items) = fs::read_dir(dir) {
            for item in items.flatten() {
                let path = item.path();
                let Ok(kind) = item.file_type() else { continue };
                let kind = if kind.is_symlink() {
                    let Ok(meta) = path.metadata() else { continue };
                    meta.file_type()
                } else {
                    kind
                };
                if kind.is_dir() || kind.is_file() {
                    entries.push(Entry::path(&item.file_name(), path, kind.is_dir()));
                }
            }
        }
        entries.sort_by(|a, b| {
            b.is_dir()
                .cmp(&a.is_dir())
                .then_with(|| a.name.cmp(&b.name))
        });
        Self::new(Source::Files(dir.to_owned()), entries)
    }

    pub fn recent(paths: &[PathBuf]) -> Self {
        let entries = paths
            .iter()
            .map(|path| Entry::path(path.as_os_str(), path.clone(), path.is_dir()))
            .collect();
        Self::new(Source::Recent, entries)
    }

    fn filter(&mut self) {
        let query = self.query.to_lowercase();
        self.matches.clear();
        let mut exact = None;
        for (i, entry) in self.entries.iter().enumerate() {
            if query.is_empty() || entry.name.to_lowercase().contains(&query) {
                if entry.name == self.query {
                    exact.get_or_insert(self.matches.len());
                }
                self.matches.push(i);
            }
        }
        self.selected = exact.unwrap_or(0);
    }

    pub fn paste(&mut self, text: &str) {
        let first = text.split(['\r', '\n']).next().unwrap_or_default();
        self.query.extend(first.chars().filter(|c| !c.is_control()));
        if let Source::Files(dir) = &self.source {
            if let Some(i) = self.query.rfind(is_separator) {
                let (prefix, name) = self.query.split_at(i + 1);
                let path = dir.join(expand(prefix));
                if path.is_dir() {
                    let name = name.to_owned();
                    *self = Self::files(&path);
                    self.query = name;
                }
            }
        }
        self.filter();
    }

    pub fn key(&mut self, key: KeyEvent) -> Option<Target> {
        use KeyCode::*;
        if key.kind == KeyEventKind::Release
            || key.code == Enter && key.kind == KeyEventKind::Repeat
        {
            return None;
        }
        let len = self.matches.len();
        match key.code {
            Up if len > 0 => self.selected = (self.selected + len - 1) % len,
            Down if len > 0 => self.selected = (self.selected + 1) % len,
            Home => self.selected = 0,
            End => self.selected = len.saturating_sub(1),
            Backspace if !self.query.is_empty() => {
                let (i, _) = self.query.grapheme_indices(true).next_back()?;
                self.query.truncate(i);
                self.filter();
            }
            Left | Backspace => {
                if let Source::Files(dir) = &self.source {
                    // Go back through the listed path, not the target of a symlink.
                    let path = std::path::absolute(dir).ok()?;
                    let parent = if path.ends_with("..") {
                        path.canonicalize().ok()?.parent()?.to_owned()
                    } else {
                        path.parent()?.to_owned()
                    };
                    *self = Self::files(&parent);
                }
            }
            Enter | Tab | Right => {
                let index = *self.matches.get(self.selected)?;
                let entry = &self.entries[index];
                match &entry.item {
                    Item::Directory(path) => *self = Self::files(path),
                    Item::File(path) if key.code == Enter => {
                        return Some(Target::File(path.clone()))
                    }
                    Item::Symbol { start, .. } if key.code == Enter => {
                        return Some(Target::Position(*start))
                    }
                    _ if key.code == Tab => {
                        self.query.clone_from(&entry.name);
                        self.filter();
                        // Lossy labels can collide. Keep the actual selected path.
                        self.selected = self.matches.iter().position(|&i| i == index)?;
                    }
                    _ => {}
                }
            }
            Char(c) if (key.modifiers - KeyModifiers::SHIFT).is_empty() && !c.is_control() => {
                self.paste(c.encode_utf8(&mut [0; 4]));
            }
            _ => {}
        }
        None
    }

    pub fn rows(&self, count: usize) -> Vec<(String, bool)> {
        let start = (self.selected + 1).saturating_sub(count);
        self.matches
            .iter()
            .enumerate()
            .skip(start)
            .take(count)
            .map(|(i, &index)| {
                let entry = &self.entries[index];
                let label = match entry.item {
                    Item::Symbol { line, .. } => format!("{line}  {}", entry.name),
                    Item::Directory(_) => format!("{}{MAIN_SEPARATOR}", entry.name),
                    Item::File(_) => entry.name.clone(),
                };
                (label.replace(char::is_control, "�"), i == self.selected)
            })
            .collect()
    }

    pub fn prompt(&self) -> String {
        let prefix = match &self.source {
            Source::Symbols => "Symbols: @".to_owned(),
            Source::Recent => "Recent: ".to_owned(),
            Source::Files(dir) => format!("Open: {}", dir.join("").display()),
        };
        format!("{prefix}{}", self.query).replace(char::is_control, "�")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;
    use KeyCode::*;

    #[test]
    fn locations_use_graphemes_and_clamp_at_logical_boundaries() {
        let text = "猫\r\ne\u{301}👩‍💻\tZ\n";
        let second = "猫\r\n".len();
        assert_eq!(location(text, 0, ":2"), Some(second));
        assert_eq!(location(text, 0, "0:0"), Some(0));
        assert_eq!(location(text, 0, "1:99"), Some("猫".len()));
        assert_eq!(location(text, 0, " 2:2 "), text.find('👩'));
        assert_eq!(location(text, 0, ":2:3"), text.find('\t'));
        assert_eq!(location(text, 0, "2:4"), text.find('Z'));
        assert_eq!(location(text, 0, "2:99"), text.rfind('\n'));
        assert_eq!(
            location(text, 0, "9999999999999999999999999"),
            Some(text.len())
        );
        assert_eq!(location("", 42, "1:3"), Some(0));
    }

    #[test]
    fn relative_and_percent_target_line_starts() {
        let text = "猫\na\nlong line\n\nx";
        assert_eq!(location(text, 1, "+1"), text.find('a'));
        assert_eq!(location(text, 8, "+0"), text.find('l'));
        assert_eq!(location(text, 8, "-1"), text.find('a'));
        assert_eq!(location(text, usize::MAX, "-99"), Some(0));
        assert_eq!(
            location(text, 8, "+99999999999999999999999"),
            text.find('x')
        );
        assert_eq!(location(text, 8, "0%"), Some(0));
        assert_eq!(location(text, 8, ":50%"), text.find('l'));
        assert_eq!(location(text, 8, "101%"), text.find('x'));
        assert_eq!(location("x\n", 0, "100%"), Some(2));
        for spec in [
            "", ":", "::3", "1:", "1:2:3", "1:+2", "-", "+", "++1", "-1:2", "5x", "1 2", "%",
            "-1%", "2.3%",
        ] {
            assert_eq!(location(text, 0, spec), None, "{spec}");
        }
    }

    #[test]
    fn paths_only_split_numeric_suffixes_and_preserve_spaces() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("my file");
        for spec in ["32", "2:04"] {
            let arg = dir.path().join(format!("my file:{spec}"));
            assert_eq!(split_path(&arg), (path.clone(), Some(spec.into())));
        }
        assert_eq!(split_path(Path::new(":2:3")), (PathBuf::from(":2:3"), None));
        for name in [
            "my file:",
            "my file:1:",
            "my file::3",
            "my file:23x",
            "my file:+2",
            ":2",
        ] {
            let arg = dir.path().join(name);
            assert_eq!(split_path(&arg), (arg, None));
        }
        #[cfg(unix)]
        {
            let literal = dir.path().join("my file:1:2");
            fs::write(&literal, "").unwrap();
            assert_eq!(split_path(&literal), (literal, None));
        }
        assert_eq!(expand("~user/a"), Path::new("~user/a"));
        if let Some(home) = std::env::home_dir() {
            assert_eq!(expand("~/my file"), home.join("my file"));
        }
    }

    #[test]
    fn symbols_filter_names_and_jump_to_original_line_offsets() {
        let text = "## 章节\r\nclass Example:\n  async def 读取(self):\n    pass\npub(crate) async fn load() {}\nstruct State;\nimpl State {}\nexport default function run() {}\nexport const save = () => 0;\ninterface Options {}\n// fn ignored\nrun()";
        let names = [
            "章节", "Example", "读取", "load", "State", "State", "run", "save", "Options",
        ];
        let rows = Picker::symbols(text, "").rows(20);
        assert_eq!(rows.len(), names.len());
        for ((label, _), name) in rows.iter().zip(names) {
            assert!(label.ends_with(name), "{label}");
        }
        let mut p = Picker::symbols(text, "读");
        assert!(p.prompt().ends_with("@读"));
        assert_eq!(p.key(Char('取').into()), None);
        assert_eq!(
            p.key(Enter.into()),
            text.find("  async").map(Target::Position)
        );
        let mut p = Picker::symbols(text, "STATE");
        assert_eq!(p.key(Down.into()), None);
        assert_eq!(p.key(Enter.into()), text.find("impl").map(Target::Position));
    }

    #[test]
    fn filtering_and_completion_never_dispatch_a_target() {
        let paths = ["z.txt", "a b.txt", "a c.txt"].map(PathBuf::from);
        let mut p = Picker::recent(&paths);
        assert!(p.rows(0).is_empty());
        assert_eq!(p.rows(1), [("z.txt".to_owned(), true)]);
        assert_eq!(p.key(Up.into()), None);
        assert_eq!(p.rows(1), [("a c.txt".to_owned(), true)]);
        p.paste("A 👩‍💻\nignored");
        assert!(p.prompt().ends_with("A 👩‍💻"));
        assert!(p.rows(10).is_empty());
        assert_eq!(p.key(Enter.into()), None);
        assert_eq!(p.key(Backspace.into()), None);
        assert_eq!(p.rows(10).len(), 2);
        assert_eq!(p.key(Tab.into()), None);
        assert!(p.prompt().ends_with("a b.txt"));
        assert_eq!(
            p.key(KeyEvent::new_with_kind(
                Enter,
                KeyModifiers::NONE,
                KeyEventKind::Release
            )),
            None
        );
        assert_eq!(p.key(Enter.into()), Some(Target::File(paths[1].clone())));
    }

    #[test]
    fn browse_and_complete_paths_with_spaces() {
        let dir = tempdir().unwrap();
        let sub = dir.path().join("sub dir");
        fs::create_dir(&sub).unwrap();
        fs::write(dir.path().join("a"), "").unwrap();
        let file = sub.join("two words.txt");
        fs::write(&file, "").unwrap();
        let mut p = Picker::files(dir.path());
        assert!(p.rows(1)[0].0.starts_with("sub dir"));
        assert_eq!(p.key(Enter.into()), None);
        assert_eq!(p.rows(1), [("two words.txt".to_owned(), true)]);
        assert_eq!(p.key(Left.into()), None);
        assert_eq!(p.rows(2).len(), 2);
        let mut p = Picker::files(dir.path());
        p.paste("sub d");
        assert_eq!(p.key(Tab.into()), None);
        assert!(p.prompt().ends_with(MAIN_SEPARATOR));
        p.paste("two w");
        assert_eq!(p.key(Tab.into()), None);
        assert!(p.prompt().ends_with("two words.txt"));
        assert_eq!(p.key(Enter.into()), Some(Target::File(file.clone())));
        let mut p = Picker::files(dir.path());
        p.paste("sub dir/two words.txt");
        assert_eq!(p.key(Enter.into()), Some(Target::File(file)));
    }

    #[cfg(unix)]
    #[test]
    fn paths_with_colliding_lossy_labels_keep_their_original_bytes() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempdir().unwrap();
        let paths = [b"x \xff\x1b", b"x \xfe\x1b"]
            .map(|name| dir.path().join(std::ffi::OsStr::from_bytes(name)));
        for path in &paths {
            let mut arg = path.as_os_str().to_owned();
            arg.push(":4:2");
            assert_eq!(
                split_path(Path::new(&arg)),
                (path.clone(), Some("4:2".into()))
            );
        }
        // APFS rejects non-UTF-8 filenames. Construct the same entries as a
        // directory listing without requiring the host to store these names.
        let entries = paths
            .iter()
            .map(|path| Entry::path(path.file_name().unwrap(), path.clone(), false))
            .collect();
        let files = Picker::new(Source::Files(dir.path().to_owned()), entries);
        for mut p in [files, Picker::recent(&paths)] {
            let rows = p.rows(2);
            assert_eq!(rows[0].0, rows[1].0);
            assert!(!rows[0].0.contains('\x1b'));
            let first = p.key(Enter.into()).unwrap();
            assert_eq!(p.key(Down.into()), None);
            assert_eq!(p.key(Tab.into()), None);
            assert!(!p.prompt().contains('\x1b'));
            let second = p.key(Enter.into()).unwrap();
            assert_ne!(first, second);
            for path in &paths {
                let target = Target::File(path.clone());
                assert!(first == target || second == target);
            }
        }
    }
}
