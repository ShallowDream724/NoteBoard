use crate::{
    Block, attr, children, display,
    markdown::{node, raw},
    positions, ty,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

pub fn valid_id(s: &str) -> bool {
    (1..=128).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}
fn has_forms(n: &Value) -> bool {
    matches!(
        ty(n),
        "_authorNote" | "_authorDefinition" | "_authorExplain"
    ) || children(n).iter().any(has_forms)
}
fn contains_ref(n: &Value) -> bool {
    has_forms(n)
        || n["marks"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|m| ty(m) == "annotationReference")
}
fn literal(n: &Value) -> Value {
    json!({"type":"text","text":attr(n,"raw"),"marks":[{"type":"authoringLiteral"}]})
}
pub(crate) fn references<'a>(n: &'a Value, ids: &mut std::collections::BTreeSet<&'a str>) {
    let id = attr(n, "annotationId");
    if valid_id(id) {
        ids.insert(id);
    }
    for mark in n["marks"].as_array().into_iter().flatten() {
        if ty(mark) == "annotationReference" && valid_id(attr(mark, "id")) {
            ids.insert(attr(mark, "id"));
        }
    }
    for c in children(n) {
        references(c, ids);
    }
}
pub(crate) fn resolve(source: &str, blocks: &mut Vec<Block>) {
    if !blocks
        .iter()
        .any(|b| b.node.as_ref().is_some_and(has_forms))
    {
        return;
    }
    let mut defs = HashMap::<String, usize>::new();
    let mut ids = HashSet::new();
    for n in blocks.iter().filter_map(|b| b.node.as_ref()) {
        match ty(n) {
            "_authorDefinition" if !children(n).iter().any(contains_ref) => {
                let id = attr(n, "id").to_owned();
                *defs.entry(id.clone()).or_default() += 1;
                ids.insert(id);
            }
            "annotationStore" => {
                for child in children(n) {
                    ids.insert(attr(child, "id").to_owned());
                }
            }
            _ => {}
        }
    }
    let mut notes = Notes {
        ids,
        defs,
        bodies: vec![],
        serial: 0,
    };
    let mut output: Vec<Block> = vec![];
    let mut store_index = None;
    let mut previous_definition = false;
    let mut initial_definitions = 0..0;
    for mut block in std::mem::take(blocks) {
        let Some(mut n) = block.node.take() else {
            output.push(block);
            previous_definition = false;
            continue;
        };
        match ty(&n) {
            "annotationStore" => {
                store_index = Some(output.len());
                output.push(display(block.range, n));
                previous_definition = false;
            }
            "_authorDefinition" => {
                let id = attr(&n, "id").to_owned();
                if notes.defs.get(&id) == Some(&1) && !children(&n).iter().any(contains_ref) {
                    if output.is_empty()
                        && source[initial_definitions.end..block.range.start]
                            .trim()
                            .is_empty()
                    {
                        initial_definitions.end = block.range.end;
                    }
                    let mut body = node("annotationBody", take_children(&mut n));
                    body["attrs"] = json!({"id":id});
                    notes.bodies.push(positions::tracked(body, block.range));
                } else {
                    output.push(display(block.range, raw(attr(&n, "raw"))));
                }
                previous_definition = true;
            }
            "_authorExplain" => {
                let id = attr(&n, "ref").to_owned();
                let is_direct = id.is_empty();
                let target = output.last_mut();
                let eligible = !previous_definition
                    && !children(&n).iter().any(contains_ref)
                    && (is_direct
                        || (notes.valid_ref(&id)
                            && children(&n)
                                .iter()
                                .all(|n| ty(n) == "paragraph" && children(n).is_empty())));
                if eligible
                    && let Some(target) = target.filter(|b| {
                        b.node.as_ref().is_some_and(|n| {
                            !matches!(ty(n), "annotationStore" | "authoringRaw" | "nativeError")
                                && n["attrs"]["annotationId"].is_null()
                        })
                    })
                {
                    let id = if is_direct {
                        let id = notes.next();
                        let mut body = node("annotationBody", take_children(&mut n));
                        body["attrs"] = json!({"id":id});
                        notes
                            .bodies
                            .push(positions::tracked(body, block.range.clone()));
                        id
                    } else {
                        id
                    };
                    target.node.as_mut().unwrap()["attrs"]["annotationId"] = id.into();
                    target.extension_end = Some(block.range.end);
                } else {
                    output.push(display(block.range, raw(attr(&n, "raw"))));
                }
                previous_definition = false;
            }
            _ => {
                if has_forms(&n) {
                    notes.walk(&mut n);
                }
                output.push(display(block.range, n));
                previous_definition = false;
            }
        }
    }
    if !notes.bodies.is_empty() {
        if let Some(i) = store_index {
            let mut n = output[i].node.take().unwrap();
            let mut c = take_children(&mut n);
            c.extend(notes.bodies);
            n["content"] = c.into();
            output[i] = display(output[i].range.clone(), n);
        } else {
            output.insert(
                0,
                display(initial_definitions, node("annotationStore", notes.bodies)),
            );
        }
    }
    *blocks = output;
}

struct Notes {
    ids: HashSet<String>,
    defs: HashMap<String, usize>,
    bodies: Vec<Value>,
    serial: u64,
}
fn take_children(n: &mut Value) -> Vec<Value> {
    n.as_object_mut()
        .and_then(|o| o.remove("content"))
        .and_then(|v| match v {
            Value::Array(a) => Some(a),
            _ => None,
        })
        .unwrap_or_default()
}
impl Notes {
    fn valid_ref(&self, id: &str) -> bool {
        self.ids.contains(id) && self.defs.get(id).copied().unwrap_or(0) <= 1
    }
    fn next(&mut self) -> String {
        loop {
            self.serial += 1;
            let id = format!("note-{}", self.serial);
            if self.ids.insert(id.clone()) {
                return id;
            }
        }
    }
    fn walk(&mut self, n: &mut Value) {
        if n.get("content").is_none() {
            return;
        }
        let mut children = vec![];
        for mut c in take_children(n) {
            if ty(&c) == "_authorNote" {
                let ref_id = attr(&c, "ref");
                let in_link = c["marks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|m| ty(m) == "link");
                if in_link || (!ref_id.is_empty() && !self.valid_ref(ref_id)) {
                    children.push(literal(&c));
                    continue;
                }
                let id = if ref_id.is_empty() {
                    let id = self.next();
                    let body = c["body"].take();
                    let body = json!({"type":"annotationBody","attrs":{"id":id},"content":[{"type":"paragraph","content":body}]});
                    self.bodies.push(match positions::tracked_range(&c) {
                        Some(range) => positions::tracked(body, range),
                        None => body,
                    });
                    id
                } else {
                    ref_id.into()
                };
                let outer = c["marks"].as_array().cloned().unwrap_or_default();
                for mut item in take_children(&mut c) {
                    let marks = item
                        .as_object_mut()
                        .unwrap()
                        .entry("marks")
                        .or_insert_with(|| json!([]))
                        .as_array_mut()
                        .unwrap();
                    marks.extend(outer.iter().cloned());
                    marks.push(json!({"type":"annotationReference","attrs":{"id":id}}));
                    children.push(item);
                }
            } else if matches!(ty(&c), "_authorDefinition" | "_authorExplain") {
                children.push(raw(attr(&c, "raw")));
            } else {
                self.walk(&mut c);
                children.push(c);
            }
        }
        if !children.is_empty() {
            n["content"] = children.into();
        }
    }
}
