use std::{
    borrow::Cow,
    ops::Range,
    time::{Duration, Instant},
};

use oneyaml_core::{Applicability, Diagnostic as ParseDiagnostic, code as codes};
use oneyaml_syntax::{EventKind, event::TriviaKind};

use super::Diagnostic;

const MAX_ISSUES: usize = 100;
const MAX_RECOVERY_PASSES: usize = 8;
const RECOVERY_BYTES: usize = 2 * 1024 * 1024;
const RECOVERY_TIME: Duration = Duration::from_millis(250);

pub(super) fn first(input: &str) -> Option<Diagnostic> {
    oneyaml_syntax::events(input).find_map(|event| match event.kind() {
        EventKind::Error(issue) => Some(diagnostic(input, issue, issue_byte(input, issue))),
        _ => None,
    })
}

pub(super) fn diagnostics(input: &str) -> Vec<Diagnostic> {
    let mut result = Vec::new();
    let mut source = Cow::Borrowed(input);
    let mut applied = Vec::new();
    let mut remaining = RECOVERY_BYTES;
    let deadline = Instant::now() + RECOVERY_TIME;
    'recovery: for pass in 0..MAX_RECOVERY_PASSES {
        let mut repair = None;
        let mut skipped = false;
        for (index, event) in oneyaml_syntax::events(&source).enumerate() {
            if pass != 0 && index % 256 == 0 && Instant::now() >= deadline {
                break 'recovery;
            }
            match event.kind() {
                EventKind::Error(issue) => {
                    if let Some(byte) = original_byte(issue_byte(&source, issue), &applied)
                        && !result
                            .iter()
                            .any(|prior: &Diagnostic| prior.bytes.start == byte)
                    {
                        result.push(diagnostic(input, issue, byte));
                        if result.len() >= MAX_ISSUES {
                            break;
                        }
                    }
                    if repair.is_none() {
                        repair = recovery_edit(&source, issue);
                    }
                }
                EventKind::Trivia(TriviaKind::Skipped) => skipped = true,
                _ => {}
            }
        }
        if !skipped || result.len() >= MAX_ISSUES || Instant::now() >= deadline {
            break;
        }
        let Some((span, replacement)) = repair else {
            break;
        };
        let bytes = source.len() - span.len() + replacement.len();
        let Some(budget) = remaining.checked_sub(bytes) else {
            break;
        };
        remaining = budget;
        source.to_mut().replace_range(span.clone(), &replacement);
        applied.push(AppliedEdit {
            span,
            inserted: replacement.len(),
        });
    }
    result.sort_unstable_by_key(|issue| issue.bytes.start);
    result
}

fn issue_byte(source: &str, issue: &ParseDiagnostic) -> usize {
    let byte = source.floor_char_boundary(issue.primary.span.start);
    if issue.code != codes::TAB_INDENTATION {
        return byte;
    }
    // A tab error may name the node after its indentation. Locate the actual
    // tab only after the grammar identified invalid indentation on this line.
    let line = source[..byte].rfind(['\n', '\r']).map_or(0, |at| at + 1);
    source.as_bytes()[line..]
        .iter()
        .take_while(|&&c| matches!(c, b' ' | b'\t'))
        .position(|&c| c == b'\t')
        .map_or(byte, |at| line + at)
}

fn diagnostic(source: &str, issue: &ParseDiagnostic, byte: usize) -> Diagnostic {
    let message = if issue.code == codes::TAB_INDENTATION {
        "YAML 缩进请使用空格".into()
    } else {
        issue.message.clone()
    };
    Diagnostic::at(source, byte, message)
}

fn recovery_edit(source: &str, issue: &ParseDiagnostic) -> Option<(Range<usize>, String)> {
    // Only repair parser-proven local mistakes in the scratch copy. Guessing
    // missing delimiters or indentation can create false errors downstream.
    let at = issue.primary.span.start;
    if issue.code == codes::UNEXPECTED_FLOW_INDICATOR && source.as_bytes().get(at) == Some(&b',') {
        return Some((at..at + 1, " ".into()));
    }
    for suggestion in &issue.suggestions {
        if suggestion.applicability == Applicability::MachineApplicable
            && let [edit] = suggestion.edits.as_slice()
        {
            let span = edit.span.start..edit.span.end;
            if let Some(prior) = source.get(span.clone())
                && prior != edit.text
                && !prior.contains(['\r', '\n'])
                && !edit.text.contains(['\r', '\n'])
                && edit.text.len().saturating_sub(prior.len()) <= 256
            {
                return Some((span, edit.text.clone()));
            }
        }
    }
    None
}

struct AppliedEdit {
    span: Range<usize>,
    inserted: usize,
}

fn original_byte(mut byte: usize, applied: &[AppliedEdit]) -> Option<usize> {
    for edit in applied.iter().rev() {
        if byte < edit.span.start {
            continue;
        }
        let end = edit.span.start + edit.inserted;
        if byte < end {
            return None;
        }
        byte = edit.span.end + (byte - end);
    }
    Some(byte)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_syntax_yaml_recovers_multiple_local_errors_in_the_same_document() {
        let source = "\u{feff}标题: 正常\r\n坏一: @坏值\r\n正常: '一行\r\n  \t另一行'\r\n坏二: [1,,2]\r\n坏三: @不同值\r\n结尾: 正常\r\n";
        let issues = diagnostics(source);
        let offsets = issues
            .iter()
            .map(|issue| issue.bytes.start)
            .collect::<Vec<_>>();
        assert_eq!(
            offsets,
            [
                source.find('@').unwrap(),
                source.find(",,").unwrap() + 1,
                source.rfind('@').unwrap()
            ]
        );
        assert_eq!(first(source).unwrap().bytes, issues[0].bytes);
    }

    #[test]
    fn native_syntax_yaml_reports_indent_tabs_without_flagging_scalar_content() {
        let valid = "literal: |\n  \tvalid tab\nfolded: >\n  \tfolded tab\nsingle: 'line\n  \tquoted tab'\ndouble: \"line\n  \tquoted tab\"\n";
        assert!(diagnostics(valid).is_empty());
        let source = format!("{valid}object:\r\n\t key: value\r\n");
        let issues = diagnostics(&source);
        let [issue] = issues.as_slice() else {
            panic!("expected one indentation issue");
        };
        assert_eq!(issue.bytes.start, source.rfind('\t').unwrap());
        assert_eq!(&source[issue.bytes.clone()], "\t");
    }

    #[test]
    fn native_syntax_yaml_does_not_parse_through_ambiguous_unclosed_scalars() {
        let input = "text: 'not closed\n  \ttab in content\n  looks: @like an error\n";
        let issues = diagnostics(input);
        assert_eq!(issues.len(), 1);
        assert_ne!(&input[issues[0].bytes.clone()], "\t");
        assert_ne!(&input[issues[0].bytes.clone()], "@");
    }
}
