use std::{borrow::Cow, fmt, ops::Range};

const MAX_UNITS: usize = 8 * 1024 * 1024;
const MAX_ROWS: usize = 200_000;
const MAX_COLUMNS: usize = 10_000;
const MAX_FIELDS: usize = 4_000_000;
const MAX_WINDOW_UNITS: usize = 256 * 1024;
const MAX_PREVIEW_UNITS: usize = 256;

#[derive(Clone, Copy)]
pub enum Delimiter {
    Comma,
    Tab,
}

impl Delimiter {
    pub fn from_marker(marker: &str) -> Option<Self> {
        match marker {
            "," => Some(Self::Comma),
            "\t" => Some(Self::Tab),
            _ => None,
        }
    }

    fn byte(self) -> u8 {
        match self {
            Self::Comma => b',',
            Self::Tab => b'\t',
        }
    }
}

#[derive(Clone, Copy)]
pub struct Summary {
    pub rows: usize,
    pub columns: usize,
    pub ragged_rows: usize,
}

pub struct DelimitedTable {
    source: String,
    delimiter: u8,
    records: Vec<Record>,
    summary: Summary,
}

#[derive(Clone, Copy)]
struct Record {
    start: u32,
    end: u32,
    line: u32,
    columns: u32,
}

pub struct Cell<'a> {
    pub text: Cow<'a, str>,
    pub truncated: bool,
    pub missing: bool,
}

pub struct WindowRow<'a> {
    pub source_line: u32,
    pub cells: Vec<Cell<'a>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ParseError {
    Limit(&'static str),
    Syntax { line: u32, message: &'static str },
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Limit(message) => write!(f, "{message}，无法打开表格视图。请查看源码。"),
            Self::Syntax { line, message } => write!(f, "第 {line} 行{message}。请查看源码。"),
        }
    }
}

impl std::error::Error for ParseError {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Start,
    Plain,
    Quoted,
    Closed,
}

impl DelimitedTable {
    /// Index offsets into the original source. Opening a table never changes the source.
    pub fn open(source: String, delimiter: Delimiter) -> Result<Self, ParseError> {
        if source.len() > MAX_UNITS.saturating_mul(3)
            || (source.len() > MAX_UNITS && source.encode_utf16().count() > MAX_UNITS)
        {
            return Err(ParseError::Limit("文本过大"));
        }
        let delimiter = delimiter.byte();
        let bytes = source.as_bytes();
        let first = source.len() - source.strip_prefix('\u{feff}').unwrap_or(&source).len();
        let mut records = Vec::new();
        let mut columns = 0;
        let mut fields = 0;
        let mut finish = |start: usize, end: usize, line, count: usize| {
            if records.len() >= MAX_ROWS {
                return Err(ParseError::Limit("记录过多"));
            }
            fields += count;
            if fields > MAX_FIELDS {
                return Err(ParseError::Limit("字段过多"));
            }
            columns = columns.max(count);
            records.push(Record {
                start: start as u32,
                end: end as u32,
                line,
                columns: count as u32,
            });
            Ok(())
        };
        let mut start = first;
        let mut at = first;
        let mut line = 1;
        let mut record_line = line;
        let mut count = 1;
        let mut field = Field::Start;
        while at < bytes.len() {
            let byte = bytes[at];
            let ending = byte == b'\r' || byte == b'\n';
            if field == Field::Quoted {
                if byte == b'"' {
                    if bytes.get(at + 1) == Some(&b'"') {
                        at += 1;
                    } else {
                        field = Field::Closed;
                    }
                }
            } else if byte == delimiter {
                count += 1;
                if count > MAX_COLUMNS {
                    return Err(ParseError::Limit("列数过多"));
                }
                field = Field::Start;
            } else if ending {
                finish(start, at, record_line, count)?;
                start = at + ending_len(bytes, at);
                record_line = line + 1;
                count = 1;
                field = Field::Start;
            } else if byte == b'"' {
                if field != Field::Start {
                    return Err(ParseError::Syntax {
                        line,
                        message: "包含未转义的引号",
                    });
                }
                field = Field::Quoted;
            } else if field == Field::Closed {
                return Err(ParseError::Syntax {
                    line,
                    message: "的引号后存在多余字符",
                });
            } else {
                field = Field::Plain;
            }
            if ending {
                at += ending_len(bytes, at);
                line += 1;
            } else {
                at += 1;
            }
        }
        if field == Field::Quoted {
            return Err(ParseError::Syntax {
                line: record_line,
                message: "的引号未闭合",
            });
        }
        if start < bytes.len() {
            finish(start, bytes.len(), record_line, count)?;
        }
        let summary = Summary {
            rows: records.len(),
            columns,
            ragged_rows: records
                .iter()
                .filter(|record| record.columns as usize != columns)
                .count(),
        };
        Ok(Self {
            source,
            delimiter,
            records,
            summary,
        })
    }

    pub fn summary(&self) -> Summary {
        self.summary
    }

    pub fn source_line(&self, row: usize) -> Option<u32> {
        Some(self.records.get(row)?.line)
    }

    /// All authored fields of a record, without the preview window's truncation.
    pub fn row_values(&self, row: usize) -> Option<impl Iterator<Item = Cow<'_, str>>> {
        Some(
            self.fields(*self.records.get(row)?)
                .map(|field| decode(field, usize::MAX).text),
        )
    }

    pub fn window(&self, rows: Range<usize>, columns: Range<usize>) -> Vec<WindowRow<'_>> {
        let rows = bounded(rows, self.summary.rows, 128);
        let columns = bounded(columns, self.summary.columns, 64);
        let units = MAX_PREVIEW_UNITS.min(MAX_WINDOW_UNITS / (rows.len() * columns.len()).max(1));
        rows.map(|row| {
            let record = self.records[row];
            let mut fields = self.fields(record).skip(columns.start);
            let cells = columns
                .clone()
                .map(|_| match fields.next() {
                    Some(text) => decode(text, units),
                    None => missing(),
                })
                .collect();
            WindowRow {
                source_line: record.line,
                cells,
            }
        })
        .collect()
    }

    pub fn cell(&self, row: usize, column: usize) -> Option<Cell<'_>> {
        let record = *self.records.get(row)?;
        if column >= self.summary.columns {
            return None;
        }
        if column >= record.columns as usize {
            return Some(missing());
        }
        self.fields(record)
            .nth(column)
            .map(|s| decode(s, usize::MAX))
    }

    fn fields(&self, record: Record) -> impl Iterator<Item = &str> {
        let content = &self.source[record.start as usize..record.end as usize];
        let mut remaining = Some(content);
        std::iter::from_fn(move || {
            let text = remaining?;
            let bytes = text.as_bytes();
            let at = if bytes.first() == Some(&b'"') {
                let mut at = 1;
                // The row index already validated the quoting.
                while let Some(next) = bytes[at..].iter().position(|&byte| byte == b'"') {
                    at += next + 1;
                    if bytes.get(at) != Some(&b'"') {
                        break;
                    }
                    at += 1;
                }
                at
            } else {
                bytes
                    .iter()
                    .position(|&byte| byte == self.delimiter)
                    .unwrap_or(bytes.len())
            };
            remaining = text.get((at + 1)..);
            Some(&text[..at])
        })
    }
}

fn ending_len(bytes: &[u8], at: usize) -> usize {
    if bytes[at] == b'\r' && bytes.get(at + 1) == Some(&b'\n') {
        2
    } else {
        1
    }
}

fn bounded(range: Range<usize>, count: usize, limit: usize) -> Range<usize> {
    let start = range.start.min(count);
    start..range.end.clamp(start, count.min(start + limit))
}

fn missing() -> Cell<'static> {
    Cell {
        text: Cow::Borrowed(""),
        truncated: false,
        missing: true,
    }
}

fn decode(raw: &str, units: usize) -> Cell<'_> {
    let quoted = raw.starts_with('"');
    let text = if quoted { &raw[1..raw.len() - 1] } else { raw };
    let mut size = 0;
    let mut chars = text.char_indices();
    let mut end = text.len();
    if units != usize::MAX {
        while let Some((at, c)) = chars.next() {
            size += c.len_utf16();
            if size > units {
                end = at;
                break;
            }
            if quoted && c == '"' {
                chars.next();
            }
        }
    }
    let prefix = &text[..end];
    let text = if quoted && prefix.contains('"') {
        Cow::Owned(prefix.replace("\"\"", "\""))
    } else {
        Cow::Borrowed(prefix)
    };
    Cell {
        text,
        truncated: end < raw.len() - usize::from(quoted) * 2,
        missing: false,
    }
}

pub fn column_label(column: usize) -> String {
    let mut digits = Vec::new();
    let mut at = column.saturating_add(1);
    while at > 0 {
        at -= 1;
        digits.push(char::from(b'A' + (at % 26) as u8));
        at /= 26;
    }
    digits.into_iter().rev().collect()
}

pub fn parse_address(address: &str) -> Option<(usize, usize)> {
    let address = address.trim();
    let letters = address.bytes().take_while(u8::is_ascii_alphabetic).count();
    let (letters, digits) = address.split_at(letters);
    if !(1..=4).contains(&letters.len())
        || !(1..=7).contains(&digits.len())
        || digits.starts_with('0')
        || !digits.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let column = letters.bytes().fold(0, |column, letter| {
        column * 26 + usize::from(letter.to_ascii_uppercase() - b'A' + 1)
    });
    Some((digits.parse::<usize>().ok()? - 1, column - 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_records_keep_source_lines_and_distinguish_missing_from_empty() {
        let input = "\u{feff}name,raw,\r\n中文,\"a\r\nb\n\"\"c\"\"\"\rdelta,,終\n";
        let table = DelimitedTable::open(input.into(), Delimiter::Comma).unwrap();
        let summary = table.summary();
        assert_eq!(
            (summary.rows, summary.columns, summary.ragged_rows),
            (3, 3, 1)
        );
        assert_eq!(table.source_line(0), Some(1));
        assert_eq!(table.source_line(1), Some(2));
        assert_eq!(table.source_line(2), Some(5));
        let rows = table.window(0..4, 1..3);
        assert_eq!(rows[0].cells[0].text, "raw");
        assert!(rows[0].cells[1].text.is_empty());
        assert!(!rows[0].cells[1].missing);
        assert_eq!(rows[1].cells[0].text, "a\r\nb\n\"c\"");
        assert!(rows[1].cells[1].missing);
        assert_eq!(rows[2].cells[1].text, "終");
    }

    #[test]
    fn tsv_quoting_and_unicode_excerpt_preserve_the_full_cell() {
        let text = "\t".repeat(255) + "🐱\t後";
        let input = format!("\"{text}\"\t\n");
        let delimiter = Delimiter::from_marker("\t").unwrap();
        let table = DelimitedTable::open(input, delimiter).unwrap();
        let rows = table.window(0..1, 0..2);
        assert!(rows[0].cells[0].truncated);
        assert_eq!(rows[0].cells[0].text, "\t".repeat(255));
        assert!(rows[0].cells[1].text.is_empty());
        assert_eq!(table.cell(0, 0).unwrap().text, text);
    }

    #[test]
    fn malformed_records_and_column_overflow_are_reported() {
        for (source, expected) in [
            ("first,ok\r\na,\"bad", 2),
            ("a,\"good\"x", 1),
            ("good,b\"ad", 1),
        ] {
            assert!(matches!(
                DelimitedTable::open(source.into(), Delimiter::Comma),
                Err(ParseError::Syntax { line, .. }) if line == expected
            ));
        }
        assert!(matches!(
            DelimitedTable::open(",".repeat(MAX_COLUMNS), Delimiter::Comma),
            Err(ParseError::Limit(_))
        ));
    }

    #[test]
    fn large_table_keeps_the_last_record_and_column_addressable() {
        let leading = "x,".repeat(29);
        let mut source = (leading.clone() + "x\n").repeat(99_999);
        source.push_str(&leading);
        source.push_str("END");
        let table = DelimitedTable::open(source, Delimiter::Comma).unwrap();
        let (row, column) = parse_address(" ad100000 ").unwrap();
        assert_eq!(column_label(column), "AD");
        assert_eq!(
            (table.summary().rows, table.summary().columns),
            (100_000, 30)
        );
        assert_eq!(table.source_line(row), Some(100_000));
        assert_eq!(table.cell(row, column).unwrap().text, "END");
        assert_eq!(
            table.window(row..row + 1, column..column + 1)[0].cells[0].text,
            "END"
        );
        assert!(parse_address("A0").is_none());
        assert!(parse_address("🐱1").is_none());
    }
}
