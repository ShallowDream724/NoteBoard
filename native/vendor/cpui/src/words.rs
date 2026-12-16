//! Pointer selection shared by native fields and custom document canvases.

use icu_segmenter::{WordSegmenter, WordSegmenterBorrowed};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

thread_local! {
    static WORDS: WordSegmenterBorrowed<'static> = WordSegmenter::new_dictionary(Default::default());
}

/// UTF-8 byte range containing the pointed character, or the last one at EOF.
/// Keep the dictionary search local even on a single enormous unbroken line.
pub fn at(text: &str, byte: usize) -> Range<usize> {
    if text.is_empty() {
        return 0..0;
    }
    let at = text.floor_char_boundary(byte.min(text.len() - 1));
    let ascii_word = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
    let raw = text.as_bytes();
    if ascii_word(&raw[at]) {
        let left = raw[..at]
            .iter()
            .rposition(|b| !ascii_word(b))
            .map_or(0, |i| i + 1);
        let right = raw[at..]
            .iter()
            .position(|b| !ascii_word(b))
            .map_or(text.len(), |i| at + i);
        // Let Unicode rules handle accents, apostrophes and mixed alphabets.
        if (left == 0 || raw[left - 1].is_ascii() && raw[left - 1] != b'\'')
            && (right == raw.len() || raw[right].is_ascii() && raw[right] != b'\'')
        {
            return left..right;
        }
    }
    let start = text.ceil_char_boundary(at.saturating_sub(384));
    let end = text.floor_char_boundary((at + 384).min(text.len()));
    let context = &text[start..end];
    let mut left = start;
    let mut right = end;
    WORDS.with(|words| {
        for boundary in words.segment_str(context) {
            if start + boundary > at {
                right = start + boundary;
                break;
            }
            left = start + boundary;
        }
    });
    // The local window may cut through a very long grapheme or identifier.
    if (left == start && start > 0) || (right == end && end < text.len()) {
        return text
            .split_word_bound_indices()
            .find(|(i, s)| i + s.len() > at)
            .map_or(left..right, |(i, s)| i..i + s.len());
    }
    left..right
}
