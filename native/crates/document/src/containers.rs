use crate::{
    Document, EditError, SemanticAnchor, attr, children, markdown, node_at, node_at_mut,
    set_children, ty,
};
use serde_json::{Value, json};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CalloutKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

impl CalloutKind {
    pub const ALL: [Self; 5] = [
        Self::Note,
        Self::Tip,
        Self::Important,
        Self::Warning,
        Self::Caution,
    ];

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.name().eq_ignore_ascii_case(name))
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Tip => "tip",
            Self::Important => "important",
            Self::Warning => "warning",
            Self::Caution => "caution",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Note => "Note",
            Self::Tip => "Tip",
            Self::Important => "Important",
            Self::Warning => "Warning",
            Self::Caution => "Caution",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContainerKind {
    Quote,
    Callout,
    Disclosure,
}

impl ContainerKind {
    const fn name(self) -> &'static str {
        match self {
            Self::Quote => "blockquote",
            Self::Callout => "githubAlert",
            Self::Disclosure => "disclosure",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CalloutColor {
    /// Title and built-in icon. Stored as textColor for compatibility.
    Text,
    Border,
    Background,
}

impl CalloutColor {
    pub const fn field(self) -> &'static str {
        match self {
            Self::Text => "textColor",
            Self::Border => "borderColor",
            Self::Background => "backgroundColor",
        }
    }
}

pub enum ContainerEdit {
    Convert(ContainerKind),
    Unwrap,
    AppendParagraph,
    Title(Option<String>),
    Preset(CalloutKind),
    Icon(Option<String>),
    Color(CalloutColor, Option<String>),
    ResetColors,
}

pub fn needs_container_tail(node: &Value) -> bool {
    children(node).last().is_some_and(|child| {
        matches!(
            ty(child),
            "image"
                | "imageCollection"
                | "table"
                | "mathBlock"
                | "mermaidBlock"
                | "plantumlBlock"
                | "infographicBlock"
                | "horizontalRule"
                | "disclosure"
                | "githubAlert"
        )
    })
}

impl Document {
    pub fn insert_rich_container(
        &mut self,
        anchor: &SemanticAnchor,
        kind: ContainerKind,
    ) -> Result<SemanticAnchor, EditError> {
        let body = vec![markdown::node("paragraph", vec![])];
        let node = match kind {
            ContainerKind::Quote => markdown::node(kind.name(), body),
            ContainerKind::Callout => new_callout(CalloutKind::Note, body),
            ContainerKind::Disclosure => {
                let mut node = markdown::node(kind.name(), body);
                node["attrs"] = json!({"title":"更多内容","open":true});
                node
            }
        };
        let trailing = self.replace_rich_selection_with_nodes(anchor, anchor, &[node])?;
        // Structural insertion leaves a paragraph on its right. Enter the
        // newly inserted body's empty paragraph, including inside containers.
        let root = self.block_slice()[trailing.block_index].node.as_ref();
        let mut path = trailing.path.clone();
        if root
            .and_then(|n| node_at(n, &path))
            .is_some_and(|n| !matches!(ty(n), "paragraph" | "heading" | "codeBlock"))
        {
            path.pop();
        }
        let index = if let Some(sibling) = path.last_mut() {
            let Some(previous) = sibling.checked_sub(1) else {
                return Ok(trailing);
            };
            *sibling = previous;
            trailing.block_index
        } else {
            let Some(previous) = trailing.block_index.checked_sub(1) else {
                return Ok(trailing);
            };
            previous
        };
        let matches = self.block_slice()[index]
            .node
            .as_ref()
            .and_then(|node| node_at(node, &path))
            .is_some_and(|node| ty(node) == kind.name());
        if !matches {
            return Ok(trailing);
        }
        path.push(0);
        Ok(SemanticAnchor {
            block_index: index,
            path,
            byte_in_value: 0,
        })
    }

    pub fn can_wrap_block_in_callout(&self, anchor: &SemanticAnchor) -> bool {
        let Some(root) = self.block_slice().get(anchor.block_index).and_then(|block| block.node.as_ref()) else {
            return false;
        };
        if let Some((&0, parent)) = anchor.path.split_last()
            && node_at(root, parent).is_some_and(|node| matches!(ty(node), "listItem" | "taskItem"))
        {
            return false; // List items require a leading paragraph.
        }
        node_at(root, &anchor.path).is_some_and(|node|
            matches!(ty(node), "paragraph" | "heading" | "blockquote" | "bulletList" | "orderedList" | "taskList"))
    }

    pub fn wrap_block_in_callout(&mut self, anchor: &SemanticAnchor) -> Result<SemanticAnchor, EditError> {
        if !self.can_wrap_block_in_callout(anchor) {
            return Err(container_error());
        }
        let block = &self.block_slice()[anchor.block_index];
        let range = block.edit_range();
        let mut root = block.node.clone().ok_or_else(container_error)?;
        let target = node_at_mut(&mut root, &anchor.path).ok_or_else(container_error)?;
        *target = new_callout(CalloutKind::Note, vec![target.take()]);
        crate::rich_edit::project_change(self, range, &[root])?.commit(self)?;
        Ok(self.rich_subtree_text_range(anchor).map(|(first, _)| first).unwrap_or_else(|| anchor.clone()))
    }

    pub fn callout_marker_choices(&self, anchor: &SemanticAnchor) -> Vec<CalloutKind> {
        let Some((query, _, _)) = self.callout_marker(anchor) else {
            return Vec::new();
        };
        CalloutKind::ALL
            .into_iter()
            .filter(|kind| kind.name().starts_with(&query))
            .collect()
    }

    pub fn completed_callout_marker(&self, anchor: &SemanticAnchor) -> Option<CalloutKind> {
        let (query, _, complete) = self.callout_marker(anchor)?;
        if complete {
            CalloutKind::from_name(&query)
        } else {
            None
        }
    }

    pub fn complete_callout_marker(
        &mut self,
        anchor: &SemanticAnchor,
        kind: CalloutKind,
    ) -> Result<SemanticAnchor, EditError> {
        let (_, path, _) = self
            .callout_marker(anchor)
            .filter(|(query, _, _)| kind.name().starts_with(query))
            .ok_or_else(container_error)?;
        let mut path = path.to_vec();
        let block = &self.block_slice()[anchor.block_index];
        let mut root = block.node.clone().ok_or_else(container_error)?;
        let callout = new_callout(kind, vec![markdown::node("paragraph", vec![])]);
        if let Some((&0, parent_path)) = path.split_last()
            && let Some(parent) = node_at_mut(&mut root, parent_path)
            && matches!(ty(parent), "listItem" | "taskItem")
        {
            // Legacy list nodes require a paragraph before all other blocks.
            let mut body = children(parent).to_vec();
            body[0] = callout;
            body.insert(0, markdown::node("paragraph", vec![]));
            set_children(parent, body);
            *path.last_mut().expect("list child path") = 1;
        } else {
            *node_at_mut(&mut root, &path).ok_or_else(container_error)? = callout;
        }
        let edit = crate::rich_edit::project_change(self, block.edit_range(), &[root])?;
        let block_index = edit.indices[0];
        edit.commit(self)?;
        path.push(0);
        Ok(SemanticAnchor {
            block_index,
            path,
            byte_in_value: 0,
        })
    }

    fn callout_marker<'a>(
        &self,
        anchor: &'a SemanticAnchor,
    ) -> Option<(String, &'a [usize], bool)> {
        let root = self.block_slice().get(anchor.block_index)?.node.as_ref()?;
        let (leaf, path) = anchor.path.split_last()?;
        let paragraph = node_at(root, path)?;
        if ty(paragraph) != "paragraph" {
            return None;
        }
        let first = children(paragraph)
            .iter()
            .find_map(|child| child["text"].as_str()?.trim_start().chars().next());
        if !matches!(first, Some('[' | '［' | '【')) {
            return None;
        }
        let mut text = String::new();
        let mut caret = None;
        for (index, child) in children(paragraph).iter().enumerate() {
            let value = child["text"].as_str().filter(|_| ty(child) == "text")?;
            if text.len() + value.len() > 42 {
                return None;
            }
            if index == *leaf && value.is_char_boundary(anchor.byte_in_value) {
                caret = Some(text.len() + anchor.byte_in_value);
            }
            text.push_str(value);
        }
        let (left, right) = text.split_at(caret?);
        if !matches!(right, "" | "]" | "］" | "】") {
            return None;
        }
        let marker: String = left
            .trim()
            .chars()
            .map(|character| match character {
                '［' | '【' => '[',
                '］' | '】' => ']',
                '！' => '!',
                other => other,
            })
            .collect();
        let marker = marker.strip_prefix("[!")?;
        if marker.ends_with(']') && !right.is_empty() {
            return None;
        }
        let query = marker.strip_suffix(']').unwrap_or(marker);
        if !query.bytes().all(|byte| byte.is_ascii_alphabetic()) {
            return None;
        }
        let target = if let Some((&0, parent)) = path.split_last()
            && let Some(container) = node_at(root, parent)
            && ty(container) == "blockquote"
            && children(container).len() == 1
        {
            parent
        } else {
            path
        };
        Some((query.to_ascii_lowercase(), target, marker.ends_with(']')))
    }

    /// Rewrite only the owning top-level block, using the same checked projection
    /// as direct rich editing. Conversion and appearance edits keep the body tree.
    pub fn edit_container(
        &mut self,
        block_index: usize,
        path: &[usize],
        expected: ContainerKind,
        operation: ContainerEdit,
    ) -> Result<Option<SemanticAnchor>, EditError> {
        let block = self
            .block_slice()
            .get(block_index)
            .ok_or_else(container_error)?;
        let range = block.edit_range();
        let mut root = block.node.clone().ok_or_else(container_error)?;
        let target = node_at_mut(&mut root, path)
            .filter(|node| ty(node) == expected.name())
            .ok_or_else(container_error)?;
        let before = target["attrs"].clone();
        let structure_changed = matches!(
            &operation,
            ContainerEdit::Convert(_) | ContainerEdit::AppendParagraph
        );
        let mut caret_path = None;
        let mut unwrapped = None;
        match operation {
            ContainerEdit::Convert(to) if to != expected => convert(target, to),
            ContainerEdit::Convert(_) => return Ok(None),
            ContainerEdit::Unwrap => unwrapped = Some(restored_body(target)),
            ContainerEdit::AppendParagraph if needs_container_tail(target) => {
                let mut body = children(target).to_vec();
                let mut new_path = path.to_vec();
                new_path.push(body.len());
                caret_path = Some(new_path);
                body.push(markdown::node("paragraph", vec![]));
                set_children(target, body);
            }
            ContainerEdit::Title(title) if expected != ContainerKind::Quote => {
                if title.as_deref().is_some_and(|title| {
                    title.encode_utf16().count() > 500 || title.chars().any(char::is_control)
                }) {
                    return Err(EditError("标题最多 500 个字符，且须为单行。".into()));
                }
                set_attr(target, "title", title.map(Value::from));
            }
            ContainerEdit::Preset(kind) if expected == ContainerKind::Callout => {
                set_attr(target, "kind", Some(kind.name().into()));
                set_attr(target, "icon", None);
            }
            ContainerEdit::Icon(icon) if expected == ContainerKind::Callout => {
                if icon.as_deref().is_some_and(|icon| !valid_icon(icon)) {
                    return Err(EditError("请输入一个表情图标。".into()));
                }
                set_attr(target, "icon", icon.map(Value::from));
            }
            ContainerEdit::Color(scope, color) if expected == ContainerKind::Callout => {
                if color.as_deref().is_some_and(|color| !valid_color(color)) {
                    return Err(EditError("请输入 #RRGGBB 或 #RRGGBBAA 颜色。".into()));
                }
                set_attr(
                    target,
                    scope.field(),
                    color.map(|color| color.to_ascii_lowercase().into()),
                );
            }
            ContainerEdit::ResetColors if expected == ContainerKind::Callout => {
                for scope in [
                    CalloutColor::Text,
                    CalloutColor::Border,
                    CalloutColor::Background,
                ] {
                    set_attr(target, scope.field(), None);
                }
            }
            _ => return Err(container_error()),
        }
        let nodes = match unwrapped {
            Some(body) => match path.split_last() {
                None => body,
                Some((&child, parent_path)) => {
                    let parent = node_at_mut(&mut root, parent_path).ok_or_else(container_error)?;
                    let mut siblings = children(parent).to_vec();
                    siblings.splice(child..=child, body);
                    if matches!(ty(parent), "listItem" | "taskItem")
                        && ty(&siblings[0]) != "paragraph"
                    {
                        siblings.insert(0, markdown::node("paragraph", vec![]));
                    }
                    set_children(parent, siblings);
                    vec![root]
                }
            },
            None if !structure_changed && target["attrs"] == before => return Ok(None),
            None => vec![root],
        };
        let projected = crate::rich_edit::project_change(self, range, &nodes)?;
        let caret = caret_path.map(|path| SemanticAnchor {
            block_index: projected.indices[0],
            path,
            byte_in_value: 0,
        });
        projected.commit(self)?;
        Ok(caret)
    }
}

fn convert(node: &mut Value, to: ContainerKind) {
    let title = node["attrs"]["title"].as_str().map(str::to_owned);
    let mut body = children(node).to_vec();
    if to == ContainerKind::Quote
        && let Some(title) = title.as_deref().filter(|title| !title.is_empty())
    {
        body.insert(0, title_paragraph(node, title));
    }
    if body.is_empty() {
        body.push(markdown::node("paragraph", vec![]));
    }
    let mut replacement = markdown::node(to.name(), body);
    for key in ["concealed", "annotationId", "blockBackground", "blockTextColor", "textAlign"] {
        if let Some(value) = node["attrs"].get(key).filter(|value| !value.is_null()) {
            set_attr(&mut replacement, key, Some(value.clone()));
        }
    }
    match to {
        ContainerKind::Quote => {}
        ContainerKind::Callout => {
            set_attr(
                &mut replacement,
                "kind",
                Some(CalloutKind::Note.name().into()),
            );
            set_attr(&mut replacement, "title", title.map(Value::from));
        }
        ContainerKind::Disclosure => {
            set_attr(
                &mut replacement,
                "title",
                Some(title.unwrap_or_else(|| "更多内容".into()).into()),
            );
            set_attr(&mut replacement, "open", Some(true.into()));
        }
    }
    *node = replacement;
}

fn new_callout(kind: CalloutKind, children: Vec<Value>) -> Value {
    let mut node = markdown::node("githubAlert", children);
    set_attr(&mut node, "kind", Some(kind.name().into()));
    node
}

pub(crate) fn restored_body(node: &Value) -> Vec<Value> {
    restore_body_parts(node, children(node).to_vec(), true)
}

fn title_paragraph(node: &Value, title: &str) -> Value {
    let mut paragraph = markdown::node("paragraph", vec![markdown::text(title)]);
    if ty(node) == "githubAlert"
        && let Some(color) = node["attrs"][CalloutColor::Text.field()].as_str()
    {
        set_attr(&mut paragraph, "blockTextColor", Some(color.into()));
    }
    paragraph
}

pub(crate) fn restore_body_parts(node: &Value, mut body: Vec<Value>, carry: bool) -> Vec<Value> {
    let title = attr(node, "title");
    if carry && !title.trim().is_empty() {
        body.insert(0, title_paragraph(node, title));
    }
    if body.is_empty() {
        body.push(markdown::node("paragraph", vec![]));
    }
    if carry && let Some(id) = node["attrs"].get("annotationId").filter(|id| !id.is_null()) {
        if !matches!(
            ty(&body[0]),
            "paragraph" | "heading" | "blockquote" | "githubAlert" | "disclosure"
        ) || !body[0]["attrs"]["annotationId"].is_null()
        {
            body.insert(0, markdown::node("paragraph", vec![]));
        }
        set_attr(&mut body[0], "annotationId", Some(id.clone()));
    }
    for child in &mut body {
        for key in ["blockTextColor", "blockBackground", "concealed"] {
            if child["attrs"][key].is_null()
                && let Some(value) = node["attrs"].get(key).filter(|value| !value.is_null())
            {
                set_attr(child, key, Some(value.clone()));
            }
        }
    }
    body
}

fn set_attr(node: &mut Value, key: &str, value: Option<Value>) {
    if let Some(value) = value {
        if !node["attrs"].is_object() {
            node["attrs"] = json!({});
        }
        node["attrs"][key] = value;
    } else if let Some(attrs) = node["attrs"].as_object_mut() {
        attrs.remove(key);
        if attrs.is_empty() {
            node.as_object_mut().expect("semantic node").remove("attrs");
        }
    }
}

fn valid_color(value: &str) -> bool {
    value.strip_prefix('#').is_some_and(|digits| {
        matches!(digits.len(), 6 | 8) && digits.bytes().all(|digit| digit.is_ascii_hexdigit())
    })
}

pub fn valid_icon(value: &str) -> bool {
    CalloutKind::from_name(value).is_some_and(|kind| kind.name() == value)
        || matches!(value, "success" | "bookmark" | "quote" | "clock" | "code" | "attachment" | "target")
        || value.encode_utf16().count() <= 32
            && value.graphemes(true).count() == 1
            && value.chars().any(|char| matches!(char, '\u{00a9}' | '\u{00ae}' | '\u{203c}' | '\u{2049}'
                | '\u{20e3}' | '\u{2122}' | '\u{2139}' | '\u{2194}'..='\u{21ff}' | '\u{2300}'..='\u{23ff}'
                | '\u{25aa}'..='\u{27ff}' | '\u{2934}'..='\u{2935}' | '\u{2b00}'..='\u{2bff}'
                | '\u{3030}' | '\u{303d}' | '\u{3297}' | '\u{3299}' | '\u{1f000}'..='\u{1faff}'))
}

fn container_error() -> EditError {
    EditError("此内容块已变更，请重新选择。".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    #[test]
    fn wrapping_a_nested_block_preserves_its_siblings_and_undo() {
        let disclosure = markdown::node("disclosure", vec![
            markdown::node("paragraph", vec![json!({"type":"text","text":"一"})]),
            markdown::node("paragraph", vec![json!({"type":"text","text":"二"})]),
        ]);
        let source = crate::authored_block(&disclosure);
        let mut document = Document::open(Format::Markdown, &source);
        let address = SemanticAnchor { block_index: 0, path: vec![1], byte_in_value: 0 };
        let root = document.block_slice()[0].node.clone().unwrap();
        let caret = document.wrap_block_in_callout(&address).unwrap();
        let content = children(document.block_slice()[0].node.as_ref().unwrap());
        assert_eq!(&content[0], &children(&root)[0]);
        assert_eq!(ty(&content[1]), "githubAlert");
        assert_eq!(&children(&content[1])[0], &children(&root)[1]);
        assert!(caret.path.starts_with(&[1, 0]));
        assert!(document.undo());
        assert_eq!(document.source(), source);
    }

    #[test]
    fn appearance_and_conversion_preserve_body_and_are_discrete() {
        let source = "前文\r\n\r\n> [!TIP]\r\n> **重点**\r\n>\r\n> > 内层引用\r\n\r\n后文";
        let mut document = Document::open(Format::Markdown, source);
        let original = document.block_slice()[1].node.clone().unwrap();
        assert_eq!(ty(&original), "githubAlert");
        for edit in [
            ContainerEdit::Title(Some("现场记录".into())),
            ContainerEdit::Icon(Some("👩‍🔬".into())),
            ContainerEdit::Color(CalloutColor::Text, Some("#ab0123".into())),
        ] {
            document
                .edit_container(1, &[], ContainerKind::Callout, edit)
                .unwrap();
            assert_eq!(
                children(document.block_slice()[1].node.as_ref().unwrap()),
                children(&original)
            );
        }
        let styled = document.source().to_owned();
        document
            .edit_container(
                1,
                &[],
                ContainerKind::Callout,
                ContainerEdit::Convert(ContainerKind::Disclosure),
            )
            .unwrap();
        let disclosure = document.block_slice()[1].node.as_ref().unwrap();
        assert_eq!(ty(disclosure), "disclosure");
        assert_eq!(disclosure["attrs"]["title"], "现场记录");
        assert!(disclosure["attrs"]["blockTextColor"].is_null());
        assert_eq!(children(disclosure), children(&original));
        assert!(document.undo());
        assert_eq!(document.source(), styled);
        for _ in 0..3 {
            assert!(document.undo());
        }
        assert_eq!(document.source(), source);
    }

    #[test]
    fn unwrapping_callout_keeps_accent_on_the_former_title_only() {
        let mut document = Document::open(Format::Markdown, "> [!TIP]\n> **正文**");
        let body = document.block_slice()[0].node.as_ref().unwrap()["content"][0].clone();
        for edit in [
            ContainerEdit::Title(Some("提示".into())),
            ContainerEdit::Color(CalloutColor::Text, Some("#dc2626".into())),
            ContainerEdit::Unwrap,
        ] {
            document.edit_container(0, &[], ContainerKind::Callout, edit).unwrap();
        }
        let blocks = document.block_slice();
        assert_eq!(blocks[0].node.as_ref().unwrap()["attrs"]["blockTextColor"], "#dc2626");
        assert_eq!(blocks[1].node.as_ref(), Some(&body));
    }

    #[test]
    fn fullwidth_marker_replaces_only_its_paragraph_and_moves_into_the_callout() {
        let text = "【！CAUTION】";
        let source = format!("开头\n\n{text}\n\n结尾");
        let mut document = Document::open(Format::Markdown, &source);
        let mut marker = document
            .semantic_anchor_at(source.find(text).unwrap())
            .unwrap();
        marker.byte_in_value = text.len();
        assert_eq!(
            document.callout_marker_choices(&marker),
            [CalloutKind::Caution]
        );
        let caret = document
            .complete_callout_marker(&marker, CalloutKind::Caution)
            .unwrap();
        assert_eq!(caret.path, vec![0]);
        document
            .replace_rich_selection(&caret, &caret, "避免误操作")
            .unwrap();
        let blocks = document.block_slice();
        let callout = blocks[1].node.as_ref().unwrap();
        assert_eq!(callout["attrs"]["kind"], "caution");
        assert_eq!(callout["content"][0]["content"][0]["text"], "避免误操作");
        assert_eq!(blocks[0].text, "开头");
        assert_eq!(blocks[2].text, "结尾");
    }

    #[test]
    fn insert_leaves_existing_text_intact_and_focuses_the_empty_body() {
        let mut document = Document::open(Format::Markdown, "> 开头结尾");
        let anchor = document.semantic_anchor_at("> 开头".len()).unwrap();
        let caret = document
            .insert_rich_container(&anchor, ContainerKind::Disclosure)
            .unwrap();
        assert_eq!(caret.path, vec![1, 0]);
        document
            .replace_rich_selection(&caret, &caret, "折叠正文")
            .unwrap();
        let root = document.block_slice()[0].node.as_ref().unwrap();
        assert_eq!(root["content"][0]["content"][0]["text"], "开头");
        let disclosure = &root["content"][1];
        assert_eq!(disclosure["attrs"]["open"], true);
        assert_eq!(disclosure["content"][0]["content"][0]["text"], "折叠正文");
        assert_eq!(root["content"][2]["content"][0]["text"], "结尾");
    }

    #[test]
    fn partial_marker_filters_at_either_side_of_the_closing_bracket() {
        let source = "> [!Im]\n\n引用之后";
        let mut document = Document::open(Format::Markdown, source);
        let before_close = document
            .semantic_anchor_at(source.find(']').unwrap())
            .unwrap();
        assert_eq!(
            document.callout_marker_choices(&before_close),
            [CalloutKind::Important]
        );
        let block = &document.block_slice()[0];
        let (path, byte_in_value) = block.semantic_anchor_at(block.range.end).unwrap();
        let after_close = SemanticAnchor {
            block_index: 0,
            path,
            byte_in_value,
        };
        assert_eq!(
            document.callout_marker_choices(&after_close),
            [CalloutKind::Important]
        );
        assert_eq!(document.completed_callout_marker(&after_close), None);
        assert!(
            document
                .complete_callout_marker(&before_close, CalloutKind::Warning)
                .is_err()
        );
        assert_eq!(document.source(), source);
        let caret = document
            .complete_callout_marker(&before_close, CalloutKind::Important)
            .unwrap();
        assert_eq!(caret.path, vec![0]);
        assert_eq!(
            document.block_slice()[0].node.as_ref().unwrap()["attrs"]["kind"],
            "important"
        );
        assert_eq!(document.block_slice()[1].text, "引用之后");
        assert!(document.undo());
        assert_eq!(document.source(), source);
    }

    #[test]
    fn quote_code_toggle_keeps_other_quoted_paragraphs() {
        let source = "> 原来的内容\n>\n> 引用的代码";
        let mut document = Document::open(Format::Markdown, source);
        let quote = SemanticAnchor {
            block_index: 0,
            path: vec![],
            byte_in_value: 0,
        };
        document
            .edit_rich_children(&quote, 1..2, crate::BlockEdit::ToggleCode, None)
            .unwrap();
        let quote = document.block_slice()[0].node.as_ref().unwrap();
        assert_eq!(quote["type"], "blockquote");
        assert_eq!(quote["content"][0]["content"][0]["text"], "原来的内容");
        assert_eq!(quote["content"][1]["type"], "codeBlock");
        assert_eq!(quote["content"][1]["content"][0]["text"], "引用的代码");
        assert!(document.undo());
        assert_eq!(document.source(), source);
    }
}
