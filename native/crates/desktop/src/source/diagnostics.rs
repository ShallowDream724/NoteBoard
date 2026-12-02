use std::{
    ops::Range,
    sync::mpsc::{Receiver, TryRecvError, channel},
    time::{Duration, Instant},
};

use cpui::Waker;
use ropey::Rope;
use serde::de::{Deserialize, IgnoredAny};

mod yaml;

pub(super) const XML_DTD_MESSAGE: &str = "含 DTD 的 XML 请使用外部校验或格式化工具。";
const IDLE: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Language {
    Json,
    Yaml,
    Xml,
}

impl Language {
    pub fn from_label(label: &str) -> Option<Self> {
        match label {
            "json" => Some(Self::Json),
            "yaml" => Some(Self::Yaml),
            "xml" => Some(Self::Xml),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Yaml => "yaml",
            Self::Xml => "xml",
        }
    }

    pub(super) fn validate(self, input: &str) -> Result<(), Problem> {
        match self {
            Self::Json => parse_json(input).map_err(|error| {
                let byte = if error.is_eof() {
                    input.len()
                } else {
                    let (start, line) = input_line(input, error.line());
                    start + error.column().saturating_sub(1).min(line.len())
                };
                Problem::Syntax(Diagnostic::at(input, byte, error.to_string()))
            }),
            Self::Yaml => yaml::first(input).map_or(Ok(()), |issue| Err(Problem::Syntax(issue))),
            Self::Xml => {
                let source = without_bom(input);
                match roxmltree::Document::parse(source) {
                    Ok(_) => Ok(()),
                    Err(roxmltree::Error::DtdDetected) => Err(Problem::Unsupported),
                    Err(error) => {
                        let pos = error.pos();
                        let (start, line) = input_line(source, pos.row as usize);
                        let column = line.char_indices().nth(pos.col.saturating_sub(1) as usize);
                        let byte = input.len() - source.len()
                            + start
                            + column.map_or(line.len(), |(byte, _)| byte);
                        Err(Problem::Syntax(Diagnostic::at(
                            input,
                            byte,
                            error.to_string(),
                        )))
                    }
                }
            }
        }
    }

    pub(super) fn valid_message(self) -> &'static str {
        match self {
            Self::Json => "JSON 格式校验通过",
            Self::Yaml => "YAML 格式校验通过",
            Self::Xml => "XML 格式校验通过",
        }
    }

    fn automatic_limit(self) -> usize {
        match self {
            Self::Json | Self::Yaml => 512 * 1024,
            Self::Xml => 256 * 1024,
        }
    }

    fn diagnostics(self, input: &str) -> Vec<Diagnostic> {
        if input.trim().is_empty() {
            return Vec::new();
        }
        if self == Self::Yaml {
            return yaml::diagnostics(input);
        }
        match self.validate(input) {
            Err(Problem::Syntax(issue)) => vec![issue],
            _ => Vec::new(),
        }
    }
}

pub(super) enum Problem {
    Syntax(Diagnostic),
    Unsupported,
}

pub(super) struct Diagnostic {
    pub bytes: Range<usize>,
    pub message: String,
}

impl Diagnostic {
    fn at(input: &str, byte: usize, message: String) -> Self {
        let start = input.floor_char_boundary(byte);
        let end = start + input[start..].chars().next().map_or(0, char::len_utf8);
        Self {
            bytes: start..end,
            message,
        }
    }
}

pub(super) fn parse_json(input: &str) -> Result<(), serde_json::Error> {
    // Validate the grammar without materializing a map or converting numbers.
    let mut parser = serde_json::Deserializer::from_str(input);
    IgnoredAny::deserialize(&mut parser).and_then(|_| parser.end())
}

pub(super) fn without_bom(input: &str) -> &str {
    input.strip_prefix('\u{feff}').unwrap_or(input)
}

fn input_line(input: &str, line: usize) -> (usize, &str) {
    let mut start = 0;
    for (index, text) in input.split_inclusive('\n').enumerate() {
        if index + 1 == line {
            return (start, text);
        }
        start += text.len();
    }
    (input.len(), "")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Revision(pub Language, pub u64);

#[derive(Default)]
pub(super) struct Diagnostics {
    observed: Option<Revision>,
    due: Option<Instant>,
    wake_at: Option<Instant>,
    pending: Option<(Revision, Receiver<Vec<Diagnostic>>)>,
    issues: Option<(Revision, Vec<Diagnostic>)>,
}

impl Diagnostics {
    pub fn issues(&self, revision: Revision) -> &[Diagnostic] {
        self.issues
            .as_ref()
            .filter(|(key, _)| *key == revision)
            .map_or(&[], |(_, issues)| issues)
    }

    pub fn update(&mut self, revision: Option<Revision>, source: &Rope, waker: Waker) -> bool {
        let revision = revision.filter(|rev| source.len_bytes() <= rev.0.automatic_limit());
        let now = Instant::now();
        if self.observed != revision {
            self.observed = revision;
            self.issues = None;
            self.due = revision.map(|_| now + IDLE);
        }
        if self.wake_at.is_some_and(|at| at <= now) {
            self.wake_at = None;
        }

        let mut repaint = false;
        if let Some((key, receiver)) = &self.pending {
            match receiver.try_recv() {
                Ok(issues) => {
                    if Some(*key) == revision {
                        repaint = !issues.is_empty();
                        self.issues = Some((*key, issues));
                    }
                    self.pending = None;
                }
                Err(TryRecvError::Disconnected) => self.pending = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some((revision, due)) = revision.zip(self.due).filter(|_| self.pending.is_none()) {
            if due <= now {
                self.due = None;
                let snapshot = source.clone();
                let (output, receiver) = channel();
                if std::thread::Builder::new()
                    .name("noteboard-source-diagnostics".into())
                    .spawn(move || {
                        let issues = revision.0.diagnostics(&snapshot.to_string());
                        if output.send(issues).is_ok() {
                            waker.wake();
                        }
                    })
                    .is_ok()
                {
                    self.pending = Some((revision, receiver));
                }
            } else if self.wake_at.is_none_or(|at| at > due)
                && std::thread::Builder::new()
                    .name("noteboard-source-diagnostics-timer".into())
                    .spawn(move || {
                        std::thread::sleep(due.saturating_duration_since(Instant::now()));
                        waker.wake();
                    })
                    .is_ok()
            {
                self.wake_at = Some(due);
            }
        }
        repaint
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_syntax_automatic_analysis_replaces_diagnostics_for_changed_source() {
        let mut diagnostics = Diagnostics::default();
        let (wake, events) = channel();
        let waker = Waker::new(move || {
            let _ = wake.send(());
        });
        let invalid = Rope::from_str("{\"标题\": @}");
        let old = Revision(Language::Json, 0);
        assert!(!diagnostics.update(Some(old), &invalid, waker.clone()));
        assert!(diagnostics.pending.is_none());
        events.recv_timeout(Duration::from_secs(4)).unwrap();
        assert!(!diagnostics.update(Some(old), &invalid, waker.clone()));
        events.recv_timeout(Duration::from_secs(4)).unwrap();
        assert!(diagnostics.update(Some(old), &invalid, waker.clone()));
        let [issue] = diagnostics.issues(old) else {
            panic!("expected one JSON diagnostic");
        };
        let token = invalid.byte_slice(issue.bytes.clone());
        assert_eq!(token, "@");

        let valid = Rope::from_str("标题: [1, 2]");
        let new = Revision(Language::Yaml, 1);
        assert!(diagnostics.issues(new).is_empty());
        assert!(!diagnostics.update(Some(new), &valid, waker.clone()));
        assert!(diagnostics.issues(old).is_empty());
        events.recv_timeout(Duration::from_secs(4)).unwrap();
        assert!(!diagnostics.update(Some(new), &valid, waker.clone()));
        events.recv_timeout(Duration::from_secs(4)).unwrap();
        assert!(!diagnostics.update(Some(new), &valid, waker));
        assert!(diagnostics.issues(new).is_empty());
    }

    #[test]
    fn native_syntax_parsers_handle_document_streams_and_unsafe_xml_declarations() {
        assert!(Language::Json.validate("{\"n\":1e999,\"n\":2}").is_ok());
        assert!(
            Language::Yaml
                .validate("---\nx: &anchor [1, 2]\nx: *anchor\n---\nkey: !custom value")
                .is_ok()
        );
        assert!(
            Language::Xml
                .validate("\u{feff}<!-- <!DOCTYPE r> --><r/>")
                .is_ok()
        );
        assert!(matches!(
            Language::Xml.validate("<!DOCTYPE r><r/>"),
            Err(Problem::Unsupported)
        ));
    }
}
