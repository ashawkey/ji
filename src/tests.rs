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
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), text).unwrap();
    Editor::new(Document::open(file.path()).unwrap(), 12, 3)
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
