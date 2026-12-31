use crate::{
    document::Document,
    editor::{Action, Editor, Input},
};
use crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers,
    MouseButton::{Left, Right},
    MouseEvent,
    MouseEventKind::{self, *},
};

fn sample(text: &str) -> Editor {
    sample_at_width(text, 12)
}

fn sample_at_width(text: &str, width: usize) -> Editor {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), text).unwrap();
    Editor::new(Document::open(file.path()).unwrap(), width, 3)
}

fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}
fn run(e: &mut Editor, command: &str) -> Action {
    e.key(ctrl('p'));
    for c in command.chars() {
        e.key(KeyCode::Char(c).into());
    }
    e.key(KeyCode::Enter.into())
}
fn mouse(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}
fn selected(e: &Editor) -> &str {
    &e.doc.text[e.doc.selection()]
}

#[test]
fn word_shortcuts_move_select_and_delete_at_grapheme_boundaries() {
    use KeyModifiers as M;
    let mut e = sample("ab 猫_1::x");
    e.key(KeyEvent::new(KeyCode::Right, M::CONTROL));
    assert_eq!(e.doc.cursor, 2);
    e.key(KeyEvent::new(KeyCode::Right, M::CONTROL | M::SHIFT));
    assert_eq!(selected(&e), " 猫_1");
    e.key(KeyEvent::new(KeyCode::Backspace, M::CONTROL));
    assert_eq!(e.doc.text, "ab::x");
    e.key(ctrl('z'));
    e.key(KeyCode::Right.into());
    e.key(KeyEvent::new(KeyCode::Left, M::CONTROL | M::SHIFT));
    assert_eq!(selected(&e), "猫_1");
    e.key(KeyCode::Left.into());
    e.key(KeyEvent::new(KeyCode::Delete, M::CONTROL));
    assert_eq!(e.doc.text, "ab ::x");
    e.key(ctrl('h'));
    assert_eq!(e.doc.text, "ab::x");
    e.key(KeyEvent::new(KeyCode::Backspace, M::CONTROL));
    assert_eq!(e.doc.text, "::x");
    run(&mut e, "wordright");
    assert_eq!(e.doc.cursor, 2);
    run(&mut e, "deletewordleft");
    assert_eq!(e.doc.text, "x");
}

#[test]
fn line_shortcuts_use_existing_edits_and_never_turn_copy_into_delete() {
    use KeyModifiers as M;
    let mut e = sample("one\ntwo");
    e.language = "Python".into();
    e.key(ctrl('/'));
    assert_eq!(e.doc.text, "# one\ntwo");
    e.key(ctrl('7'));
    e.key(KeyEvent::new(KeyCode::Down, M::ALT));
    assert_eq!(e.doc.text, "two\none");
    e.key(KeyEvent::new(KeyCode::Up, M::ALT | M::SHIFT));
    assert_eq!(e.doc.text, "two\none\none");
    assert_eq!(e.doc.cursor, 4);
    assert_eq!(e.key(ctrl('k')), Action::Osc52);
    assert_eq!(e.key(ctrl('K')), Action::Osc52);
    assert_eq!(e.doc.text, "two\none\none");
    e.key(KeyEvent::new(KeyCode::Char('k'), M::CONTROL | M::SHIFT));
    assert_eq!(e.doc.text, "two\none");
    e.key(KeyEvent::new(KeyCode::Up, M::ALT));
    e.key(KeyEvent::new(KeyCode::Down, M::ALT | M::SHIFT));
    assert_eq!(e.doc.text, "one\none\ntwo");
    assert_eq!(e.doc.cursor, 4);
}

#[test]
fn jump_history_tracks_edits_brackets_search_and_new_branches() {
    use KeyModifiers as M;
    let mut e = sample("(猫)\nabc\nxyz");
    e.key(KeyEvent::new(KeyCode::Char('\\'), M::CONTROL | M::SHIFT));
    assert_eq!(e.doc.cursor, 4);
    e.key(KeyEvent::new(KeyCode::Left, M::ALT));
    assert_eq!(e.doc.cursor, 0);
    e.paste("🦀");
    e.key(KeyEvent::new(KeyCode::Right, M::ALT));
    assert_eq!(e.doc.cursor, 8);
    e.key(ctrl('f'));
    e.paste("xy");
    e.key(KeyCode::Char('z').into());
    e.key(KeyCode::Esc.into());
    assert_eq!(selected(&e), "xyz");
    run(&mut e, "back");
    assert_eq!(e.doc.cursor, 8);
    run(&mut e, "2");
    run(&mut e, "forward");
    assert_eq!(&e.doc.text[e.doc.cursor..], "abc\nxyz");
    assert_eq!(e.message, "No more locations");
    run(&mut e, "back");
    assert_eq!(e.doc.cursor, 8);
    run(&mut e, "bracket");
    assert_eq!(e.doc.cursor, 4);
}

#[test]
fn jumps_recover_deleted_offsets_and_survive_discarded_redo_branches() {
    let mut e = sample("猫ab\nxyz");
    e.key(KeyCode::Right.into());
    run(&mut e, "2");
    e.key(ctrl('a'));
    e.key(KeyCode::Delete.into());
    e.key(ctrl('z'));
    run(&mut e, "back");
    assert_eq!(e.doc.cursor, "猫".len());
    e.paste("🐈");
    run(&mut e, "2");
    e.key(ctrl('z'));
    e.key(KeyCode::Home.into());
    e.paste("新");
    run(&mut e, "back");
    assert_eq!(e.doc.cursor, "新猫".len());
}

#[test]
fn ctrl_d_wraps_skips_substrings_and_edits_all_carets_in_one_step() {
    let mut e = sample("cat cats Cat cat cat");
    e.jump(14);
    e.key(ctrl('d'));
    assert_eq!(e.doc.selection(), 13..16);
    e.key(ctrl('d'));
    assert_eq!(e.doc.extra, [13..16]);
    e.key(ctrl('d'));
    assert_eq!(e.doc.selection(), 0..3);
    assert_eq!(e.doc.selected_text(), "cat\ncat\ncat");
    e.key(ctrl('d'));
    assert_eq!(e.message, "No more matches");
    e.key(KeyCode::Char('猫').into());
    e.key(KeyCode::Char('x').into());
    assert_eq!(e.doc.text, "猫x cats Cat 猫x 猫x");
    e.key(KeyCode::Backspace.into());
    assert_eq!(e.doc.text, "猫 cats Cat 猫 猫");
    e.key(ctrl('z'));
    assert_eq!(e.doc.text, "猫x cats Cat 猫x 猫x");
    e.key(ctrl('z'));
    e.key(ctrl('z'));
    assert!(!e.doc.dirty());
    assert_eq!(e.doc.extra, [13..16, 17..20]);
    e.key(ctrl('d'));
    assert_eq!(e.message, "No more matches");
    e.key(ctrl('y'));
    assert_eq!(e.doc.extra, [16..16, 20..20]);
    e.key(KeyCode::Esc.into());
    e.paste("!");
    assert_eq!(e.doc.text, "猫! cats Cat 猫 猫");
}

#[test]
fn ctrl_d_manual_selection_paste_deletion_and_cancellation() {
    let mut e = sample("aaaa");
    for _ in 0..2 {
        e.key(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT));
    }
    run(&mut e, "selectnext");
    assert_eq!(e.doc.selected_text(), "aa\naa");
    e.paste("猫\r\nx");
    assert_eq!(e.doc.text, "猫\nx猫\nx");
    assert_eq!(e.doc.cursor, 10);
    e.key(ctrl('z'));
    assert_eq!(e.doc.text, "aaaa");
    e.key(KeyCode::Delete.into());
    assert_eq!(e.doc.text, "");
    assert!(e.doc.extra.is_empty());
    e.key(ctrl('z'));
    e.mouse(mouse(Down(Left), 1, 0));
    e.mouse(mouse(Up(Left), 1, 0));
    e.paste("!");
    assert_eq!(e.doc.text, "a!aaa");
}

#[test]
fn ctrl_d_preserves_graphemes_and_coalesces_overlapping_deletions() {
    let mut e = sample("e\u{301} e");
    e.key(ctrl('f'));
    e.paste("e");
    e.key(KeyCode::Esc.into());
    e.key(ctrl('d'));
    assert!(e.doc.extra.is_empty());

    let mut e = sample("e e\u{301} e");
    e.key(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT));
    e.key(ctrl('d'));
    assert_eq!(e.doc.selection(), 6..7);
    e.paste("ok");
    assert_eq!(e.doc.text, "ok e\u{301} ok");

    let mut e = sample("aaab");
    e.key(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT));
    e.key(ctrl('d'));
    e.key(ctrl('d'));
    e.paste("x");
    e.key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::CONTROL));
    assert_eq!(e.doc.text, "b");
    assert!(e.doc.extra.is_empty());
    e.key(ctrl('z'));
    assert_eq!(e.doc.text, "xxxb");
    assert_eq!(e.doc.extra, [1..1, 2..2]);
    e.key(KeyEvent::new(KeyCode::Delete, KeyModifiers::CONTROL));
    assert_eq!(e.doc.text, "x");
    assert!(e.doc.extra.is_empty());
}

#[test]
fn screen_copy_cannot_hide_active_secondary_cursors() {
    let mut e = sample("foo foo");
    e.key(ctrl('d'));
    e.key(ctrl('d'));
    e.paste("X");
    assert_eq!(run(&mut e, "screen"), Action::ToggleMouse);
    assert!(e.doc.extra.is_empty());
    assert_eq!(e.key(ctrl('z')), Action::ToggleMouse);
    assert!(!e.screen);
    assert_eq!(e.doc.selected_text(), "foo\nfoo");
}

#[test]
fn multi_edit_guards_readonly_and_prompts() {
    let mut e = sample("foo foo");
    e.readonly = true;
    e.key(ctrl('d'));
    e.key(ctrl('d'));
    e.paste("x");
    e.key(ctrl('h'));
    e.key(KeyEvent::new(
        KeyCode::Down,
        KeyModifiers::ALT | KeyModifiers::SHIFT,
    ));
    run(&mut e, "deleteline");
    run(&mut e, "deletewordright");
    assert_eq!(e.doc.selected_text(), "foo\nfoo");
    assert!(!e.doc.dirty());
    e.readonly = false;
    e.key(ctrl('f'));
    e.key(ctrl('d'));
    assert!(e.doc.extra.is_empty());
    e.key(KeyCode::Esc.into());
    e.paste("x");
    assert_eq!(e.doc.text, "foo x");
}

#[test]
fn command_bar_never_edits_document_and_restores_selection() {
    let mut e = sample_at_width("原文\tline\ntext", 60);
    e.key(ctrl('a'));
    let caret = (e.doc.anchor, e.doc.cursor);
    let mut repeat = ctrl('p');
    repeat.kind = crossterm::event::KeyEventKind::Repeat;
    e.key(ctrl('p'));
    e.key(repeat);
    e.key(KeyCode::Enter.into());
    assert!(matches!(e.input, Input::Commands(_)));
    e.selection_changed = false;
    e.paste("theme blue\rquit\nsave");
    assert!(e.snapshot_ready());
    e.key(KeyCode::Enter.into());
    assert!(
        matches!(&e.input, Input::Commands(bar) if bar.error.is_some() && bar.text == "theme blue")
    );
    e.resize(12, 1);
    e.selection_changed = false;
    e.key(KeyCode::Esc.into());
    assert!(e.snapshot_ready());
    assert_eq!(run(&mut e, "c"), Action::Osc52);
    run(&mut e, "theme light");
    assert_eq!(e.theme(), "light");
    run(&mut e, "theme dark");
    assert_eq!(e.theme(), "dark");
    run(&mut e, "theme");
    assert_eq!(e.theme(), "light");
    run(&mut e, "numbers off");
    run(&mut e, "numbers off");
    assert_eq!(e.config.numbers, "off");
    run(&mut e, "n");
    assert_eq!(e.config.numbers, "on");
    assert_eq!(selected(&e), "原文\tline\ntext");
    assert_eq!((e.doc.anchor, e.doc.cursor), caret);
    assert!(!e.doc.dirty());
    e.paste("after");
    run(&mut e, "undo");
    assert!(!e.doc.dirty());
    run(&mut e, "redo");
    assert_eq!(e.doc.text, "after");
    assert_eq!(run(&mut e, "q"), Action::Draw);
    assert!(e.message.contains("Unsaved"));
    assert_eq!(e.key(ctrl('c')), Action::Quit);
}

#[test]
fn completion_and_ambiguous_commands_require_intent() {
    let mut e = sample("text");
    for input in [
        "s",
        "line",
        "color",
        "dark",
        "numbers o",
        "unknown",
        "theme ",
    ] {
        assert_eq!(run(&mut e, input), Action::Draw);
        assert!(matches!(&e.input, Input::Commands(bar) if bar.error.is_some()));
        e.key(ctrl('p'));
    }
    e.key(ctrl('p'));
    e.paste("th");
    e.key(KeyCode::Tab.into());
    assert!(matches!(&e.input, Input::Commands(bar) if bar.text == "theme "));
    e.key(KeyCode::Down.into());
    e.key(KeyCode::Enter.into());
    assert!(matches!(e.input, Input::Editing));
    assert_eq!(e.theme(), "dark");
    e.key(ctrl('p'));
    e.paste("dark");
    e.key(KeyCode::Tab.into());
    e.key(KeyCode::Enter.into());
    assert!(matches!(e.input, Input::Editing));
    assert_eq!(e.theme(), "dark");
    e.key(ctrl('p'));
    e.paste("中theme e\u{301}light!");
    for key in [
        KeyCode::Home,
        KeyCode::Delete,
        KeyCode::End,
        KeyCode::Backspace,
    ] {
        e.key(key.into());
    }
    for _ in 0..5 {
        e.key(KeyCode::Left.into());
    }
    e.key(KeyCode::Backspace.into());
    e.key(KeyCode::Enter.into());
    assert_eq!(e.theme(), "light");
    assert_eq!(e.doc.text, "text");
}

#[test]
fn consecutive_tabs_cycle_unsaved_words_as_one_edit() {
    let mut e = sample("print()\n");
    e.jump(e.doc.text.len());
    e.paste("println()\npri");
    let prefix = e.doc.cursor;
    for word in ["println", "print", "println", "print"] {
        e.key(KeyCode::Tab.into());
        assert_eq!(e.doc.text, format!("print()\nprintln()\n{word}"));
        assert_eq!(e.doc.selection(), e.doc.text.len()..e.doc.text.len());
    }
    e.key(ctrl('z'));
    assert_eq!(e.doc.text, "print()\nprintln()\npri");
    assert_eq!(e.doc.selection(), prefix..prefix);
    e.key(ctrl('y'));
    assert_eq!(e.doc.text, "print()\nprintln()\nprint");
    e.key(ctrl('z'));
    e.key(ctrl('z'));
    assert!(!e.doc.dirty());
}

#[test]
fn word_completion_stops_on_other_input() {
    let mut e = sample("ab1 ab2\nab\nab");
    e.jump(e.doc.text.len());
    e.key(KeyCode::Tab.into());
    e.mouse(mouse(Down(Left), 2, 1));
    e.mouse(mouse(Up(Left), 2, 1));
    e.key(KeyCode::Tab.into());
    assert_eq!(e.doc.text, "ab1 ab2\nab2\nab2");
    e.paste(" ab");
    e.key(KeyCode::Tab.into());
    assert_eq!(e.doc.text, "ab1 ab2\nab2 ab2\nab2");
    e.key(KeyCode::Char('!').into());
    e.key(KeyCode::Tab.into());
    assert_eq!(e.doc.text, "ab1 ab2\nab2 ab2!    \nab2");
}

#[test]
fn paste_preserves_indent_and_detects_the_next_tab_without_changing_settings() {
    let mut e = sample("");
    let text = "root {\n  child {\n    value\n  }\n}\n";
    e.paste(&text.replace('\n', "\r\n"));
    assert_eq!(e.doc.text, text);
    assert_eq!(e.indent, "2");
    assert_eq!(e.config.indent, "auto");
    e.key(KeyCode::Tab.into());
    assert_eq!(e.doc.text, format!("{text}  "));
    e.key(ctrl('z'));
    e.key(ctrl('z'));
    assert_eq!(e.doc.text, "");
    assert_eq!(e.indent, "4");
    e.key(ctrl('y'));
    assert_eq!(e.indent, "2");
    run(&mut e, "indent 4");
    e.key(ctrl('a'));
    e.paste("root\n\tfirst\n\tsecond\n");
    assert_eq!(e.indent, "4");
    assert_eq!(e.doc.text, "root\n\tfirst\n\tsecond\n");
    run(&mut e, "indent auto");
    assert_eq!(e.indent, "tab");
}

#[test]
fn tab_keeps_indentation_when_completion_does_not_apply() {
    let mut e = sample("first\nfi");
    e.jump(e.doc.text.len());
    e.readonly = true;
    e.key(KeyCode::Tab.into());
    assert!(!e.doc.dirty());
    e.readonly = false;
    run(&mut e, "completion off");
    e.key(KeyCode::Tab.into());
    assert_eq!(e.doc.text, "first\nfi  ");
    e.key(ctrl('z'));
    run(&mut e, "completion on");
    e.key(KeyEvent::new(KeyCode::Home, KeyModifiers::SHIFT));
    e.key(KeyCode::Tab.into());
    assert_eq!(e.doc.text, "first\n    fi");
    e.key(KeyCode::BackTab.into());
    assert_eq!(e.doc.text, "first\nfi");
    e.key(KeyCode::End.into());
    e.key(KeyCode::Tab.into());
    assert_eq!(e.doc.text, "first\nfirst");
    e.key(KeyCode::Tab.into());
    assert_eq!(e.doc.text, "first\nfirst   ");
}

#[test]
fn candidates_prioritize_selection_and_support_keywords() {
    let mut bar = crate::command::CommandBar::default();
    assert_eq!(bar.candidates(false)[0].name, "theme");
    assert_eq!(bar.candidates(true)[0].name, "copy");
    for (word, expected) in [
        ("color", "theme"),
        ("line", "numbers"),
        ("mouse", "screen"),
        ("clip", "copy"),
        ("dark", "theme dark"),
        ("w", "save"),
        ("q", "quit"),
    ] {
        bar.text = word.into();
        assert_eq!(bar.candidates(false)[0].name, expected);
    }
}

#[test]
fn commands_share_editing_actions_and_old_function_keys_are_inert() {
    let mut e = sample_at_width("text", 60);
    for key in [2, 3, 4, 6, 7] {
        assert_eq!(e.key(KeyCode::F(key).into()), Action::Ignore);
    }
    run(&mut e, "find");
    e.paste("ex");
    assert_eq!(selected(&e), "ex");
    run(&mut e, "help");
    e.key(KeyCode::Down.into());
    assert!(matches!(&e.input, Input::Panel(p) if p.title=="Help" && p.offset==1));
    e.paste("ignored");
    e.key(KeyCode::Esc.into());
    assert_eq!(selected(&e), "ex");
    run(&mut e, "selectall");
    assert_eq!(selected(&e), "text");
    assert_eq!(run(&mut e, "screen"), Action::ToggleMouse);
    assert_eq!(e.key(KeyCode::Esc.into()), Action::ToggleMouse);
    assert_eq!(run(&mut e, "quit"), Action::Quit);
}

#[test]
fn write_alias_saves_edited_text() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.txt");
    let mut e = Editor::new(Document::open(&path).unwrap(), 60, 8);
    e.paste("changed");
    assert!(e.doc.dirty());
    assert_eq!(run(&mut e, "w"), Action::Draw);
    assert_eq!(e.message, "Saved");
    assert!(!e.doc.dirty());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "changed");
}

#[test]
fn held_confirmation_and_escape_do_not_leak_into_document() {
    let mut e = sample("selected");
    e.key(ctrl('a'));
    run(&mut e, "copy");
    let repeat = |code| {
        KeyEvent::new_with_kind(
            code,
            KeyModifiers::NONE,
            crossterm::event::KeyEventKind::Repeat,
        )
    };
    e.key(repeat(KeyCode::Enter));
    e.key(ctrl('p'));
    e.key(KeyCode::Esc.into());
    e.key(repeat(KeyCode::Esc));
    assert_eq!(selected(&e), "selected");
    assert!(!e.doc.dirty());
    e.key(KeyCode::Enter.into());
    e.key(repeat(KeyCode::Enter));
    assert_eq!(e.doc.text, "\n\n");
}

#[test]
fn paste_requests_respect_readonly_and_prompt_focus() {
    let mut e = sample("body");
    assert_eq!(run(&mut e, "paste"), Action::Paste);
    assert_eq!(e.key(ctrl('v')), Action::Paste);
    e.readonly = true;
    assert_eq!(e.key(ctrl('v')), Action::Draw);
    assert_eq!(e.message, "Read only");
    e.key(ctrl('p'));
    assert_eq!(e.key(ctrl('v')), Action::Paste);
    e.paste("info\nsave");
    assert!(matches!(&e.input, Input::Commands(bar) if bar.text == "info"));
    assert_eq!(e.doc.text, "body");
}

#[test]
fn find_resumes_editing_and_clipboard_shortcuts_keep_query() {
    let mut e = sample("ji ji");
    run(&mut e, "screen");
    assert_eq!(run(&mut e, "find"), Action::ToggleMouse);
    assert!(!e.screen);
    e.paste("j");
    let cmd = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::SUPER);
    assert_eq!(e.key(cmd('c')), Action::Osc52);
    e.key(KeyCode::Enter.into());
    assert_eq!(e.doc.selection(), 3..4);
    assert_eq!(e.key(cmd('v')), Action::Paste);
    e.paste("i");
    assert!(matches!(&e.input, Input::Find(s) if s.query == "ji"));
    assert_eq!(selected(&e), "ji");
    assert!(!e.doc.dirty());
}

#[test]
fn commands_use_logical_positions_and_find_both_directions() {
    let mut e = sample("one\n中文 long long long soft wraps\none\nend");
    run(&mut e, "2:2");
    assert_eq!(e.doc.cursor, "one\n中".len());
    run(&mut e, "+1");
    assert_eq!(e.layout.rows[e.layout.row_at(e.doc.cursor)].number, 3);
    run(&mut e, "-2");
    assert_eq!(e.layout.rows[e.layout.row_at(e.doc.cursor)].number, 1);
    e.key(ctrl('f'));
    e.paste("one");
    assert!(matches!(&e.input, Input::Find(s) if s.matches.len()==2));
    e.key(KeyCode::Down.into());
    assert_eq!(e.layout.rows[e.layout.row_at(e.doc.cursor)].number, 3);
    e.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
    assert_eq!(e.doc.selection(), 0..3);
    e.key(KeyCode::Esc.into());
    run(&mut e, "replace");
    e.key(KeyCode::Tab.into());
    e.paste("two");
    e.key(ctrl('a'));
    assert_eq!(e.doc.text.matches("two").count(), 2);
    e.key(ctrl('z'));
    assert_eq!(e.doc.text.matches("one").count(), 2);
    assert!(!e.doc.dirty());
}

#[test]
fn settings_preview_and_horizontal_hit_testing() {
    let mut e = sample("01234567890123456789\nabcdef");
    e.key(ctrl('p'));
    e.paste("theme ");
    e.key(KeyCode::Down.into());
    e.key(KeyCode::Down.into());
    assert_eq!(e.theme(), "nord");
    e.key(KeyCode::Esc.into());
    assert_eq!(e.theme(), "dark");
    run(&mut e, "wrap off");
    assert_eq!(e.layout.rows.len(), 2);
    e.key(KeyCode::End.into());
    assert_eq!(e.left, 9);
    e.mouse(mouse(Down(Left), 2, 0));
    e.mouse(mouse(Up(Left), 2, 0));
    assert_eq!(e.doc.cursor, 11);
    run(&mut e, "wrap on");
    assert_eq!(e.left, 0);
    assert_eq!(e.layout.rows.len(), 3);
    run(&mut e, "tabsize 2");
    assert_eq!(e.layout.tabsize, 2);
    run(&mut e, "indent 2");
    e.language = "Python".into();
    e.key(ctrl('a'));
    e.paste("if True:");
    e.key(KeyCode::Enter.into());
    assert_eq!(e.doc.text, "if True:\n  ");
    e.key(ctrl('z'));
    assert_eq!(e.doc.text, "if True:");
}

#[test]
fn reload_and_switch_protect_unsaved_edits() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("main.txt");
    let other = root.path().join("other.txt");
    std::fs::write(&file, "before").unwrap();
    let mut e = Editor::new(Document::open(&file).unwrap(), 60, 8);
    e.paste("local ");
    std::fs::write(&file, "after").unwrap();
    e.maintenance();
    assert!(e.external);
    run(&mut e, &format!("open {}", other.display()));
    assert_eq!(e.doc.path(), file);
    run(&mut e, "reload");
    e.key(KeyCode::Esc.into());
    assert_eq!(e.doc.text, "local before");
    run(&mut e, "reload");
    assert!(matches!(e.input, Input::ConfirmReload));
    e.key(KeyCode::Char('y').into());
    assert_eq!(e.doc.text, "after");
    assert!(!e.external);
    run(&mut e, &format!("saveas {}", other.display()));
    assert_eq!(e.doc.path(), other);
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "after");
    run(&mut e, "recent");
    e.key(KeyCode::Enter.into());
    assert_eq!(e.doc.path(), file);
}

#[test]
fn readonly_blocks_every_document_edit_path() {
    let mut e = sample("one\ntwo");
    e.locked = true;
    e.readonly = true;
    for command in [
        "replace",
        "undo",
        "redo",
        "comment",
        "duplicate",
        "moveup",
        "movedown",
        "readonly",
        "save",
    ] {
        run(&mut e, command);
        assert!(matches!(e.input, Input::Editing));
    }
    e.paste("no");
    for key in [
        KeyCode::Char('i'),
        KeyCode::Char('!'),
        KeyCode::Enter,
        KeyCode::Backspace,
        KeyCode::Tab,
        KeyCode::Delete,
    ] {
        e.key(key.into());
    }
    assert_eq!(e.doc.text, "one\ntwo");
    e.key(KeyCode::Char('G').into());
    assert_eq!(e.doc.cursor, e.doc.text.len());
    assert_eq!(e.key(KeyCode::Char('q').into()), Action::Quit);
}

#[test]
fn changing_and_restoring_lines_updates_diff_and_history() {
    let mut e = sample_at_width("first\nsecond\nlast\n", 60);
    e.language = "Rust".into();
    run(&mut e, "2");
    run(&mut e, "comment");
    assert_eq!(e.doc.text, "first\n// second\nlast\n");
    assert_eq!(e.changes[0].line, 2);
    run(&mut e, "1");
    run(&mut e, "nextchange");
    assert_eq!(e.doc.cursor, 6);
    run(&mut e, "changes");
    assert!(matches!(&e.input,Input::Panel(p) if p.rows.iter().any(|s|s=="+ // second")));
    e.key(KeyCode::Esc.into());
    run(&mut e, "history");
    e.paste("comment");
    e.key(KeyCode::Enter.into());
    assert!(matches!(&e.input,Input::Commands(bar) if bar.text=="comment"));
    e.key(KeyCode::Esc.into());
    e.key(ctrl('z'));
    assert!(e.changes.is_empty());
    assert_eq!(e.doc.text, "first\nsecond\nlast\n");
}

#[test]
fn readonly_repeat_search_respects_case_and_whole_word_options() {
    let mut e = sample("cat catalog CAT cat");
    run(&mut e, "readonly");
    e.key(KeyCode::Char('/').into());
    e.paste("cat");
    e.key(ctrl('t'));
    e.key(ctrl('w'));
    e.key(KeyCode::Esc.into());
    e.key(KeyCode::Char('n').into());
    assert_eq!(e.doc.selection(), 16..19);
    e.key(KeyCode::Char('N').into());
    assert_eq!(e.doc.selection(), 0..3);
    e.key(KeyCode::Char('i').into());
    assert!(!e.readonly);
}

#[test]
fn symbols_picker_jumps_to_selected_definition() {
    let mut e = sample("# header\ndef alpha():\n  pass\ndef beta():\n  pass");
    run(&mut e, "@beta");
    assert!(matches!(e.input, Input::Editing));
    assert_eq!(e.layout.rows[e.layout.row_at(e.doc.cursor)].number, 4);
    assert!(!e.doc.dirty());
}

#[test]
fn bottom_menu_refits_when_status_reappears() {
    let mut e = sample_at_width("test", 60);
    e.resize(60, 8);
    e.right_click_menu = true;
    run(&mut e, "zen");
    assert!(!e.status_visible());
    e.mouse(mouse(Down(Right), 59, 7));
    assert!(e.status_visible());
    e.resize_body(60, 7);
    assert_eq!(e.menu.unwrap().y + crate::menu::ITEMS.len(), 7);
    e.resize_body(60, 3);
    assert!(e.menu.is_none());
}

#[test]
fn deleting_large_snapshot_does_not_enable_interactive_diff() {
    let mut e = sample_at_width(&"0123456789\n".repeat(50000), 60);
    e.key(ctrl('a'));
    e.paste("x");
    assert!(e.changes.is_empty());
    assert!(e.doc.dirty());
}

#[test]
fn gutter_tracks_total_width_and_remembers_the_user_setting() {
    let mut e = sample_at_width("", 26);
    assert_eq!((e.gutter, e.layout.width), (5, 21));
    e.resize(25, 3);
    assert_eq!((e.gutter, e.layout.width), (0, 25));
    e.resize(26, 3);
    assert_eq!(run(&mut e, "screen"), Action::ToggleMouse);
    assert!(e.screen);
    assert_eq!((e.gutter, e.layout.width), (0, 26));
    e.resize(60, 3);
    assert_eq!((e.gutter, e.layout.width), (0, 60));
    run(&mut e, "screen");
    assert_eq!((e.gutter, e.layout.width), (5, 55));
    assert_eq!(run(&mut e, "numbers"), Action::Draw);
    run(&mut e, "screen");
    run(&mut e, "screen");
    e.resize(40, 3);
    assert_eq!((e.gutter, e.layout.width), (0, 40));
    run(&mut e, "numbers");
    assert_eq!((e.gutter, e.layout.width), (5, 35));
}

#[test]
fn gutter_counts_logical_lines_including_a_trailing_empty_line() {
    let text = "12345678901234567890\n".repeat(98);
    let mut e = sample_at_width(&text, 26);
    e.mouse(mouse(ScrollDown, 0, 0));
    e.mouse(mouse(Down(Left), 5, 0));
    e.mouse(mouse(Up(Left), 5, 0));
    assert_eq!((e.gutter, e.layout.rows.len()), (5, 99));
    e.key(KeyCode::Enter.into());
    assert_eq!((e.gutter, e.layout.width), (6, 20));
    assert_eq!(e.layout.rows.len(), 198);
    assert_eq!(e.layout.rows[e.top].number, 4);
    e.key(ctrl('z'));
    assert_eq!((e.gutter, e.layout.width), (5, 21));
    assert_eq!(e.doc.text, text);
    e.key(ctrl('y'));
    assert_eq!((e.gutter, e.layout.width), (6, 20));
}

#[test]
fn scrolled_reflow_keeps_the_top_source_line_not_the_offscreen_cursor() {
    let mut e = sample_at_width(&"123456789012345678901\n".repeat(12), 26);
    e.mouse(mouse(ScrollDown, 0, 0));
    assert_eq!(e.layout.rows[e.top].number, 2); // continuation row
    for command in ["screen", "screen", "numbers", "numbers"] {
        run(&mut e, command);
        assert_eq!(e.layout.rows[e.top].number, 2);
    }
    e.resize(12, 3);
    assert_eq!(e.layout.rows[e.top].number, 2);
    e.resize(50, 3);
    assert_eq!(e.layout.rows[e.top].number, 2);
    assert_eq!(e.doc.cursor, 0);
}

#[test]
fn gutter_drag_selects_whole_wrapped_lines_in_both_directions() {
    let mut e = sample_at_width("first\n12345678901234567890中文\nlast", 26);
    e.resize(26, 4);
    e.mouse(mouse(Down(Left), 4, 2));
    assert_eq!(selected(&e), "12345678901234567890中文\n");
    e.mouse(mouse(Drag(Left), 10, 0));
    assert_eq!(selected(&e), "first\n12345678901234567890中文\n");
    e.mouse(mouse(Up(Left), 10, 3));
    assert_eq!(selected(&e), "12345678901234567890中文\nlast");

    // A drag starting on code remains character-based even inside the gutter.
    e.mouse(mouse(Down(Left), 7, 2));
    e.mouse(mouse(Up(Left), 0, 2));
    assert_eq!(selected(&e), "中");
    e.mouse(mouse(Down(Left), 5, 1));
    e.mouse(mouse(Up(Left), 7, 2));
    assert_eq!(selected(&e), "12345678901234567890中");
}

#[test]
fn drag_is_bidirectional_and_excludes_soft_wraps() {
    let mut e = sample("one\t中文 and some words\nnext");
    e.mouse(mouse(Down(Left), 4, 1));
    e.mouse(mouse(Drag(Left), 2, 0));
    assert!(!e.snapshot_ready());
    e.mouse(mouse(Up(Left), 2, 0));
    assert!(e.snapshot_ready());
    assert_eq!(selected(&e), "e\t中文 and so");
    e.resize(6, 2);
    assert_eq!(selected(&e), "e\t中文 and so");
    e.mouse(mouse(Down(Right), 1, 0));
    assert_eq!(selected(&e), "e\t中文 and so");
}

#[test]
fn horizontal_drag_at_viewport_edges_does_not_scroll() {
    let mut e = sample("first\nhello\nworld\nhello\nworld\nlast");
    e.top = 1;
    for row in [0, 2] {
        e.mouse(mouse(Down(Left), 1, row));
        e.mouse(mouse(Drag(Left), 4, row));
        assert!(!e.scrolling());
        e.mouse(mouse(Up(Left), 4, row));
        assert_eq!(selected(&e), "ell");
    }
}

#[test]
fn wrapped_padding_is_not_the_first_word_on_the_next_row() {
    let mut e = sample("1234567890 abcdef");
    for _ in 0..2 {
        e.mouse(mouse(Down(Left), 11, 0));
        e.mouse(mouse(Up(Left), 11, 0));
    }
    assert_eq!(selected(&e), "");
}

#[test]
fn hiding_a_temporary_notice_does_not_cancel_a_drag() {
    let mut e = sample_at_width("中文\tcode\nsecond line", 20);
    run(&mut e, "status off");
    assert!(e.status_visible());
    e.mouse(mouse(Down(Left), 0, 0));
    assert!(!e.status_visible());
    e.resize_body(20, 4);
    e.mouse(mouse(Drag(Left), 6, 1));
    e.mouse(mouse(Up(Left), 6, 1));
    assert_eq!(selected(&e), "中文\tcode\nsecond");
}

#[test]
fn drag_scrolls_across_pages_and_triple_click_selects_line() {
    let mut e = sample("1\n2\n3\n4\n5\n6\n7\n8");
    e.mouse(mouse(Down(Left), 0, 0));
    e.mouse(mouse(Drag(Left), 1, 2));
    for _ in 0..5 {
        e.tick();
    }
    e.mouse(mouse(Up(Left), 1, 2));
    assert_eq!(selected(&e), e.doc.text);
    for _ in 0..3 {
        e.mouse(mouse(Down(Left), 0, 1));
        e.mouse(mouse(Up(Left), 0, 1));
    }
    assert_eq!(selected(&e), "7\n");
}

#[test]
fn double_click_and_keyboard_selection_are_exact() {
    let mut e = sample("aa hello!\n中文");
    for _ in 0..2 {
        e.mouse(mouse(Down(Left), 4, 0));
        e.mouse(mouse(Up(Left), 4, 0));
    }
    assert_eq!(selected(&e), "hello");
    e.key(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT));
    assert_eq!(selected(&e), "hello!");
    e.key(KeyCode::Right.into());
    assert_eq!(selected(&e), "");
    e.key(KeyEvent::new(KeyCode::End, KeyModifiers::CONTROL));
    e.key(KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT));
    assert_eq!(selected(&e), "文");
    assert_eq!(e.key(ctrl('c')), Action::Quit);
}

#[test]
fn find_paste_undo_and_quit_confirmation() {
    let mut e = sample("hello\nworld");
    e.key(ctrl('f'));
    e.paste("world");
    assert_eq!(selected(&e), "world");
    e.key(KeyCode::Esc.into());
    e.paste("line1\rline2\r\nline3");
    assert_eq!(e.doc.text, "hello\nline1\nline2\nline3");
    e.key(ctrl('z'));
    assert_eq!(e.doc.text, "hello\nworld");
    e.key(ctrl('y'));
    assert_eq!(e.key(ctrl('c')), Action::Draw);
    e.key(KeyCode::Esc.into());
    assert_eq!(e.key(ctrl('c')), Action::Draw);
    assert_eq!(e.key(ctrl('c')), Action::Quit);
}

#[test]
fn menu_activates_only_the_chosen_command_and_preserves_selection() {
    let mut e = sample_at_width("alpha beta", 30);
    e.resize(30, 8);
    e.mouse(mouse(Down(Left), 5, 0));
    e.mouse(mouse(Up(Left), 10, 0));
    assert_eq!(e.mouse(mouse(Down(Right), 29, 7)), Action::Ignore);
    assert!(e.menu.is_none());
    assert_eq!(selected(&e), "alpha");
    run(&mut e, "menu");
    assert!(e.menu.is_some());
    assert_eq!(e.mouse(mouse(Down(Right), 29, 7)), Action::Draw);
    assert!(e.menu.is_none());
    e.right_click_menu = true;
    e.mouse(mouse(Down(Right), 29, 7));
    let m = e.menu.unwrap();
    assert_eq!((m.x + m.width, m.y + crate::menu::ITEMS.len()), (30, 8));
    assert_eq!(e.mouse(mouse(Down(Left), 12, 4)), Action::Osc52);
    assert!(e.menu.is_none());
    assert_eq!(selected(&e), "alpha");
    run(&mut e, "menu");
    e.mouse(mouse(Down(Left), 0, 7));
    assert!(e.menu.is_none());
    assert_eq!(selected(&e), "alpha");
    run(&mut e, "menu");
    e.key(KeyCode::Down.into());
    e.key(KeyCode::Down.into());
    e.key(KeyCode::Enter.into());
    assert_eq!(selected(&e), "alpha beta");
    run(&mut e, "menu");
    e.key(KeyCode::Up.into());
    assert_eq!(e.key(KeyCode::Enter.into()), Action::ToggleMouse);
    assert!(e.screen && e.menu.is_none());
}

#[test]
fn menu_dismissal_and_paste_do_not_leak_keys_or_damage_text() {
    let mut e = sample_at_width("alpha", 40);
    e.resize(40, 7);
    e.key(ctrl('a'));
    e.selection_changed = false;
    run(&mut e, "menu");
    e.key(KeyCode::Esc.into());
    assert!(e.menu.is_none() && e.snapshot_ready());
    assert_eq!(selected(&e), "alpha");
    run(&mut e, "menu");
    assert_eq!(e.key(ctrl('b')), Action::Draw);
    assert!(e.menu.is_none());
    e.key(KeyCode::Home.into());
    run(&mut e, "menu");
    e.resize(10, 2);
    assert!(e.menu.is_none());
    run(&mut e, "menu");
    assert!(e.menu.is_none());
    e.resize(40, 7);
    run(&mut e, "menu");
    e.paste("new ");
    assert_eq!(e.doc.text, "new alpha");
    assert!(e.menu.is_none());
}

#[test]
fn forwarded_shortcuts_distinguish_copy_from_interrupt() {
    let mut e = sample("αβγ");
    let cmd = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::SUPER);
    e.key(cmd('a'));
    assert_eq!(selected(&e), "αβγ");
    assert_eq!(e.key(ctrl('k')), Action::Osc52);
    assert_eq!(e.key(cmd('c')), Action::Osc52);
    for c in ['C', 'c'] {
        let copy = KeyEvent::new(
            KeyCode::Char(c),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        );
        assert_eq!(e.key(copy), Action::Osc52);
    }
    e.paste("δ");
    e.key(cmd('z'));
    assert_eq!(e.doc.text, "αβγ");
    e.key(KeyEvent::new(
        KeyCode::Char('z'),
        KeyModifiers::SUPER | KeyModifiers::SHIFT,
    ));
    assert_eq!(e.doc.text, "δ");
    assert_eq!(e.key(ctrl('c')), Action::Draw);
    let mut repeat = ctrl('c');
    repeat.kind = crossterm::event::KeyEventKind::Repeat;
    assert_eq!(e.key(repeat), Action::Ignore);
    assert_eq!(e.key(ctrl('c')), Action::Quit);
}
