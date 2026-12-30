use crate::{
    document::Document,
    editor::{Action, Editor},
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
fn gutter_tracks_total_width_and_remembers_the_user_setting() {
    let mut e = sample_at_width("", 26);
    assert_eq!((e.gutter, e.layout.width), (5, 21));
    e.resize(25, 3);
    assert_eq!((e.gutter, e.layout.width), (0, 25));
    e.resize(26, 3);
    assert_eq!(e.key(KeyCode::F(2).into()), Action::ToggleMouse);
    assert!(e.screen);
    assert_eq!((e.gutter, e.layout.width), (0, 26));
    e.resize(60, 3);
    assert_eq!((e.gutter, e.layout.width), (0, 60));
    e.key(KeyCode::F(2).into());
    assert_eq!((e.gutter, e.layout.width), (5, 55));
    assert_eq!(e.key(KeyCode::F(3).into()), Action::Draw);
    e.key(KeyCode::F(2).into());
    e.key(KeyCode::F(2).into());
    e.resize(40, 3);
    assert_eq!((e.gutter, e.layout.width), (0, 40));
    e.key(KeyCode::F(3).into());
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
    for key in [2, 2, 3, 3] {
        e.key(KeyCode::F(key).into());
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
    e.mouse(mouse(Down(Right), 29, 7));
    let m = e.menu.unwrap();
    assert_eq!((m.x + m.width, m.y + crate::menu::ITEMS.len()), (30, 8));
    assert_eq!(e.mouse(mouse(Down(Left), 12, 4)), Action::Osc52);
    assert!(e.menu.is_none());
    assert_eq!(selected(&e), "alpha");
    e.key(KeyCode::F(7).into());
    e.mouse(mouse(Down(Left), 0, 7));
    assert!(e.menu.is_none());
    assert_eq!(selected(&e), "alpha");
    e.key(KeyCode::F(7).into());
    e.key(KeyCode::Down.into());
    e.key(KeyCode::Down.into());
    e.key(KeyCode::Enter.into());
    assert_eq!(selected(&e), "alpha beta");
    e.key(KeyCode::F(7).into());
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
    e.key(KeyCode::F(7).into());
    e.key(KeyCode::Esc.into());
    assert!(e.menu.is_none() && e.snapshot_ready());
    assert_eq!(selected(&e), "alpha");
    e.key(KeyCode::F(7).into());
    assert_eq!(e.key(ctrl('k')), Action::Draw);
    assert!(e.menu.is_none());
    e.key(KeyCode::Home.into());
    e.key(KeyCode::F(7).into());
    e.resize(10, 2);
    assert!(e.menu.is_none());
    e.key(KeyCode::F(7).into());
    assert!(e.menu.is_none());
    e.resize(40, 7);
    e.key(KeyCode::F(7).into());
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
