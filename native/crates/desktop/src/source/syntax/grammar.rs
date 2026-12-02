use std::{ops::Range, sync::LazyLock};

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxSet};

use super::{Mode, Tone};

pub(in crate::source) fn syntax_set() -> &'static SyntaxSet {
    static SET: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
    &SET
}

pub(super) fn mode(label: &str) -> Mode {
    let token = match label {
        "jvm" => "java",
        "c++" | "cplusplus" | "cc" => "cpp",
        "c#" | "dotnet" | ".net" => "cs",
        "golang" => "go",
        "rs" | "cargo" => "rust",
        "shell" | "sh" | "zsh" | "terminal" => "bash",
        "mysql" | "postgres" | "postgresql" | "sqlite" | "oracle" => "sql",
        _ => label,
    };
    let syntax = syntax_set();
    syntax
        .find_syntax_by_token(token)
        .and_then(|declared| {
            syntax
                .syntaxes()
                .iter()
                .position(|candidate| std::ptr::eq(candidate, declared))
        })
        .map_or(Mode::Plain, Mode::Grammar)
}

pub(super) fn highlights(index: usize, text: &str) -> Vec<(Range<usize>, Tone)> {
    // A fresh line state keeps scrolling independent of the preceding document.
    // Limit regex grammars separately from the lighter built-in lexers.
    if text.is_empty() || text.len() > 4_096 {
        return Vec::new();
    }
    let syntax = syntax_set();
    let mut parser = ParseState::new(&syntax.syntaxes()[index]);
    let input = format!("{text}\n");
    let Ok(changes) = parser.parse_line(&input, syntax) else {
        return Vec::new();
    };
    let mut stack = ScopeStack::new();
    let mut from = 0;
    let mut spans = Vec::new();
    for (to, change) in changes {
        let to = to.min(text.len());
        push_span(from..to, &stack, &mut spans);
        if stack.apply(&change).is_err() {
            return Vec::new();
        }
        from = to;
    }
    push_span(from..text.len(), &stack, &mut spans);
    spans
}

fn push_span(range: Range<usize>, stack: &ScopeStack, spans: &mut Vec<(Range<usize>, Tone)>) {
    if range.is_empty() {
        return;
    }
    const ROLES: &[(&str, Tone)] = &[
        ("comment", Tone::Comment),
        ("string", Tone::String),
        ("constant.numeric", Tone::Number),
        ("constant.language", Tone::Keyword),
        ("keyword", Tone::Keyword),
        ("storage", Tone::Keyword),
        ("support.type", Tone::Keyword),
        ("support.function", Tone::Keyword),
        ("entity.name", Tone::Selector),
        ("variable.other.member", Tone::Property),
        ("punctuation", Tone::Marker),
    ];
    static SCOPES: LazyLock<Vec<(Scope, Tone)>> = LazyLock::new(|| {
        ROLES
            .iter()
            .map(|(name, tone)| (Scope::new(name).unwrap(), *tone))
            .collect()
    });
    let tone = SCOPES.iter().find_map(|(scope, tone)| {
        stack
            .as_slice()
            .iter()
            .any(|value| scope.is_prefix_of(*value))
            .then_some(*tone)
    });
    if let Some(tone) = tone {
        if let Some((previous, style)) = spans.last_mut()
            && *style == tone
            && previous.end == range.start
        {
            previous.end = range.end;
        } else {
            spans.push((range, tone));
        }
    }
}
