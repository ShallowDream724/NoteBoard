use std::borrow::Cow;
use std::ops::Range;

use ropey::RopeSlice;

use super::buffer::Buffer;
use super::syntax::{
    Mode, RowMode, Syntax, Tone, directive_delimiter, fence_delimiter, highlights,
};

pub(super) struct Pair {
    pub token: Range<usize>,
    pub partner: Option<Range<usize>>,
}

fn prefix(buffer: &Buffer, line: usize) -> Cow<'_, str> {
    row_prefix(buffer.rope().line(line))
}

fn row_prefix(row: RopeSlice<'_>) -> Cow<'_, str> {
    if let Some(text) = row.as_str() {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(row.chars().take(256).collect())
    }
}

fn heading(text: &str) -> Option<usize> {
    let text = text.trim_start_matches(' ');
    let count = text.bytes().take_while(|&b| b == b'#').count();
    ((1..=6).contains(&count) && text[count..].starts_with([' ', '\t'])).then_some(count)
}

pub(super) fn foldable(syntax: &Syntax, line: usize, text: &str) -> bool {
    let row = syntax.row(line);
    let markdown = matches!(row, RowMode::Lex(Mode::Markdown));
    syntax.fence_open(line)
        || (matches!(row, RowMode::Lex(Mode::Python)) && python_suite(text))
        || (markdown
            && (heading(text).is_some()
                || directive_delimiter(text).is_some_and(|(_, _, label)| !label.is_empty())))
        || (!matches!(row, RowMode::Lex(Mode::Plain)) && trailing_brace(text).is_some())
}

fn python_suite(text: &str) -> bool {
    let line = text.trim();
    let keyword = line
        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
        .next();
    if !matches!(
        keyword,
        Some(
            "def"
                | "class"
                | "async"
                | "if"
                | "elif"
                | "else"
                | "for"
                | "while"
                | "try"
                | "except"
                | "finally"
                | "with"
                | "match"
                | "case"
        )
    ) {
        return false;
    }
    if let Some(hash) = line.find('#') {
        // A quoted '#' can occur in the condition before a real trailing comment.
        for (span, tone) in highlights(RowMode::Lex(Mode::Python), line) {
            if span.start >= hash && tone == Tone::Comment {
                return line[..span.start].trim_end().ends_with(':');
            }
        }
    }
    line.ends_with(':')
}

fn indent_columns(line: &str) -> usize {
    line.bytes()
        .take_while(|byte| matches!(byte, b' ' | b'\t'))
        .fold(0, |width, byte| {
            if byte == b'\t' {
                (width / 8 + 1) * 8
            } else {
                width + 1
            }
        })
}

fn trailing_brace(text: &str) -> Option<usize> {
    let trimmed = text.trim_end();
    trimmed
        .ends_with(['{', '[', '('])
        .then(|| trimmed.len() - 1)
}

pub(super) fn fold_end(buffer: &Buffer, syntax: &Syntax, line: usize) -> Option<usize> {
    let text = prefix(buffer, line);
    if syntax.fence_open(line) {
        return code_fence_partner(buffer, syntax, line).map(|row| row + 1);
    }
    if matches!(syntax.row(line), RowMode::Lex(Mode::Python)) && python_suite(&text) {
        let base = indent_columns(&text);
        let mut end = None;
        for (offset, row) in buffer.rope().lines_at(line + 1).enumerate() {
            let row = row_prefix(row);
            if row.trim().is_empty() {
                continue;
            }
            if indent_columns(&row) <= base {
                break;
            }
            end = Some(line + offset + 2);
        }
        return end;
    }
    if matches!(syntax.row(line), RowMode::Lex(Mode::Markdown)) {
        if let Some(level) = heading(&text) {
            let stop = forward_markdown(buffer, line + 1)
                .find(|(_, row)| heading(row).is_some_and(|depth| depth <= level))
                .map_or(buffer.line_count(), |(row, _)| row);
            return (stop > line + 1).then_some(stop);
        }
        if let Some((indent, width, label)) = directive_delimiter(&text)
            && !label.is_empty()
        {
            return directive_partner(buffer, syntax, line, indent, width, false)
                .map(|row| row + 1);
        }
    }
    let byte = trailing_brace(&text)?;
    let end = bracket_partner(buffer, buffer.line_start(line) + byte)?;
    let last = buffer.line(end);
    (last > line).then_some(last + 1)
}

fn forward_markdown(buffer: &Buffer, from: usize) -> impl Iterator<Item = (usize, Cow<'_, str>)> {
    let mut fence = None;
    buffer
        .rope()
        .lines_at(from)
        .enumerate()
        .filter_map(move |(offset, row)| {
            let row = row_prefix(row);
            if let Some((marker, length, rest)) = fence_delimiter(&row) {
                if let Some((open, count)) = fence {
                    if open == marker && length >= count && rest.trim().is_empty() {
                        fence = None;
                    }
                } else if marker != b'`' || !rest.contains('`') {
                    fence = Some((marker, length));
                }
                return None;
            }
            fence.is_none().then_some((from + offset, row))
        })
}

pub(super) fn directive_partner(
    buffer: &Buffer,
    syntax: &Syntax,
    line: usize,
    indent: usize,
    width: usize,
    closing: bool,
) -> Option<usize> {
    let mut depth = 0_usize;
    let mut matching = |row, text: Cow<'_, str>| {
        let (other_indent, other_width, label) = directive_delimiter(&text)?;
        if other_indent != indent || other_width != width {
            return None;
        }
        if label.is_empty() == closing {
            depth += 1;
        } else if depth == 0 {
            return Some(row);
        } else {
            depth -= 1;
        }
        None
    };
    if closing {
        (0..line)
            .rev()
            .zip(buffer.rope().lines_at(line).reversed())
            .filter(|(row, _)| matches!(syntax.row(*row), RowMode::Lex(Mode::Markdown)))
            .find_map(|(row, text)| matching(row, row_prefix(text)))
    } else {
        forward_markdown(buffer, line + 1).find_map(|(row, text)| matching(row, text))
    }
}

fn code_fence_partner(buffer: &Buffer, syntax: &Syntax, line: usize) -> Option<usize> {
    if let Some(other) = syntax.indexed_code_fence_partner(line) {
        return Some(other);
    }
    if !syntax.fence_open(line) {
        return None;
    }
    let (marker, width, _) = fence_delimiter(&prefix(buffer, line))?;
    let offset = buffer.rope().lines_at(line + 1).position(|row| {
        fence_delimiter(&row_prefix(row))
            .is_some_and(|(m, n, rest)| m == marker && n >= width && rest.trim().is_empty())
    })?;
    Some(line + 1 + offset)
}

fn code_fence_token(buffer: &Buffer, line: usize) -> Option<Range<usize>> {
    let text = prefix(buffer, line);
    let (_, width, _) = fence_delimiter(&text)?;
    let start = buffer.line_start(line) + text.len() - text.trim_start_matches(' ').len();
    Some(start..start + width)
}

pub(super) fn match_at(buffer: &Buffer, syntax: &Syntax) -> Option<Pair> {
    let selection = buffer.selection().range();
    let byte = buffer.caret();
    let line = buffer.line(selection.start);
    let start = buffer.line_start(line);
    let touches = |token: &Range<usize>| {
        (selection.is_empty() && (token.start..=token.end).contains(&byte)) || selection == *token
    };
    match syntax.row(line) {
        RowMode::Fence => {
            let token = code_fence_token(buffer, line)?;
            return touches(&token).then(|| Pair {
                token,
                partner: code_fence_partner(buffer, syntax, line)
                    .and_then(|other| code_fence_token(buffer, other)),
            });
        }
        RowMode::Lex(Mode::Markdown) => {
            if let Some((indent, width, label)) = directive_delimiter(&prefix(buffer, line)) {
                let from = start + indent;
                let token = from..from + width;
                if touches(&token) {
                    let partner =
                        directive_partner(buffer, syntax, line, indent, width, label.is_empty())
                            .map(|other| buffer.line_start(other) + indent)
                            .map(|from| from..from + width);
                    return Some(Pair { token, partner });
                }
            }
        }
        RowMode::Lex(_) => {}
    }
    let candidates = [byte.checked_sub(1), Some(selection.start)];
    for at in candidates.into_iter().flatten() {
        if at >= buffer.len() || (!selection.is_empty() && selection != (at..at + 1)) {
            continue;
        }
        if bracket(buffer.rope().byte(at) as char).is_none() || escaped(buffer, at) {
            continue;
        }
        let row = buffer.line(at);
        if matches!(syntax.row(row), RowMode::Lex(Mode::Markdown)) {
            let text = prefix(buffer, row);
            let offset = at - buffer.line_start(row);
            if offset <= text.len() && in_inline_literal(&text[..offset]) {
                continue;
            }
        }
        let partner = bracket_partner(buffer, at).map(|other| other..other + 1);
        return Some(Pair {
            token: at..at + 1,
            partner,
        });
    }
    None
}

pub(super) fn in_inline_literal(text: &str) -> bool {
    let mut code = None;
    let mut math = None;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if code.is_none() && math.is_none() && bytes.get(i + 1) == Some(&b'(') => {
                math = Some(0);
                i += 2;
            }
            b'\\' if math == Some(0) && bytes.get(i + 1) == Some(&b')') => {
                math = None;
                i += 2;
            }
            b'\\' => i += 2,
            b'`' if math.is_none() => {
                let n = bytes[i..].iter().take_while(|&&b| b == b'`').count();
                if code.is_none() {
                    code = Some(n);
                } else if code == Some(n) {
                    code = None;
                }
                i += n;
            }
            b'$' if code.is_none() => {
                let n = bytes[i..].iter().take_while(|&&b| b == b'$').count();
                if math.is_none() {
                    math = Some(n);
                } else if math == Some(n) {
                    math = None;
                }
                i += n;
            }
            _ => i += 1,
        }
    }
    code.is_some() || math.is_some()
}

pub(super) fn enclosing_range(buffer: &Buffer, selection: Range<usize>) -> Option<Range<usize>> {
    let rope = buffer.rope();
    let mut byte = selection.start;
    let mut characters = rope.chars_at(rope.byte_to_char(byte));
    let mut probes = 0;
    while selection.start - byte < 32 * 1024 {
        let character = characters.prev()?;
        byte -= character.len_utf8();
        if bracket(character).is_some_and(|(_, opens)| opens) && !escaped(buffer, byte) {
            if let Some(end) = bracket_partner(buffer, byte)
                && end + 1 >= selection.end
            {
                return Some(byte..end + 1);
            }
            probes += 1;
            if probes == 32 {
                break;
            }
        }
    }
    None
}

pub(super) fn all_folds(buffer: &Buffer, syntax: &Syntax) -> Vec<Range<usize>> {
    let markdown = matches!(syntax.row(0), RowMode::Lex(Mode::Markdown) | RowMode::Fence);
    let plain = matches!(syntax.row(0), RowMode::Lex(Mode::Plain));
    if plain {
        return Vec::new();
    }
    let mut folds = Vec::new();
    let mut headings = Vec::<(usize, usize)>::new();
    let mut directives = Vec::<(usize, usize)>::new();
    let mut fence = None;
    let mut brackets = Vec::<(char, usize, bool)>::new();
    for (line, row) in buffer.rope().lines().enumerate() {
        let text = row_prefix(row);
        if markdown {
            if let Some((marker, width, tail)) = fence_delimiter(&text) {
                if let Some((open, style, minimum)) = fence {
                    if style == marker && width >= minimum && tail.trim().is_empty() {
                        folds.push(open + 1..line + 1);
                        fence = None;
                    }
                } else {
                    fence = Some((line, marker, width));
                }
                continue;
            }
            if fence.is_some() {
                continue;
            }
            if let Some(level) = heading(&text) {
                while headings
                    .last()
                    .is_some_and(|(previous, _)| *previous >= level)
                {
                    let (_, header) = headings.pop().unwrap();
                    folds.push(header + 1..line);
                }
                headings.push((level, line));
            } else if let Some((_, width, label)) = directive_delimiter(&text) {
                if label.is_empty() {
                    if directives
                        .last()
                        .is_some_and(|(minimum, _)| *minimum <= width)
                    {
                        let (_, open) = directives.pop().unwrap();
                        folds.push(open + 1..line + 1);
                    }
                } else {
                    directives.push((width, line));
                }
            }
            continue;
        }
        let last = trailing_brace(&text);
        let spans = highlights(syntax.row(line), &text);
        let mut excluded = spans
            .iter()
            .filter(|(_, tone)| matches!(tone, Tone::String | Tone::Comment))
            .peekable();
        for (offset, character) in text.char_indices() {
            let Some((expected, opens)) = bracket(character) else {
                continue;
            };
            while excluded.peek().is_some_and(|(span, _)| span.end <= offset) {
                excluded.next();
            }
            if excluded
                .peek()
                .is_some_and(|(span, _)| span.contains(&offset))
            {
                continue;
            }
            if opens {
                brackets.push((expected, line, last == Some(offset)));
            } else if brackets
                .last()
                .is_some_and(|(expected, _, _)| *expected == character)
            {
                let (_, open, at_end) = brackets.pop().unwrap();
                if at_end && open < line {
                    folds.push(open + 1..line + 1);
                }
            }
        }
    }
    folds.extend(
        headings
            .into_iter()
            .map(|(_, line)| line + 1..buffer.line_count()),
    );
    folds.retain(|range| !range.is_empty());
    folds.sort_unstable_by_key(|range| (range.start, std::cmp::Reverse(range.end)));
    let mut visible = Vec::<Range<usize>>::new();
    for range in folds {
        if visible.last().is_none_or(|last| last.end < range.start) {
            visible.push(range);
        }
    }
    visible
}

fn bracket(c: char) -> Option<(char, bool)> {
    Some(match c {
        '(' => (')', true),
        ')' => ('(', false),
        '[' => (']', true),
        ']' => ('[', false),
        '{' => ('}', true),
        '}' => ('{', false),
        _ => return None,
    })
}

fn escaped(buffer: &Buffer, at: usize) -> bool {
    let mut before = at;
    while before > 0 && buffer.rope().byte(before - 1) == b'\\' {
        before -= 1;
    }
    (at - before) % 2 != 0
}

fn bracket_partner(buffer: &Buffer, at: usize) -> Option<usize> {
    let rope = buffer.rope();
    let (first, forward) = bracket(rope.byte(at) as char)?;
    let mut expected = vec![first];
    let mut byte = at + usize::from(forward);
    let mut chars = rope.chars_at(rope.byte_to_char(byte));
    let mut quote = None;
    while byte.abs_diff(at) < 196_608 {
        let next = if forward {
            chars.next()?
        } else {
            chars.prev()?
        };
        if !forward {
            byte -= next.len_utf8();
        }
        let index = byte;
        if forward {
            byte += next.len_utf8();
        }
        if matches!(next, '\n' | '\r') {
            quote = None;
        } else if matches!(next, '"' | '`') && !escaped(buffer, index) {
            if quote == Some(next) {
                quote = None;
            } else if quote.is_none() {
                quote = Some(next);
            }
        } else if quote.is_none()
            && let Some((partner, opens)) = bracket(next)
            && !escaped(buffer, index)
        {
            if opens == forward {
                expected.push(partner);
            } else if expected.pop() != Some(next) {
                return None;
            } else if expected.is_empty() {
                return Some(index);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_suites_fold_inside_markdown_without_absorbing_the_next_block() {
        let raw = "```py\ndef run():  # comment\n    if tag == 'a#b':\n        work()\n\n    more()\n\nnext_item()\n```";
        let buffer = Buffer::new(raw);
        let mut syntax = Syntax::new();
        syntax.advance(buffer.rope(), buffer.line_count());
        assert!(foldable(&syntax, 1, "def run():  # comment"));
        assert_eq!(fold_end(&buffer, &syntax, 1), Some(6));
        assert_eq!(fold_end(&buffer, &syntax, 2), Some(4));
        assert!(!python_suite("if x: work() # end"));
    }

    #[test]
    fn matches_nested_directive_and_brackets_without_fence_delimiters() {
        let raw =
            "::: fold \"外层\"\n~~~text\n:::\n~~~\n::: tip\n\\color[#def]{内容 [内]}\n:::\n:::";
        let mut buffer = Buffer::new(raw);
        let mut syntax = Syntax::new();
        assert!(!syntax.advance(buffer.rope(), buffer.line_count()));
        buffer.move_to(3, false);
        let pair = match_at(&buffer, &syntax).unwrap();
        assert_eq!(pair.partner, Some(raw.len() - 3..raw.len()));
        assert_eq!(fold_end(&buffer, &syntax, 0), Some(8));
        let brace = raw.find("{内容").unwrap();
        buffer.move_to(brace + 1, false);
        let pair = match_at(&buffer, &syntax).unwrap();
        assert_eq!(pair.partner, raw.find("}\n").map(|end| end..end + 1));
    }

    #[test]
    fn matches_the_full_width_of_nested_nb_and_markdown_fences() {
        let raw = ":::: fold \"内容\"\n  ::: tip\n  ~~~~js\n~~~\n  ~~~~~\n  :::\n::::";
        let mut buffer = Buffer::new(raw);
        let mut syntax = Syntax::new();
        assert!(!syntax.advance(buffer.rope(), 3));
        let fence = raw.find("~~~~js").unwrap();
        let closer = raw.find("~~~~~\n").unwrap();
        let outer = raw.len() - 4;
        let inner = raw.rfind(":::\n").unwrap();
        buffer.move_to(fence + 2, false);
        assert_eq!(
            match_at(&buffer, &syntax).unwrap().partner,
            Some(closer..closer + 5)
        );

        assert!(!syntax.advance(buffer.rope(), buffer.line_count()));
        for (range, partner) in [
            (0..4, outer..outer + 4),
            (
                inner..inner + 3,
                raw.find("::: tip").unwrap()..raw.find("::: tip").unwrap() + 3,
            ),
            (closer..closer + 5, fence..fence + 4),
        ] {
            buffer.select(range.start, range.end);
            let pair = match_at(&buffer, &syntax).unwrap();
            assert_eq!(pair.token, range);
            assert_eq!(pair.partner, Some(partner));
        }
        assert_eq!(fold_end(&buffer, &syntax, 0), Some(7));
        assert_eq!(fold_end(&buffer, &syntax, 2), Some(5));
    }
}
