# ji

**A single-file text editor for your terminal, locally or over SSH.**

Run `ji palette.py` in the shell you're already using. Start typing, drag to select text,
and press `Ctrl+S` to save. Press `Ctrl+P` for commands or `Ctrl+C` to quit.

**[Website](https://ashawkey.github.io/ji/) · [Releases](https://github.com/ashawkey/ji/releases/latest) · [中文手册](docs/guide.zh-CN.md) · [Design](DESIGN.md)**

![ji editing palette.py with Python syntax highlighting in the dark theme](site/assets/editor.webp)

- **Edit code** with built-in syntax highlighting, automatic indentation, optional bracket pairing
  and regex find and replace.
- **Navigate** by line, symbol or Markdown heading. Browse directories and reopen recent files
  from the current session.
- **Review changes** since your last save or compare against Git `HEAD`. If the file changes
  on disk, ji refuses to overwrite it.
- **Copy over SSH** without a clipboard utility on the server. Selections preserve tabs and
  lines outside the viewport, without line numbers or soft wraps.

## Install or upgrade

For SSH, run the installer **on the remote machine**. Both installers verify the binary against
`SHA256SUMS`. No Rust or administrator access required. Run the same command again to upgrade.

**Linux / macOS** (x86_64 and ARM64, Bash or Zsh)

```sh
(set -o pipefail; curl -fsSL https://github.com/ashawkey/ji/releases/latest/download/install.sh | sh)
```

If `ji` isn't on your `PATH`, run `~/.local/bin/ji` directly or add
`export PATH="$HOME/.local/bin:$PATH"` to your shell profile.

**Windows** (x64 and ARM64, PowerShell)

```powershell
irm https://raw.githubusercontent.com/ashawkey/ji/main/install.ps1 | iex
```

The installer adds `%LOCALAPPDATA%\Programs\ji` to your user `PATH`. Restart your terminal
if it can't find `ji`. On any platform, run `ji --version` to check the installation.

## Using ji

```sh
ji notes.md           # Open or create a file
ji src/main.rs:12:5   # Jump to line 12, column 5
ji .                  # Browse the current directory
ji -R app.log         # Lock the session in read-only mode
git diff | ji         # Read piped text (Unix); press q to quit
```

For a new path, `Ctrl+S` creates the file and any missing parent directories, even if the buffer is empty.

ji loads one UTF-8 file at a time into memory. Above 4 MiB, it turns off syntax highlighting,
soft wrapping and word completion.

| Keys | Action |
|---|---|
| `Ctrl+S` | Save |
| `Tab` | Complete a word from the current file, or indent |
| `Ctrl+F` | Find; press `Ctrl+R` in the search box to toggle regex |
| `Ctrl+Z` / `Ctrl+Y` | Undo / redo |
| `Shift+Arrow` or mouse drag | Select text |
| `Ctrl+D` | Select the current word, then add the next match |
| `Ctrl+←` / `Ctrl+→` | Move by word; hold `Shift` to select |
| `Ctrl+Backspace` / `Ctrl+Delete` | Delete a word to the left / right |
| `Ctrl+/` | Toggle line comments |
| `Alt+↑` / `Alt+↓` | Move lines; hold `Shift` to duplicate instead |
| `Ctrl+Shift+K` | Delete the current or selected lines |
| `Ctrl+Shift+\` | Jump to the matching bracket |
| `Alt+←` / `Alt+→` | Go back / forward through jumps in this file |
| `Ctrl+K` | Copy the selection to your local clipboard |
| `⌘V` / `Ctrl+Shift+V` | Paste using your terminal, including over SSH |
| `Ctrl+V` / right-click → **Paste** | Paste from the local clipboard |
| `Ctrl+P` | Open the command bar |
| `Ctrl+C` | Quit; press again to discard unsaved edits, or `Esc` to cancel |

**Edit multiple matches:** Press `Ctrl+D` twice on a word, then type to replace both
occurrences. Keep typing, paste or delete at all cursors. `Ctrl+Z` undoes the last edit
at all cursors together. `Esc` returns to one cursor.

Some terminals intercept modified keys or send the same code for different shortcuts.
Use `Ctrl+P` → `help` for command alternatives. If `Ctrl+Shift+K` arrives as `Ctrl+K`,
ji copies rather than deleting lines; run `deleteline` instead.

**Word completion:** Type at least two characters of a word and press `Tab` at its end.
For example, if `user_name` appears in the file, `us` can expand to `user_name`.
Press `Tab` again to cycle through matches, or `Ctrl+Z` once to restore the prefix.
With a selection or no match, `Tab` still indents. Run `completion off` in the command bar
to always indent.

**Over SSH:** When ji runs on Linux or macOS, compatible versions of [sshy](https://github.com/ashawkey/sshy)
and [Ene](https://github.com/ashawkey/ene) let you copy with `⌘C` or `Ctrl+Shift+C` and right-click
for ji's menu. No SSH environment forwarding is needed. If ji runs on Windows, use `Ctrl+K` to copy.

**Clipboard support:** `Ctrl+K` requires a terminal that allows OSC 52 clipboard writes and
works with selections up to 1 MiB. If copying fails, run `screen` in the command bar, drag to
select visible text again and use your terminal's copy shortcut. Press `Esc` to resume editing.

Local paste uses the Windows clipboard, `pbpaste` on macOS, or `wl-paste` / `xclip` / `xsel`
on Linux. Over SSH, use your terminal’s paste shortcut instead. Local and bracketed pastes
preserve indentation and can be undone in one step.

### Command bar

Press `Ctrl+P`, type `theme light` and press `Enter`. The `:` is already there.
Use `Tab` to complete a command or path, `↑` / `↓` to select a suggestion and `Esc` to cancel.

![The Ctrl+P command bar in ji](site/assets/commands.webp)

- `42` jumps to line 42. `@main` filters symbols by name.
- `replace` opens find and replace. Press `Tab` to switch fields, then `Enter` to replace one match or `Ctrl+A` to replace all.
- `changes` lists unsaved edits. `diff disk` compares with the file on disk; `diff git` compares with `HEAD`.
- `help` shows a searchable list of shortcuts and commands.

### Settings

Run `config` in the command bar to try settings for this session. To keep them, run
`config save` or press `Ctrl+S` in the settings panel. Saving rewrites `~/.ji.yaml` and
removes comments. You can also edit the file by hand and set only the options you want:

```yaml
theme: nord
numbers: relative
wrap: false
tabsize: 4
```

By default, `indent auto` detects indentation from the file and checks again after a multiline
paste. Use `indent 2`, `indent 4` or `indent tab` to override it. `tabsize` controls how wide
literal tab characters appear.

`JI_THEME` overrides the theme at startup, e.g. `JI_THEME=light ji notes.md` in Bash or Zsh.

## Build and test

With stable Rust, from the repository root:

```sh
cargo build --release --locked
cargo test --locked
cargo build --locked && python3 tests/pty.py  # Linux terminal integration tests
```
