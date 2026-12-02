use std::{
    ops::Range,
    sync::mpsc::{Receiver, TryRecvError, channel},
};

use cpui::Waker;

use super::diagnostics::{self, Diagnostic, Language, Problem, XML_DTD_MESSAGE};
use super::{LineEnding, SourceEditor};

const JSON_LIMIT: usize = 8 * 1024 * 1024;
const XML_INPUT_LIMIT: usize = 256 * 1024;
const XML_OUTPUT_LIMIT: usize = 1024 * 1024;
const LIMIT_MESSAGE: &str = "内容过大，请选择较小片段或使用外部工具。";

#[derive(Clone, Copy)]
pub(crate) enum DataAction {
    FormatJson,
    MinifyJson,
    Validate(Language),
    FormatXml,
}

#[derive(Clone, Copy)]
pub(crate) enum DataScope {
    Document,
    SelectionOrDocument,
    Selection,
}

pub(crate) enum DataResult {
    Changed,
    Unchanged,
    Valid(&'static str),
    Invalid(String),
}

enum Output {
    Formatted(String),
    Valid(Language),
    Invalid(Diagnostic),
}

impl DataAction {
    pub fn format_for(language: &str) -> Option<Self> {
        match language {
            "json" => Some(Self::FormatJson),
            "xml" => Some(Self::FormatXml),
            _ => None,
        }
    }

    pub fn validate_for(language: &str) -> Option<Self> {
        Language::from_label(language).map(Self::Validate)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::FormatJson => "格式化 JSON",
            Self::MinifyJson => "压缩 JSON",
            Self::Validate(Language::Json) => "校验 JSON",
            Self::Validate(Language::Yaml) => "校验 YAML",
            Self::Validate(Language::Xml) => "校验 XML",
            Self::FormatXml => "格式化 XML",
        }
    }

    pub(crate) fn selection_command(self) -> (&'static str, &'static str) {
        match self {
            Self::FormatJson => ("格式化选中的 JSON", "JSON"),
            Self::MinifyJson => ("压缩选中的 JSON", "JSON"),
            Self::Validate(Language::Json) => ("校验选中的 JSON", "JSON"),
            Self::Validate(Language::Yaml) => ("校验选中的 YAML", "YAML"),
            Self::Validate(Language::Xml) => ("校验选中的 XML", "XML"),
            Self::FormatXml => ("格式化选中的 XML", "XML"),
        }
    }

    fn language(self) -> &'static str {
        match self {
            Self::FormatJson | Self::MinifyJson => "json",
            Self::FormatXml => "xml",
            Self::Validate(language) => language.label(),
        }
    }

    fn input_limit(self) -> usize {
        match self {
            Self::FormatXml | Self::Validate(Language::Xml) => XML_INPUT_LIMIT,
            _ => JSON_LIMIT,
        }
    }
}

pub(super) struct Pending {
    revision: u64,
    selection: (usize, usize),
    range: Range<usize>,
    selected: bool,
    action: DataAction,
    result: Receiver<Result<Output, String>>,
}

impl SourceEditor {
    pub(crate) fn request_data_action(
        &mut self,
        action: DataAction,
        scope: DataScope,
        waker: Waker,
    ) -> Result<(), String> {
        if self.is_composing() {
            return Err("当前无法修改正文。".into());
        }
        if self.language() != action.language() {
            return Err("当前语法高亮语言与此操作不符。".into());
        }
        if self.data_format.is_some() {
            return Err("正在处理上一次格式操作。".into());
        }
        let selection = self.buffer.selection();
        let has_selection = selection.anchor != selection.head;
        if matches!(scope, DataScope::Selection) && !has_selection {
            return Err("请先选中需要处理的文本。".into());
        }
        let selected = !matches!(scope, DataScope::Document) && has_selection;
        let range = if selected {
            selection.range()
        } else {
            0..self.buffer.len()
        };
        if range.len() > action.input_limit() {
            return Err(LIMIT_MESSAGE.into());
        }
        let snapshot = self.buffer.rope().clone();
        let work_range = range.clone();
        let indent = self.indentation().width;
        let ending = self.line_ending();
        let (send, result) = channel();
        std::thread::Builder::new()
            .name("noteboard-format".into())
            .spawn(move || {
                let input = snapshot.byte_slice(work_range).to_string();
                let output = if input.trim().is_empty() {
                    Err("文本内容为空。".into())
                } else {
                    transform(action, &input, indent, ending, selected)
                };
                if send.send(output).is_ok() {
                    waker.wake();
                }
            })
            .map_err(|error| format!("无法处理文件格式：{error}"))?;
        self.data_format = Some(Pending {
            revision: self.revision(),
            selection: (selection.anchor, selection.head),
            range,
            selected,
            action,
            result,
        });
        Ok(())
    }

    pub(crate) fn complete_data_action(&mut self) -> Option<Result<DataResult, String>> {
        let pending = self.data_format.as_ref()?;
        let output = match pending.result.try_recv() {
            Ok(output) => output,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("格式处理已中断。".into()),
        };
        let pending = self.data_format.take().unwrap();
        let selection = self.buffer.selection();
        if self.revision() != pending.revision
            || self.language() != pending.action.language()
            || (selection.anchor, selection.head) != pending.selection
            || self.is_composing()
        {
            return Some(Err("内容或选区已变化，本次格式操作已取消。".into()));
        }
        let output = match output {
            Ok(Output::Formatted(output)) => output,
            Ok(Output::Valid(language)) => {
                return Some(Ok(DataResult::Valid(language.valid_message())));
            }
            Ok(Output::Invalid(issue)) => {
                let start = pending.range.start;
                self.select_range(start + issue.bytes.start..start + issue.bytes.end);
                return Some(Ok(DataResult::Invalid(format!(
                    "{}失败：{}",
                    pending.action.label(),
                    issue.message
                ))));
            }
            Err(error) => return Some(Err(format!("{}失败：{error}", pending.action.label()))),
        };
        if self.buffer.rope().byte_slice(pending.range.clone()) == output.as_str() {
            return Some(Ok(DataResult::Unchanged));
        }
        let end = pending.range.start + output.len();
        let restored = if pending.selected {
            if selection.anchor <= selection.head {
                (pending.range.start, end)
            } else {
                (end, pending.range.start)
            }
        } else {
            let at = selection.anchor.min(end);
            (at, at)
        };
        let changed = self.replace(pending.range, &output);
        if changed {
            self.buffer.select(restored.0, restored.1);
        }
        Some(Ok(if changed {
            DataResult::Changed
        } else {
            DataResult::Unchanged
        }))
    }
}

fn transform(
    action: DataAction,
    input: &str,
    indent: usize,
    ending: LineEnding,
    selected: bool,
) -> Result<Output, String> {
    match action {
        DataAction::FormatJson => {
            json(input, Some(indent), ending.separator(), !selected).map(Output::Formatted)
        }
        DataAction::MinifyJson => {
            json(input, None, ending.separator(), false).map(Output::Formatted)
        }
        DataAction::FormatXml => xml(input, ending.separator()).map(Output::Formatted),
        DataAction::Validate(language) => match language.validate(input) {
            Ok(()) => Ok(Output::Valid(language)),
            Err(Problem::Syntax(issue)) => Ok(Output::Invalid(issue)),
            Err(Problem::Unsupported) => Err(XML_DTD_MESSAGE.into()),
        },
    }
}

struct Bounded {
    text: String,
    limit: usize,
}

impl Bounded {
    fn new(limit: usize) -> Self {
        Self {
            text: String::new(),
            limit,
        }
    }

    fn append(&mut self, text: &str) -> Result<(), String> {
        if text.len() > self.limit - self.text.len() {
            return Err(LIMIT_MESSAGE.into());
        }
        self.text.push_str(text);
        Ok(())
    }

    fn indent(&mut self, size: usize) -> Result<(), String> {
        if size > self.limit - self.text.len() {
            return Err(LIMIT_MESSAGE.into());
        }
        self.text.extend(std::iter::repeat_n(' ', size));
        Ok(())
    }
}

fn json(
    input: &str,
    width: Option<usize>,
    newline: &str,
    final_line: bool,
) -> Result<String, String> {
    diagnostics::parse_json(input).map_err(|error| error.to_string())?;
    let mut output = Bounded::new(JSON_LIMIT);
    let mut previous = b' ';
    let mut depth = 0_usize;
    let mut index = 0;
    let bytes = input.as_bytes();
    while index < bytes.len() {
        let start = index;
        let token = bytes[index];
        index += 1;
        match token {
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            b'"' => {
                while index < bytes.len() {
                    let next = bytes[index];
                    index += 1;
                    if next == b'\\' {
                        index += 1;
                    }
                    if next == b'"' {
                        break;
                    }
                }
            }
            b'{' | b'[' | b'}' | b']' | b',' | b':' => {}
            _ => {
                while index < bytes.len()
                    && !matches!(
                        bytes[index],
                        b' ' | b'\t' | b'\r' | b'\n' | b',' | b'}' | b']'
                    )
                {
                    index += 1;
                }
            }
        }
        if let Some(width) = width {
            let pair_is_empty = matches!((previous, token), (b'{', b'}') | (b'[', b']'));
            let closing = matches!(token, b'}' | b']');
            if closing {
                depth -= 1;
            }
            if !pair_is_empty && (closing || matches!(previous, b'{' | b'[' | b',')) {
                output.append(newline)?;
                output.indent(depth * width)?;
            } else if previous == b':' {
                output.append(" ")?;
            }
            if matches!(token, b'{' | b'[') {
                depth += 1;
            }
        }
        output.append(&input[start..index])?;
        previous = token;
    }
    if final_line {
        output.append(newline)?;
    }
    Ok(output.text)
}

fn xml(input: &str, newline: &str) -> Result<String, String> {
    let source = diagnostics::without_bom(input);
    let document = roxmltree::Document::parse(source).map_err(|error| match error {
        roxmltree::Error::DtdDetected => XML_DTD_MESSAGE.into(),
        other => other.to_string(),
    })?;
    let mut ends = Vec::new();
    for node in document.descendants().filter(|node| node.is_element()) {
        let range = node.range();
        while ends.last().is_some_and(|&end| end <= range.start) {
            ends.pop();
        }
        ends.push(range.end);
        if ends.len() > 256 {
            return Err("XML 层级过深，请选择较小片段或使用外部工具。".into());
        }
    }
    let mut output = Bounded::new(XML_OUTPUT_LIMIT);
    let mut previous = 0;
    if source.starts_with("<?xml")
        && source
            .as_bytes()
            .get(5)
            .is_some_and(u8::is_ascii_whitespace)
        && let Some(end) = source.find("?>")
    {
        output.append(&source[..end + 2])?;
        output.append(newline)?;
        previous = end + 2;
    }
    for node in document.root().children().filter(|node| !node.is_text()) {
        let span = node.range();
        // The tokenizer accepts an empty DTD without a tree node. Treat it as
        // unsupported too, while still allowing the same text inside comments.
        if source[previous..span.start].contains("<!DOCTYPE") {
            return Err(XML_DTD_MESSAGE.into());
        }
        render_xml(source, node, 0, newline, &mut output)?;
        output.append(newline)?;
        previous = span.end;
    }
    Ok(output.text)
}

fn render_xml(
    source: &str,
    node: roxmltree::Node<'_, '_>,
    depth: usize,
    newline: &str,
    output: &mut Bounded,
) -> Result<(), String> {
    let range = node.range();
    let raw = &source[range.clone()];
    output.indent(depth * 2)?;
    if !node.is_element()
        || node.attribute(("http://www.w3.org/XML/1998/namespace", "space")) == Some("preserve")
    {
        return output.append(raw);
    }
    let children = node.children().filter(|node| !node.is_text());
    if children.clone().next().is_none() {
        return output.append(raw);
    }
    let mut quote = None;
    let open_size = raw
        .bytes()
        .position(|byte| {
            if quote == Some(byte) {
                quote = None;
            } else if quote.is_none() && matches!(byte, b'\'' | b'"') {
                quote = Some(byte);
            }
            quote.is_none() && byte == b'>'
        })
        .ok_or("XML 起始标签无效。")?
        + 1;
    let close_start = range.start + raw.rfind("</").ok_or("XML 结束标签无效。")?;
    let mut cursor = range.start + open_size;
    // Inspect the source gaps rather than decoded text. This also preserves
    // whitespace entities and CDATA, including empty CDATA, byte for byte.
    for child in children.clone() {
        let span = child.range();
        if !source[cursor..span.start]
            .trim_matches([' ', '\t', '\r', '\n'])
            .is_empty()
        {
            return output.append(raw);
        }
        cursor = span.end;
    }
    if !source[cursor..close_start]
        .trim_matches([' ', '\t', '\r', '\n'])
        .is_empty()
    {
        return output.append(raw);
    }
    output.append(&raw[..open_size])?;
    for child in children {
        output.append(newline)?;
        render_xml(source, child, depth + 1, newline, output)?;
    }
    output.append(newline)?;
    output.indent(depth * 2)?;
    output.append(&source[close_start..range.end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_preserves_duplicates_numbers_and_escapes_verbatim() {
        let source = r#"{ "key" : 9007199254740993123456789, "key" : -0.0100E+80, "a" : [ {}, "\u4e2d \\ \"", [] ], "max": 1e999 }"#;
        let compact = json(source, None, "\n", false).unwrap();
        assert_eq!(
            compact,
            r#"{"key":9007199254740993123456789,"key":-0.0100E+80,"a":[{},"\u4e2d \\ \"",[]],"max":1e999}"#
        );
        let formatted = json(source, Some(2), "\r\n", true).unwrap();
        assert!(formatted.contains("\r\n  \"key\": -0.0100E+80,"));
        assert!(formatted.ends_with("}\r\n"));
        assert!(json("{\"a\": [1,]}", None, "\n", false).is_err());
        assert!(json("true false", Some(2), "\n", true).is_err());
    }

    #[test]
    fn xml_keeps_mixed_content_cdata_entities_and_namespace_space() {
        let input = "<?xml version='1.0'?><root><!-- <fake> --><p> Hello <b>world</b> ! </p><keep xml:space='preserve'>\r\n   <c/></keep><d a='>'><![CDATA[ ]]></d><e>&#x20;<i/></e><f> <i/></f><pure><x/><y/></pure></root>";
        let rewritten = xml(input, "\n").unwrap();
        assert!(rewritten.starts_with("<?xml version='1.0'?>\n<root>\n  <!-- <fake> -->"));
        for raw in [
            "<p> Hello <b>world</b> ! </p>",
            "<keep xml:space='preserve'>\r\n   <c/></keep>",
            "<d a='>'><![CDATA[ ]]></d>",
            "<e>&#x20;<i/></e>",
            "<f>\u{00a0}<i/></f>",
            "  <pure>\n    <x/>\n    <y/>\n  </pure>",
        ] {
            assert!(rewritten.contains(raw), "{raw}");
        }
        for invalid in [
            "<a/><b/>",
            "<a x='1' x='2'/>",
            "<a>&undefined;</a>",
            "<a><b></a>",
            "<!DOCTYPE a><a/>",
        ] {
            assert!(xml(invalid, "\n").is_err(), "{invalid}");
        }
    }

    #[test]
    fn formatting_result_cannot_replace_a_changed_selection() {
        let mut source = SourceEditor::new("[1, 2]");
        source.set_language("json");
        source
            .request_data_action(
                DataAction::MinifyJson,
                DataScope::Document,
                Waker::new(|| {}),
            )
            .unwrap();
        source.select_range(1..2);
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let result = loop {
            if let Some(result) = source.complete_data_action() {
                break result;
            }
            assert!(std::time::Instant::now() < limit);
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        assert!(result.is_err());
        assert_eq!(source.text(), "[1, 2]");
        assert_eq!(source.selection(), 1..2);
        assert!(!source.undo());
    }
}
