//! Word boundaries of scripts written without spaces: Thai, Lao, Khmer and Myanmar.
//!
//! Finding them takes a dictionary per language, about 1.1 MB in all, so it is behind the
//! `word-break` feature; without it a paragraph has none and such text breaks between any two
//! characters when a line is full.

use std::rc::Rc;

/// Returns whether `c` belongs to a script written without spaces between words.
fn spaceless(c: char) -> bool {
    matches!(c as u32,
        // Thai and Lao.
        0x0E00..0x0F00
        // Myanmar and its extensions.
        | 0x1000..0x10A0 | 0xA9E0..0xAA00 | 0xAA60..0xAA80
        // Khmer.
        | 0x1780..0x1800 | 0x19E0..0x1A00)
}

/// The places where words of such scripts meet in a paragraph, as ascending byte offsets.
#[derive(Clone, Default)]
pub(super) struct Words(Option<Rc<[u32]>>);

impl Words {
    /// Returns whether a line may break at byte `at`.
    pub(super) fn breaks_at(&self, at: usize) -> bool {
        (self.0.as_deref()).is_some_and(|offsets| offsets.binary_search(&(at as u32)).is_ok())
    }

    /// Finds the word boundaries of `paragraph`; none for text without such scripts.
    pub(super) fn of(paragraph: &str) -> Words {
        // Every such character starts with one of these bytes in UTF-8: most text has neither.
        if !paragraph.bytes().any(|b| matches!(b, 0xE0 | 0xE1 | 0xEA))
            || !paragraph.chars().any(spaceless)
        {
            return Words(None);
        }
        Words(segment(paragraph))
    }
}

#[cfg(not(feature = "word-break"))]
fn segment(_paragraph: &str) -> Option<Rc<[u32]>> {
    None
}

/// Paragraphs remembered per thread, so that a paragraph shown every frame is segmented once.
#[cfg(feature = "word-break")]
const REMEMBERED: usize = 256;

#[cfg(feature = "word-break")]
fn segment(paragraph: &str) -> Option<Rc<[u32]>> {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use icu_segmenter::LineSegmenter;
    use icu_segmenter::options::LineBreakOptions;

    thread_local! {
        static SEGMENTER: icu_segmenter::LineSegmenterBorrowed<'static> =
            LineSegmenter::new_dictionary(LineBreakOptions::default());
        static KNOWN: RefCell<HashMap<Box<str>, Rc<[u32]>>> = RefCell::new(HashMap::new());
    }
    if let Some(known) = KNOWN.with_borrow(|known| known.get(paragraph).cloned()) {
        return Some(known);
    }
    // Only where both sides belong to such a script: every other break follows this module's
    // own rules.
    let between = |at: &usize| {
        let before = paragraph[..*at].chars().next_back();
        let after = paragraph[*at..].chars().next();
        before.is_some_and(spaceless) && after.is_some_and(spaceless)
    };
    let offsets: Rc<[u32]> = SEGMENTER.with(|segmenter| {
        (segmenter.segment_str(paragraph).filter(between).map(|at| at as u32)).collect()
    });
    KNOWN.with_borrow_mut(|known| {
        if known.len() >= REMEMBERED {
            known.clear();
        }
        known.insert(paragraph.into(), Rc::clone(&offsets));
    });
    Some(offsets)
}
