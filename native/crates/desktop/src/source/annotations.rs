//! Sparse authoring index, updated in lockstep with the fence scanner. Positions
//! are line-relative so an edit only invalidates the affected suffix.
use std::{borrow::Cow, ops::Range, sync::LazyLock};

use regex::Regex;
use ropey::RopeSlice;

use super::{buffer::Buffer, structure::in_inline_literal, syntax::directive_delimiter};

#[derive(Default)]
pub(super) struct Index {
    symbols: Vec<Symbol>,
    blocks: Vec<Block>,
}

struct Symbol {
    line: usize,
    id: String,
    span: Range<usize>,
    offset: usize,
    definition: bool,
}

struct Block {
    line: usize,
    indent: usize,
    width: usize,
    name: String,
    parent: Option<usize>,
}

impl Index {
    pub fn invalidate(&mut self, line: usize) {
        self.symbols
            .truncate(self.symbols.partition_point(|s| s.line < line));
        self.blocks
            .truncate(self.blocks.partition_point(|b| b.line < line));
    }

    fn active(&self, line: usize) -> Option<usize> {
        let last = self
            .blocks
            .partition_point(|b| b.line < line)
            .checked_sub(1)?;
        let b = &self.blocks[last];
        if b.name.is_empty() {
            b.parent
        } else {
            Some(last)
        }
    }

    pub fn parent(&self, line: usize) -> Option<&str> {
        self.active(line).map(|i| self.blocks[i].name.as_str())
    }

    pub fn scan(&mut self, line: usize, row: RopeSlice<'_>) {
        if row.len_bytes() > 16 * 1024 {
            return;
        }
        let text = Cow::from(row);
        if let Some((indent, width, label)) = directive_delimiter(&text) {
            let (name, args) = label.split_once(char::is_whitespace).unwrap_or((label, ""));
            if name == "native" {
                return;
            }
            let mut parent = self.active(line);
            if name.is_empty() {
                let Some(i) = parent else { return };
                let open = &self.blocks[i];
                if (open.indent, open.width) != (indent, width) {
                    return;
                }
                parent = open.parent;
            }
            self.blocks.push(Block {
                line,
                indent,
                width,
                name: name.into(),
                parent,
            });
            if parent.is_some() || !matches!(name, "annotation" | "explain") {
                return;
            }
            let definition = name == "annotation";
            let value = if definition {
                args.trim().strip_prefix("id=").unwrap_or(args.trim())
            } else {
                let Some(id) = args.trim().strip_prefix("ref=") else {
                    return;
                };
                id
            };
            let id = value
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(value);
            if noteboard_document::valid_annotation_id(id) {
                let offset = text.trim_end().len() - id.len() - usize::from(value != id);
                self.symbols.push(Symbol {
                    line,
                    id: id.into(),
                    span: indent..text.trim_end().len(),
                    offset,
                    definition,
                });
            }
            return;
        }
        if !text.contains(r"\note[") || text.starts_with("    ") || text.starts_with('\t') {
            return;
        }
        static REF: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"\\note\[\s*ref\s*=\s*([A-Za-z0-9_-]{1,128})\s*\]\{").unwrap()
        });
        for m in REF.captures_iter(&text) {
            let cmd = m.get(0).unwrap();
            let prefix = &text[..cmd.start()];
            if prefix.bytes().rev().take_while(|&b| b == b'\\').count() % 2 != 0
                || in_inline_literal(prefix)
            {
                continue;
            }
            let id = m.get(1).unwrap();
            let end = text[cmd.end()..]
                .find('}')
                .map_or(cmd.end(), |n| cmd.end() + n + 1);
            self.symbols.push(Symbol {
                line,
                id: id.as_str().into(),
                span: cmd.start()..end,
                offset: id.start(),
                definition: false,
            });
        }
    }

    pub fn definitions(&self, prefix: &str) -> Vec<&str> {
        let mut names = std::collections::BTreeMap::new();
        for symbol in &self.symbols {
            if symbol.definition && symbol.id.starts_with(prefix) {
                names
                    .entry(symbol.id.as_str())
                    .and_modify(|unique| *unique = false)
                    .or_insert(true);
            }
        }
        names
            .into_iter()
            .filter_map(|(id, unique)| unique.then_some(id))
            .take(100)
            .collect()
    }

    pub fn jump(&self, buffer: &Buffer, at: usize) -> Option<usize> {
        let line = buffer.line(at);
        let col = at - buffer.line_start(line);
        let start = self.symbols.partition_point(|s| s.line < line);
        let from = self.symbols[start..]
            .iter()
            .take_while(|s| s.line == line)
            .find(|s| (s.span.start..=s.span.end).contains(&col))?;
        let mut matches = self
            .symbols
            .iter()
            .filter(|s| s.id == from.id && s.definition != from.definition);
        let to = matches.next()?;
        if to.definition && matches.next().is_some() {
            return None;
        }
        Some(buffer.line_start(to.line) + to.offset)
    }
}
