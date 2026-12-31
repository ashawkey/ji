use crate::syntax::{cycle_language, valid_language};
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub const SETTINGS: &[&str] = &[
    "theme",
    "numbers",
    "wrap",
    "guides",
    "whitespace",
    "highlight",
    "language",
    "tabsize",
    "indent",
    "autoindent",
    "pairs",
    "completion",
    "status",
    "scroll",
    "remember",
];
const THEMES: &[&str] = &[
    "dark",
    "light",
    "nord",
    "dracula",
    "gruvbox",
    "solarized",
    "monochrome",
];
const NUMBERS: &[&str] = &["on", "off", "relative"];
const INDENTS: &[&str] = &["auto", "tab", "1", "2", "3", "4", "5", "6", "7", "8"];
const MAX_TABSIZE: usize = 16;
const MAX_SCROLL: usize = 100;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub theme: String,
    #[serde(deserialize_with = "numbers")]
    pub numbers: String,
    pub wrap: bool,
    pub guides: bool,
    pub whitespace: bool,
    pub highlight: bool,
    pub language: String,
    pub tabsize: usize,
    // serde_yaml_ng reads integer scalars as strings here too.
    pub indent: String,
    pub autoindent: bool,
    pub pairs: bool,
    pub completion: bool,
    pub status: bool,
    pub scroll: usize,
    pub remember: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            numbers: "on".into(),
            wrap: true,
            guides: true,
            whitespace: false,
            highlight: true,
            language: "auto".into(),
            tabsize: 4,
            indent: "auto".into(),
            autoindent: true,
            pairs: false,
            completion: true,
            status: true,
            scroll: 3,
            remember: false,
        }
    }
}

fn on_off(value: bool) -> &'static str {
    if value {
        "on"
    } else {
        "off"
    }
}

fn numbers<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    use serde_yaml_ng::Value;
    match Value::deserialize(d)? {
        Value::Bool(value) => Ok(on_off(value).into()),
        Value::String(value) => Ok(value),
        _ => Err(serde::de::Error::custom("expected on, off or relative")),
    }
}

fn config_path() -> Result<PathBuf, String> {
    std::env::home_dir()
        .filter(|home| home.is_absolute())
        .map(|home| home.join(".ji.yaml"))
        .ok_or_else(|| "Cannot locate home directory".into())
}

fn next(current: &str, choices: &[&str], forward: bool) -> String {
    let index = choices.iter().position(|&v| v == current).unwrap_or(0);
    choices[step(index + 1, choices.len(), forward) - 1].into()
}

fn step(value: usize, max: usize, forward: bool) -> usize {
    if forward {
        value % max + 1
    } else if value <= 1 {
        max
    } else {
        value - 1
    }
}

impl Config {
    fn validate(&self) -> Result<(), String> {
        for (name, value, choices) in [
            ("theme", &self.theme, THEMES),
            ("numbers", &self.numbers, NUMBERS),
            ("indent", &self.indent, INDENTS),
        ] {
            if !choices.contains(&value.as_str()) {
                return Err(format!("{name}: expected {}", choices.join("/")));
            }
        }
        if !valid_language(&self.language) {
            return Err(format!("Unknown language: {:?}", self.language));
        }
        if !(1..=MAX_TABSIZE).contains(&self.tabsize) {
            return Err(format!("tabsize: expected 1..{MAX_TABSIZE}"));
        }
        if !(1..=MAX_SCROLL).contains(&self.scroll) {
            return Err(format!("scroll: expected 1..{MAX_SCROLL}"));
        }
        Ok(())
    }

    pub fn load() -> Result<(Self, Option<String>), String> {
        Self::read(&config_path()?).map_err(|e| e.to_string())
    }

    fn read(path: &Path) -> io::Result<(Self, Option<String>)> {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((Self::default(), None)),
            Err(e) => return Err(e),
        };
        if !meta.is_file() {
            return Err(io::Error::other("~/.ji.yaml is a link or non-file"));
        }
        let text = fs::read_to_string(path)?;
        let config: Self = serde_yaml_ng::from_str(&text).map_err(io::Error::other)?;
        config.validate().map_err(io::Error::other)?;
        Ok((config, Some(text)))
    }

    pub fn save(&self, snapshot: &mut Option<String>) -> Result<(), String> {
        self.write_config(&config_path()?, snapshot)
            .map_err(|e| e.to_string())
    }

    #[cfg(test)]
    fn save_to(&self, path: &Path) -> io::Result<()> {
        self.write_config(path, &mut Self::read(path)?.1)
    }

    fn write_config(&self, path: &Path, snapshot: &mut Option<String>) -> io::Result<()> {
        self.validate().map_err(io::Error::other)?;
        // Even when startup fell back to defaults, never replace an unreadable,
        // invalid or newer-format config. Only an explicit save creates a file.
        let (_, original) = Self::read(path)?;
        if original != *snapshot {
            return Err(io::Error::other("config changed on disk; reopen ji"));
        }
        let yaml = serde_yaml_ng::to_string(self).map_err(io::Error::other)?;
        let mut temp = NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        temp.write_all(yaml.as_bytes())?;
        temp.as_file().sync_all()?;
        if let Some(original) = original {
            let meta = fs::symlink_metadata(path)?;
            if !meta.is_file() || meta.permissions().readonly() {
                return Err(io::Error::other(
                    "refusing to replace a link, non-file or read-only config",
                ));
            }
            #[cfg(unix)]
            if std::os::unix::fs::MetadataExt::nlink(&meta) > 1 {
                return Err(io::Error::other("refusing to replace a hard-linked config"));
            }
            if fs::read(path)? != original.as_bytes() {
                return Err(io::Error::other("config changed on disk"));
            }
            temp.persist(path)?;
        } else {
            temp.persist_noclobber(path)?;
        }
        *snapshot = Some(yaml);
        Ok(())
    }

    pub fn set(&mut self, name: &str, value: &str) -> Result<(), String> {
        let value = value.trim();
        let boolean = |current: bool| match value {
            "" => Ok(!current),
            "on" | "true" => Ok(true),
            "off" | "false" => Ok(false),
            _ => Err(format!("{name}: expected on/off")),
        };
        let mut cfg = self.clone();
        match name {
            // Bare commands retain the original two-way toggles. The panel cycles all choices.
            "theme" if value.is_empty() => {
                cfg.theme = if self.theme == "light" {
                    "dark"
                } else {
                    "light"
                }
                .into()
            }
            "numbers" if value.is_empty() => cfg.numbers = on_off(self.numbers == "off").into(),
            "theme" => cfg.theme = value.into(),
            "numbers" => cfg.numbers = value.into(),
            "wrap" => cfg.wrap = boolean(self.wrap)?,
            "guides" => cfg.guides = boolean(self.guides)?,
            "whitespace" => cfg.whitespace = boolean(self.whitespace)?,
            "highlight" => cfg.highlight = boolean(self.highlight)?,
            "language" => cfg.language = value.into(),
            "tabsize" => {
                cfg.tabsize = value
                    .parse()
                    .map_err(|_| format!("tabsize: expected 1..{MAX_TABSIZE}"))?
            }
            "indent" => cfg.indent = value.into(),
            "autoindent" => cfg.autoindent = boolean(self.autoindent)?,
            "pairs" => cfg.pairs = boolean(self.pairs)?,
            "completion" => cfg.completion = boolean(self.completion)?,
            "status" => cfg.status = boolean(self.status)?,
            "scroll" => {
                cfg.scroll = value
                    .parse()
                    .map_err(|_| format!("scroll: expected 1..{MAX_SCROLL}"))?
            }
            "remember" => cfg.remember = boolean(self.remember)?,
            _ => return Err(format!("Unknown setting: {name:?}")),
        }
        cfg.validate()?;
        *self = cfg;
        Ok(())
    }

    pub fn value(&self, name: &str) -> String {
        match name {
            "theme" => &self.theme,
            "numbers" => &self.numbers,
            "wrap" => on_off(self.wrap),
            "guides" => on_off(self.guides),
            "whitespace" => on_off(self.whitespace),
            "highlight" => on_off(self.highlight),
            "language" => &self.language,
            "tabsize" => return self.tabsize.to_string(),
            "indent" => &self.indent,
            "autoindent" => on_off(self.autoindent),
            "pairs" => on_off(self.pairs),
            "completion" => on_off(self.completion),
            "status" => on_off(self.status),
            "scroll" => return self.scroll.to_string(),
            "remember" => on_off(self.remember),
            _ => "",
        }
        .into()
    }

    pub fn cycle(&mut self, name: &str, forward: bool) {
        match name {
            "theme" => self.theme = next(&self.theme, THEMES, forward),
            "numbers" => self.numbers = next(&self.numbers, NUMBERS, forward),
            "indent" => self.indent = next(&self.indent, INDENTS, forward),
            "tabsize" => self.tabsize = step(self.tabsize, MAX_TABSIZE, forward),
            "scroll" => self.scroll = step(self.scroll, MAX_SCROLL, forward),
            "language" => self.language = cycle_language(&self.language, forward).into(),
            _ => {
                let _ = self.set(name, "");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn other_sessions_cannot_overwrite_a_changed_config() -> io::Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join(".ji.yaml");
        let (mut a, mut first) = Config::read(&path)?;
        let (b, mut second) = Config::read(&path)?;
        a.set("theme", "nord").unwrap();
        a.write_config(&path, &mut first)?;
        assert!(b.write_config(&path, &mut second).is_err());
        let (_, mut stale) = Config::read(&path)?;
        a.set("theme", "light").unwrap();
        a.write_config(&path, &mut first)?;
        assert!(b.write_config(&path, &mut stale).is_err());
        assert_eq!(Config::read(&path)?.0, a);
        Ok(())
    }

    #[test]
    fn missing_file_is_not_created_and_partial_config_round_trips() -> io::Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join(".ji.yaml");
        let (defaults, _) = Config::read(&path)?;
        assert_eq!(defaults, Config::default());
        assert!(!defaults.pairs && !defaults.remember);
        assert!(defaults.completion);
        assert!(!path.exists());
        defaults.save_to(&path)?;
        assert_eq!(Config::read(&path)?.0, defaults);
        fs::write(&path, "completion: false\n")?;
        let (cfg, _) = Config::read(&path)?;
        assert!(!cfg.completion);
        cfg.save_to(&path)?;
        assert_eq!(Config::read(&path)?.0, cfg);
        for (value, mode) in [("true", "on"), ("false", "off"), ("relative", "relative")] {
            fs::write(
                &path,
                format!("numbers: {value}\nindent: 2\nwrap: false\nlanguage: Rust\n"),
            )?;
            let (cfg, _) = Config::read(&path)?;
            assert_eq!(
                cfg,
                Config {
                    numbers: mode.into(),
                    indent: "2".into(),
                    wrap: false,
                    language: "Rust".into(),
                    ..Config::default()
                }
            );
            cfg.save_to(&path)?;
            assert_eq!(Config::read(&path)?.0, cfg);
        }
        Ok(())
    }

    #[test]
    fn invalid_files_and_invalid_in_memory_values_never_clobber_disk() -> io::Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join(".ji.yaml");
        for yaml in [
            "future: true",
            "theme: unknown",
            "theme: light\ntheme: dark",
            "numbers: 1",
            "numbers: ''",
            "pairs: maybe",
            "completion: maybe",
            "wrap: null",
            "language: no-such-grammar",
            "indent: 0",
            "indent: 9",
            "tabsize: 0",
            "scroll: -1",
            "scroll: 99999",
            "theme: [",
            "[]",
        ] {
            fs::write(&path, yaml)?;
            assert!(Config::read(&path).is_err(), "{yaml}");
            assert!(Config::default().save_to(&path).is_err(), "{yaml}");
            assert_eq!(fs::read_to_string(&path)?, yaml);
        }
        fs::write(&path, "theme: light")?;
        let invalid = Config {
            tabsize: 0,
            ..Config::default()
        };
        assert!(invalid.save_to(&path).is_err());
        assert_eq!(fs::read_to_string(&path)?, "theme: light");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn saves_privately_without_following_or_breaking_links() -> io::Result<()> {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir = tempdir()?;
        let path = dir.path().join(".ji.yaml");
        let link = dir.path().join("link");
        let cfg = Config::default();
        symlink(&path, &link)?;
        assert!(cfg.save_to(&link).is_err());
        assert!(!path.exists());
        cfg.save_to(&path)?;
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o077, 0);
        assert!(cfg.save_to(&link).is_err());
        assert!(link.is_symlink());
        fs::hard_link(&path, dir.path().join("hard"))?;
        assert!(cfg.save_to(&path).is_err());
        assert!(cfg.save_to(dir.path()).is_err());
        Ok(())
    }

    #[test]
    fn commands_toggle_and_invalid_edits_are_transactional() {
        let mut cfg = Config::default();
        for (name, value) in [
            ("theme", "light"),
            ("numbers", "off"),
            ("wrap", "off"),
            ("pairs", "on"),
            ("completion", "off"),
        ] {
            cfg.set(name, "").unwrap();
            assert_eq!(cfg.value(name), value);
            cfg.set(name, "").unwrap();
            assert_eq!(cfg, Config::default());
        }
        for (name, value) in [
            ("unknown", "on"),
            ("theme", "bad"),
            ("numbers", "bad"),
            ("wrap", "maybe"),
            ("completion", "maybe"),
            ("tabsize", "0"),
            ("scroll", ""),
            ("indent", "9"),
            ("language", "not-a-grammar"),
        ] {
            assert!(cfg.set(name, value).is_err());
            assert_eq!(cfg, Config::default());
        }
    }

    #[test]
    fn all_panel_choices_cycle_both_ways_and_match_commands() {
        let mut cfg = Config::default();
        assert_eq!(SETTINGS.len(), 15);
        for &name in SETTINGS {
            let start = cfg.value(name);
            assert!(!start.is_empty());
            for forward in [true, false] {
                cfg.cycle(name, forward);
                let changed = cfg.value(name);
                assert_ne!(changed, start, "{name}");
                let mut other = Config::default();
                other.set(name, &changed).unwrap();
                assert_eq!(other, cfg);
                cfg.cycle(name, !forward);
                assert_eq!(cfg, Config::default(), "{name}");
            }
        }
    }
}
