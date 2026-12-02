use super::*;

#[test]
fn typing_replaces_the_selection() {
    let mut text = "hello world".to_owned();
    let mut cursor = Cursor::span(6, 11);
    replace(&mut text, &mut cursor, "你好");
    assert_eq!((text.as_str(), cursor), ("hello 你好", Cursor::at(12)));
}

#[test]
fn backspace_and_delete_remove_whole_graphemes_or_the_selection() {
    let mut text = "a👍🏽b".to_owned();
    let mut cursor = Cursor::at(text.len() - 1);
    assert!(backspace(&mut text, &mut cursor));
    assert_eq!((text.as_str(), cursor), ("ab", Cursor::at(1)));
    assert!(delete(&mut text, &mut cursor));
    assert_eq!(text, "a");
    assert!(
        !delete(&mut text, &mut cursor),
        "nothing to delete at the end"
    );

    let mut text = "删除选中的字".to_owned();
    let mut cursor = Cursor::span(15, 6);
    assert!(backspace(&mut text, &mut cursor));
    assert_eq!((text.as_str(), cursor), ("删除字", Cursor::at(6)));
}

#[test]
fn moving_with_extend_keeps_the_anchor() {
    let mut cursor = Cursor::at(2);
    cursor.move_to(5, true);
    assert_eq!(cursor.selection(), 2..5);
    cursor.move_to(1, true);
    assert_eq!(cursor.selection(), 1..2);
    cursor.move_to(4, false);
    assert!(!cursor.has_selection());
}

#[test]
fn words_skip_spaces_and_punctuation() {
    let text = "hello, big world";
    assert_eq!(next_word(text, 0), 5);
    assert_eq!(next_word(text, 5), 10);
    assert_eq!(prev_word(text, text.len()), 11);
    assert_eq!(prev_word(text, 11), 7);
    assert_eq!(word_at(text, 8), 7..10);
    assert_eq!(word_at(text, text.len()), 11..16);
}

#[test]
fn clamp_snaps_to_char_boundaries() {
    let cursor = Cursor::span(99, 2);
    assert_eq!(cursor.clamp("中文"), Cursor::span(6, 0));
}
