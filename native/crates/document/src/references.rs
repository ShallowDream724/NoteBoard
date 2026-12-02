use crate::{Document, EditError, children, rich_edit::project_changes, ty};
use serde_json::Value;
use std::path::Path;
use url::Url;

pub fn document_directory(document: &Path) -> Option<Url> {
    Url::from_directory_path(document.parent()?).ok()
}

fn relative(value: &str) -> bool {
    !value.is_empty() && !value.starts_with(['/', '\\', '#']) && Url::parse(value).is_err()
}

fn nodes(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

pub fn has_relative_references(node: &Value) -> bool {
    (ty(node) == "image" && node["attrs"]["src"].as_str().is_some_and(relative))
        || nodes(&node["marks"])
            .iter()
            .any(|mark| ty(mark) == "link" && mark["attrs"]["href"].as_str().is_some_and(relative))
        || nodes(&node["attrs"]["captionContent"])
            .iter()
            .any(has_relative_references)
        || children(node).iter().any(has_relative_references)
}

fn rebase(value: &mut Value, directory: &Url) -> bool {
    let Some(path) = value.as_str().filter(|path| relative(path)) else {
        return false;
    };
    let Ok(url) = directory.join(path) else {
        return false;
    };
    if url.scheme() != "file" || url.host_str() != directory.host_str() {
        return false;
    }
    *value = url.as_str().into();
    true
}

/// Change only relative links and images, preserving URL escapes, query and fragment.
/// A caller accepting a clipboard's directory must verify that origin first.
pub fn rebase_references(node: &mut Value, directory: &Url) -> bool {
    let mut changed = false;
    if ty(node) == "image"
        && let Some(src) = node.get_mut("attrs").and_then(|attrs| attrs.get_mut("src"))
    {
        changed |= rebase(src, directory);
    }
    if let Some(marks) = node.get_mut("marks").and_then(Value::as_array_mut) {
        for mark in marks {
            if ty(mark) == "link"
                && let Some(href) = mark
                    .get_mut("attrs")
                    .and_then(|attrs| attrs.get_mut("href"))
            {
                changed |= rebase(href, directory);
            }
        }
    }
    if let Some(content) = node.get_mut("content").and_then(Value::as_array_mut) {
        for child in content {
            changed |= rebase_references(child, directory);
        }
    }
    if let Some(caption) = node
        .get_mut("attrs")
        .and_then(|attrs| attrs.get_mut("captionContent"))
        .and_then(Value::as_array_mut)
    {
        for child in caption {
            changed |= rebase_references(child, directory);
        }
    }
    changed
}

impl Document {
    pub fn rebase_file_references(
        &mut self,
        owner: &Path,
        target: &Path,
    ) -> Result<bool, EditError> {
        let directory = document_directory(owner)
            .ok_or_else(|| EditError("无法确定原文档的引用目录。".into()))?;
        if document_directory(target).as_ref() == Some(&directory) {
            return Ok(false);
        }
        if self.block_slice().iter().any(|block| {
            block
                .node
                .as_ref()
                .is_some_and(|node| ty(node) == "annotationStore" && has_relative_references(node))
        }) {
            // Authored explanations can be embedded in a different block's
            // source. Render their rewritten bodies as explicit definitions
            // while preserving the attached IDs and unchanged disk frames.
            let mut nodes = Vec::new();
            for block in self.block_slice() {
                let mut node = block
                    .node
                    .clone()
                    .ok_or_else(|| EditError(block.text.clone()))?;
                rebase_references(&mut node, &directory);
                nodes.push(node);
            }
            let mut authored = Document::empty(crate::Format::Markdown);
            project_changes(&authored, &[(0..0, &nodes)])?.commit(&mut authored)?;
            self.set_source(authored.source())?;
            return Ok(true);
        }
        let mut changes = Vec::new();
        for block in self.block_slice() {
            let Some(original) = block.node.as_ref().filter(|n| has_relative_references(n)) else {
                continue;
            };
            let mut node = original.clone();
            if rebase_references(&mut node, &directory) {
                changes.push((block.edit_range(), node));
            }
        }
        if changes.is_empty() {
            return Ok(false);
        }
        let changes: Vec<_> = changes
            .iter()
            .map(|(range, value)| (range.clone(), std::slice::from_ref(value)))
            .collect();
        project_changes(self, &changes)?.commit(self)?;
        Ok(true)
    }
}
