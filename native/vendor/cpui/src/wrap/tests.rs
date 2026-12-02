use super::*;

/// Every character, spaces included, is 10 pixels wide.
fn w(s: &str) -> f32 {
    s.chars().count() as f32 * 10.0
}

fn lines(text: &str, width: f32) -> Vec<&str> {
    let mut out = Vec::new();
    break_lines(text, width, w, |r| out.push(&text[r]));
    out
}

#[test]
fn latin_breaks_at_spaces_and_trims_trailing_space() {
    assert_eq!(lines("hello world foo", 120.0), ["hello world", "foo"]);
    assert_eq!(lines("hello world foo", 50.0), ["hello", "world", "foo"]);
}

#[test]
fn cjk_breaks_between_characters() {
    assert_eq!(
        lines("只画看得见的部分", 30.0),
        ["只画看", "得见的", "部分"]
    );
}

#[test]
fn closing_punctuation_never_starts_a_line() {
    // "，" cannot start a line, so "吗" moves down with it.
    assert_eq!(lines("你好吗，世界", 30.0), ["你好", "吗，世", "界"]);
    assert_eq!(lines("（括号）里", 30.0), ["（括", "号）里"]);
}

#[test]
fn opening_bracket_never_ends_a_line() {
    // "「" cannot end a line, so it moves down with "三".
    assert_eq!(lines("一二「三四」", 30.0), ["一二", "「三", "四」"]);
}

#[test]
fn mixed_latin_and_cjk() {
    assert_eq!(lines("CPU合成", 30.0), ["CPU", "合成"]);
    assert_eq!(lines("用 Rust 写", 40.0), ["用", "Rust", "写"]);
}

#[test]
fn newline_forces_a_break() {
    assert_eq!(lines("第一行\n第二行", 1000.0), ["第一行", "第二行"]);
    assert_eq!(lines("a\n\nb", 1000.0), ["a", "", "b"]);
}

#[test]
fn too_long_unit_is_split_by_grapheme() {
    assert_eq!(lines("abcdefgh", 30.0), ["abc", "def", "gh"]);
}

#[test]
fn graphemes_are_never_split() {
    let text = "👍🏽👍🏽👍🏽";
    let got = lines(text, 10.0);
    assert!(
        got.iter().all(|l| l.graphemes(true).count() <= 1),
        "{got:?}"
    );
}

#[test]
fn truncate_keeps_whole_graphemes_and_drops_trailing_spaces() {
    assert_eq!(truncate("abcdef", 30.0, w), 3);
    assert_eq!(truncate("ab cdef", 30.0, w), 2);
    assert_eq!(truncate("中文字", 25.0, w), "中文".len());
    assert_eq!(truncate("👍🏽x", 5.0, w), 0);
}

#[test]
fn measure_reports_single_line_and_widest_unit() {
    assert_eq!(measure("hello world", w), (110.0, 50.0));
    assert_eq!(measure("中文，你好", w), (50.0, 20.0));
    assert_eq!(measure("ab\ncdef", w), (40.0, 40.0));
}

#[test]
fn leading_spaces_stay_with_the_first_word() {
    // No line of only spaces.
    assert_eq!(lines("    hiya", 80.0), ["    hiya"]);
    // The indent stays with the first character; the rest splits by grapheme.
    assert_eq!(lines("    hiya", 60.0), ["    hi", "ya"]);
    // Later breaks are at spaces.
    assert_eq!(lines("  ab cd", 50.0), ["  ab", "cd"]);
}

#[test]
fn the_minimum_width_includes_the_indent() {
    assert_eq!(measure("    hiya", w), (80.0, 80.0));
    assert_eq!(measure("  ab cdef", w), (90.0, 40.0));
    // Wrapping at the minimum width adds no empty line.
    let (_, min) = measure("    hiya", w);
    assert_eq!(lines("    hiya", min), ["    hiya"]);
}

/// Like [`w`], but "）（" squeezes by 5 pixels, as in the renderer.
fn squeezed(s: &str) -> f32 {
    w(s) - s.matches("）（").count() as f32 * 5.0
}

#[test]
fn punctuation_squeezed_across_units_counts_once_joined() {
    // 20 each apart, but joined they fit in 35.
    let text = "甲）（乙";
    let mut out = Vec::new();
    break_lines(text, 35.0, squeezed, |r| out.push(&text[r]));
    assert_eq!(out, [text]);
    assert_eq!(measure(text, squeezed).0, 35.0);
    assert_eq!(truncate(text, 35.0, squeezed), text.len());
    // A break at the seam does not carry the squeeze over.
    let mut out = Vec::new();
    break_lines(text, 30.0, squeezed, |r| out.push(&text[r]));
    assert_eq!(out, ["甲）", "（乙"]);
}

/// Thai, Lao, Khmer and Myanmar have no spaces: lines break between their words.
#[cfg(feature = "word-break")]
#[test]
fn scripts_without_spaces_break_between_words() {
    let words = |text| -> Vec<&str> { units(text).map(|r| &text[r]).collect() };
    assert_eq!(words("สวัสดีครับ"), ["สวัสดี", "ครับ"]);
    assert_eq!(words("ສະບາຍດີພາສາລາວ"), ["ສະບາຍດີ", "ພາສາ", "ລາວ"]);
    assert_eq!(words("ភាសាខ្មែរជា").len(), 2);
    assert_eq!(words("မြန်မာဘာသာစကား").len(), 2);
    // Beside other text the usual rules hold: a space ends a word, and nothing else changes.
    assert_eq!(
        words("hello สวัสดีครับ world"),
        ["hello ", "สวัสดี", "ครับ ", "world"]
    );
    assert_eq!(words("只画看"), ["只", "画", "看"]);
    // A line holds whole words, where it would otherwise fill up to the last character.
    assert_eq!(lines("สวัสดีครับ", 70.0), ["สวัสดี", "ครับ"]);
}

/// Without the dictionaries such text is one unbreakable run, split wherever a line is full.
#[cfg(not(feature = "word-break"))]
#[test]
fn scripts_without_spaces_split_anywhere_without_the_feature() {
    assert_eq!(units("สวัสดีครับ").count(), 1);
}

/// Random edits wrapped again incrementally give the lines of wrapping from scratch.
#[test]
fn rewrapping_after_edits_matches_wrapping_from_scratch() {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let pieces = [
        "a",
        "word ",
        "  ",
        "\n",
        "\n\n",
        "长文字",
        "，",
        "é",
        "x y z ",
        "🙂",
    ];
    let piece = |next: &mut dyn FnMut(usize) -> usize| pieces[next(pieces.len())];
    for _ in 0..200 {
        let width = 20.0 + next(12) as f32 * 10.0;
        let mut text: String = (0..next(30)).map(|_| piece(&mut next)).collect();
        let (mut wrapped, mut kept) = (Wrapped::default(), Vec::new());
        for _ in 0..20 {
            let at = |next: &mut dyn FnMut(usize) -> usize, text: &str| {
                let mut i = next(text.len() + 1);
                while !text.is_char_boundary(i) {
                    i -= 1;
                }
                i
            };
            let a = at(&mut next, &text);
            let b = at(&mut next, &text).max(a);
            let inserted: String = (0..next(4)).map(|_| piece(&mut next)).collect();
            text.replace_range(a..b, &inserted);
            wrapped.rewrap(&text, width, (0, 0), w, &mut kept);
            let mut fresh = Vec::new();
            break_lines(&text, width, w, |r| fresh.push((r.start, r.end)));
            assert_eq!(kept, fresh, "{text:?} at {width}");
        }
    }
}
