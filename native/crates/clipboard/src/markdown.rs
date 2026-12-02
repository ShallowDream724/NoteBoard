use dom_query::NodeRef;
use noteboard_document::{Document, Format};
use serde_json::Value;

fn looks_like_source(s: &str) -> bool {
    if s.len() > 16 * 1024 * 1024 {
        return false;
    }
    s.contains("](")
        || s.contains("**")
        || s.contains('~')
        || s.contains('$')
        || s.contains("\\[")
        || s.contains("\\(")
        || s.as_bytes().contains(&96)
        || s.lines().any(|l| {
            let l = l.trim_start();
            l.starts_with('#')
                || l.starts_with(":::")
                || l.starts_with('>')
                || l.starts_with('|')
                || l.starts_with("- ")
                || l.starts_with("* ")
                || l.starts_with("+ ")
                || l.starts_with('\\')
                || l.trim_start_matches(|c: char| c.is_ascii_digit())
                    .starts_with(". ")
        })
}

pub(super) fn infer(source: &str) -> Option<Vec<Value>> {
    if !looks_like_source(source) {
        return None;
    }
    let doc = Document::open(Format::Markdown, source);
    let nodes: Vec<Value> = doc
        .blocks()
        .into_iter()
        .map(|b| b.node)
        .collect::<Option<_>>()?;
    if nodes
        .iter()
        .any(|v| v["type"].as_str().is_none_or(|kind| kind.starts_with('_')))
    {
        return None;
    }
    let meaningful = nodes.iter().any(|v| {
        v["type"] != "paragraph"
            || v["content"].as_array().is_some_and(|c| {
                c.iter().any(|n| {
                    n["type"] != "text" || n["marks"].as_array().is_some_and(|m| !m.is_empty())
                })
            })
    });
    meaningful.then_some(nodes)
}

fn source_language(lang: &str) -> bool {
    matches!(lang, "markdown" | "md" | "text" | "plaintext")
}

// A source editor can put each line in its own div. Promote the plain-text flavor
// only if both flavors describe the same selection and no semantic HTML is lost.
pub(super) fn from_wrapper(root: NodeRef<'_>, plain: &str) -> Option<Vec<Value>> {
    if !looks_like_source(plain) {
        return None;
    }
    let mut text = String::new();
    let mut stack = vec![(root, false)];
    let mut visits = 0;
    while let Some((n, exit)) = stack.pop() {
        if exit {
            if !text.ends_with('\n') {
                text.push('\n');
            }
            continue;
        }
        visits += 1;
        if visits > 1_000_000 {
            return None;
        }
        if n.is_text() {
            text.push_str(n.text().as_ref());
            continue;
        }
        let tag = n.node_name();
        let tag = tag.as_deref().unwrap_or("");
        if n.is_comment() || matches!(tag, "meta" | "head") {
            continue;
        }
        if !matches!(
            tag,
            "" | "html" | "body" | "div" | "span" | "br" | "pre" | "code"
        ) || n.attr("hidden").is_some()
        {
            return None;
        }
        if n.attr("class").is_some_and(|s| {
            s.split_ascii_whitespace()
                .filter_map(|c| c.strip_prefix("language-"))
                .any(|l| !source_language(l))
        }) || n
            .attr("data-language")
            .is_some_and(|s| !source_language(&s))
        {
            return None;
        }
        if tag == "br" {
            text.push('\n');
            continue;
        }
        if matches!(tag, "div" | "pre") {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            stack.push((n, true));
        }
        stack.extend(n.children_it(true).map(|c| (c, false)));
    }
    let normalize = |s: &str| {
        s.trim()
            .lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n")
            .replace('\u{a0}', " ")
    };
    if normalize(&text) != normalize(plain) {
        return None;
    }
    infer(plain)
}
