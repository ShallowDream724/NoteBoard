//! Media edits use the same sparse set of original roots as block moves.
//! Resolve both ends before removing anything, then project and commit once.
use super::{
    ProjectedEdit, empty_document, project_change, rich_block_move::Roots, selection_error,
};
use crate::{
    Document, EditError, SemanticAnchor, attr, children, directives, markdown, native, node_at,
    set_children, ty,
};
use serde_json::{Value, json};

const MAX_COLUMNS: usize = 32;
const MAX_CELLS: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaceSource {
    /// Image nodes whose assets have already been staged by the caller.
    New(Vec<Value>),
    Existing {
        image: SemanticAnchor,
        copy: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnFilled {
    Replace,
    Swap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrange {
    Separate,
    Grid,
    Carousel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaceTarget {
    Cell {
        slot: SemanticAnchor,
        filled: OnFilled,
    },
    /// Insertion index in the original collection, before source removal.
    Gap {
        collection: SemanticAnchor,
        index: usize,
    },
    Append {
        collection: SemanticAnchor,
    },
    Image {
        image: SemanticAnchor,
        filled: OnFilled,
    },
    Beside {
        image: SemanticAnchor,
        after: bool,
    },
    Boundary {
        at: SemanticAnchor,
        after: bool,
        arrange: Arrange,
    },
}

impl Document {
    /// Place media as one undoable edit and return the first placed image.
    /// Dropping on the source itself leaves the document and history untouched.
    pub fn place_rich_media(
        &mut self,
        source: PlaceSource,
        mut target: PlaceTarget,
    ) -> Result<SemanticAnchor, EditError> {
        target.validate(self)?;
        let mut roots = Roots::new(self);
        let new = matches!(source, PlaceSource::New(_));
        let photos = match source {
            PlaceSource::New(images) => {
                if images.len() > MAX_CELLS
                    && !matches!(
                        target,
                        PlaceTarget::Boundary {
                            arrange: Arrange::Separate,
                            ..
                        }
                    )
                {
                    return Err(limit_error());
                }
                if images.is_empty() || images.iter().any(|n| !valid_image(n)) {
                    return Err(EditError("请选择有效的图片。".into()));
                }
                images.into_iter().map(Photo::standalone).collect()
            }
            PlaceSource::Existing { mut image, copy } => {
                image.byte_in_value = 0;
                let (origin, photo) = Photo::read(self, &image)?;
                if target.anchor() == &origin || target.anchor() == &image {
                    return Ok(image);
                }
                if !copy {
                    if let PlaceTarget::Boundary { at, after, .. } = &target
                        && at.sibling(if *after { 1 } else { -1 }).as_ref() == Some(&image)
                    {
                        return Ok(image);
                    }
                    if let Some(other) = target.swap_photo(self)? {
                        if origin == image {
                            *roots.node(&origin)? = other.into_image();
                        } else {
                            other.fill(roots.node(&origin)?, false);
                        }
                    } else if let PlaceTarget::Cell { slot, .. } = &target
                        && photo.has_caption()
                        && let Some(caption) = lone_caption(get(self, slot)?)
                    {
                        // Older notes can retain a caption after detaching a photo.
                        // A move must return that paragraph to the source, even if
                        // the caller classified this cell as empty.
                        if origin == image {
                            *roots.node(&origin)? = caption.clone();
                        } else {
                            set_children(roots.node(&origin)?, vec![caption.clone()]);
                        }
                        set_children(roots.node(slot)?, vec![]);
                    } else if origin == image {
                        if let Ok((container, _)) = parent(&origin)
                            && children(get(self, &container)?).len() == 1
                        {
                            *roots.node(&origin)? = markdown::node("paragraph", vec![]);
                        } else {
                            roots.remove(&origin, target.anchor())?;
                        }
                    } else {
                        let (group, from) = parent(&origin)?;
                        let collection = get(self, &group)?;
                        let reorder = match &target {
                            PlaceTarget::Gap { collection, index } if *collection == group => {
                                Some(index - usize::from(*index > from))
                            }
                            PlaceTarget::Append { collection: at }
                                if *at == group && carousel(collection) =>
                            {
                                Some(children(collection).len() - 1)
                            }
                            _ => None,
                        };
                        if let Some(to) = reorder {
                            if from == to {
                                return Ok(image);
                            }
                            let slots = slots_mut(roots.node(&group)?)?;
                            let moved = slots.remove(from);
                            slots.insert(to, moved);
                            return commit_at(
                                self,
                                roots.project(group.block_index)?,
                                in_slot(group, to),
                            );
                        }
                        if carousel(collection) && children(collection).len() > 1 {
                            roots.remove(&origin, target.anchor())?;
                        } else {
                            set_children(roots.node(&origin)?, vec![]);
                        }
                    }
                }
                vec![photo]
            }
        };
        if let PlaceTarget::Boundary { at, after, arrange } = target {
            let grouped = photos.len() > 1 && arrange != Arrange::Separate;
            let nodes = if grouped {
                let columns = if arrange == Arrange::Grid {
                    photos.len().min(3)
                } else {
                    2
                };
                vec![group(photos, columns, arrange == Arrange::Carousel)?]
            } else {
                photos.into_iter().map(Photo::into_image).collect()
            };
            let (edit, mut placed) = if self.block_slice().is_empty() {
                let end = self.source().len();
                let edit = project_change(self, end..end, &nodes)?;
                let block_index = edit.indices[0];
                (edit, SemanticAnchor { block_index, ..at })
            } else {
                roots.insert_blocks(&at, after, nodes)?
            };
            if grouped {
                placed = in_slot(placed, 0);
            }
            return commit(self, edit, placed);
        }
        let placed = target.apply(&mut roots, photos, new)?;
        commit_at(self, roots.project(placed.block_index)?, placed)
    }
}

fn commit_at(
    doc: &mut Document,
    (edit, offset): (ProjectedEdit, usize),
    mut placed: SemanticAnchor,
) -> Result<SemanticAnchor, EditError> {
    placed.block_index = edit.indices[offset];
    commit(doc, edit, placed)
}

fn commit(
    doc: &mut Document,
    edit: ProjectedEdit,
    placed: SemanticAnchor,
) -> Result<SemanticAnchor, EditError> {
    let root = edit
        .blocks
        .get(placed.block_index)
        .and_then(|b| b.node.as_ref())
        .ok_or_else(selection_error)?;
    if node_at(root, &placed.path).is_none_or(|n| ty(n) != "image") {
        return Err(selection_error());
    }
    edit.commit(doc)?;
    Ok(placed)
}

fn get<'a>(doc: &'a Document, at: &SemanticAnchor) -> Result<&'a Value, EditError> {
    doc.rich_subtree_node(at).ok_or_else(selection_error)
}

fn parent(child: &SemanticAnchor) -> Result<(SemanticAnchor, usize), EditError> {
    let mut at = child.clone();
    let index = at.path.pop().ok_or_else(selection_error)?;
    Ok((at, index))
}

fn in_slot(mut collection: SemanticAnchor, index: usize) -> SemanticAnchor {
    collection.path.extend([index, 0]);
    collection
}

fn block_position(doc: &Document, at: &SemanticAnchor) -> Result<(), EditError> {
    if !at.path.is_empty() {
        let (parent, _) = parent(at)?;
        if !matches!(
            ty(get(doc, &parent)?),
            "githubAlert"
                | "blockquote"
                | "disclosure"
                | "listItem"
                | "taskItem"
                | "tableCell"
                | "tableHeader"
        ) {
            return Err(selection_error());
        }
    }
    Ok(())
}

impl PlaceTarget {
    fn anchor(&mut self) -> &mut SemanticAnchor {
        match self {
            Self::Cell { slot, .. } => slot,
            Self::Gap { collection, .. } | Self::Append { collection } => collection,
            Self::Image { image, .. } | Self::Beside { image, .. } => image,
            Self::Boundary { at, .. } => at,
        }
    }

    fn validate(&mut self, doc: &Document) -> Result<(), EditError> {
        self.anchor().byte_in_value = 0;
        match self {
            Self::Cell { slot, .. } => {
                let (group, _) = parent(slot)?;
                check_collection(get(doc, &group)?)?;
                get(doc, slot)?;
            }
            Self::Gap { collection, .. } | Self::Append { collection } => {
                let node = get(doc, collection)?;
                check_collection(node)?;
                if matches!(self, Self::Gap { index, .. } if *index > children(node).len()) {
                    return Err(selection_error());
                }
            }
            Self::Image { image, .. } | Self::Beside { image, .. } => {
                block_position(doc, image)?;
                if !valid_image(get(doc, image)?) {
                    return Err(selection_error());
                }
            }
            Self::Boundary { at, .. } => {
                if doc.block_slice().is_empty() && empty_document(at) {
                    return Ok(());
                }
                let node = get(doc, at)?;
                if !matches!(ty(node), "listItem" | "taskItem") {
                    block_position(doc, at)?;
                }
            }
        }
        Ok(())
    }

    fn swap_photo(&self, doc: &Document) -> Result<Option<Photo>, EditError> {
        match self {
            Self::Cell {
                slot,
                filled: OnFilled::Swap,
            } => Ok(Photo::from_slot(get(doc, slot)?)),
            Self::Image {
                image,
                filled: OnFilled::Swap,
            } => Ok(Some(Photo::standalone(get(doc, image)?.clone()))),
            _ => Ok(None),
        }
    }

    fn apply(
        self,
        roots: &mut Roots<'_>,
        mut photos: Vec<Photo>,
        new: bool,
    ) -> Result<SemanticAnchor, EditError> {
        match self {
            Self::Cell { slot, .. } => {
                let (at, index) = parent(&slot)?;
                let collection = roots.node(&at)?;
                let row = row_size(collection)?;
                let slots = slots_mut(collection)?;
                let mut remaining = photos.into_iter();
                remaining.next().unwrap().fill(&mut slots[index], new);
                let vacancies = slots[index + 1..].iter_mut().filter(|cell| !occupied(cell));
                for (cell, photo) in vacancies.zip(&mut remaining) {
                    photo.fill(cell, true);
                }
                if remaining.len() > 0 {
                    slots.extend(remaining.map(Photo::into_slot));
                    pad(slots, row)?;
                }
                Ok(in_slot(at, index))
            }
            Self::Gap { collection, index } => {
                let node = roots.node(&collection)?;
                let row = row_size(node)?;
                let slots = slots_mut(node)?;
                let mut needed = photos.len();
                let mut position = 0;
                slots.retain(|slot| {
                    let absorb = position >= index && needed > 0 && children(slot).is_empty();
                    position += 1;
                    needed -= usize::from(absorb);
                    !absorb
                });
                slots.splice(index..index, photos.into_iter().map(Photo::into_slot));
                if needed > 0 {
                    pad(slots, row)?;
                }
                Ok(in_slot(collection, index))
            }
            Self::Append { collection } => {
                let node = roots.node(&collection)?;
                let row = row_size(node)?;
                let slots = slots_mut(node)?;
                pad(slots, row)?;
                let index = slots.len();
                slots.extend(photos.into_iter().map(Photo::into_slot));
                pad(slots, row)?;
                Ok(in_slot(collection, index))
            }
            Self::Image { image, .. } => {
                if photos.len() != 1 {
                    return Err(EditError("一次只能替换一张独立图片。".into()));
                }
                let photo = photos.pop().unwrap().into_image();
                let target = roots.node(&image)?;
                if new {
                    let attrs = target["attrs"]
                        .as_object_mut()
                        .ok_or_else(selection_error)?;
                    for key in ["src", "alt", "title"] {
                        if let Some(value) = photo["attrs"].get(key) {
                            attrs.insert(key.into(), value.clone());
                        } else {
                            attrs.remove(key);
                        }
                    }
                } else {
                    *target = photo;
                }
                Ok(image)
            }
            Self::Beside { image, after } => {
                let target = roots.node(&image)?;
                let original = Photo::standalone(target.clone());
                photos.insert(if after { 0 } else { photos.len() }, original);
                let columns = photos.len();
                let mut grid = group(photos, columns, false)?;
                for key in ["width", "align"] {
                    if let Some(value) = target["attrs"].get(key) {
                        grid["attrs"][key] = value.clone();
                    }
                }
                *target = grid;
                Ok(in_slot(image, usize::from(after)))
            }
            Self::Boundary { .. } => unreachable!(),
        }
    }
}

// Keep a slot paragraph intact across slot-to-slot moves. Only cross the
// attribute/paragraph boundary when the destination uses the other form.
struct Photo {
    image: Value,
    paragraph: Option<Value>,
}

impl Photo {
    fn standalone(image: Value) -> Self {
        Self {
            image,
            paragraph: None,
        }
    }

    fn from_slot(slot: &Value) -> Option<Self> {
        occupied(slot).then(|| Self {
            image: children(slot)[0].clone(),
            paragraph: children(slot).get(1).cloned(),
        })
    }

    fn read(doc: &Document, at: &SemanticAnchor) -> Result<(SemanticAnchor, Self), EditError> {
        let image = get(doc, at)?;
        if !valid_image(image) {
            return Err(selection_error());
        }
        if let Ok((slot, 0)) = parent(at)
            && ty(get(doc, &slot)?) == "imageSlot"
        {
            let (collection, _) = parent(&slot)?;
            check_collection(get(doc, &collection)?)?;
            let photo = Self::from_slot(get(doc, &slot)?).ok_or_else(selection_error)?;
            return Ok((slot, photo));
        }
        block_position(doc, at)?;
        Ok((at.clone(), Self::standalone(image.clone())))
    }

    fn into_image(mut self) -> Value {
        if let Some(paragraph) = self.paragraph {
            directives::set_caption(&mut self.image, &paragraph);
        }
        self.image
    }

    fn has_caption(&self) -> bool {
        self.paragraph
            .as_ref()
            .is_some_and(|p| !children(p).is_empty())
            || !attr(&self.image, "caption").is_empty()
            || self.image["attrs"]["captionContent"]
                .as_array()
                .is_some_and(|runs| !runs.is_empty())
    }

    fn fill(mut self, slot: &mut Value, keep_caption: bool) {
        let retained = children(slot).iter().find(|n| ty(n) == "paragraph");
        let mut caption = self
            .paragraph
            .or_else(|| markdown::media_source::caption_paragraph(&self.image));
        if let Some(previous) = retained
            && (keep_caption
                || lone_caption(slot).is_some()
                || !occupied(slot) && caption.is_none())
        {
            caption = Some(previous.clone());
        }
        if let Some(attrs) = self.image["attrs"].as_object_mut() {
            attrs.remove("caption");
            attrs.remove("captionContent");
        }
        let mut content = vec![self.image];
        content.extend(caption);
        set_children(slot, content);
    }

    fn into_slot(self) -> Value {
        let mut slot = empty_slot();
        self.fill(&mut slot, false);
        slot
    }
}

fn valid_image(n: &Value) -> bool {
    ty(n) == "image" && native::has_shape(n) && children(n).is_empty() && !attr(n, "src").is_empty()
}

fn occupied(slot: &Value) -> bool {
    children(slot).first().is_some_and(|n| ty(n) == "image")
}

fn lone_caption(slot: &Value) -> Option<&Value> {
    match children(slot) {
        [p] if ty(p) == "paragraph" && !children(p).is_empty() => Some(p),
        _ => None,
    }
}

fn empty_slot() -> Value {
    markdown::node("imageSlot", vec![])
}

fn carousel(node: &Value) -> bool {
    attr(node, "layout") == "carousel"
}

fn limit_error() -> EditError {
    EditError(format!(
        "图片集合最多支持 {MAX_COLUMNS} 列、{MAX_CELLS} 个格子。"
    ))
}

fn row_size(node: &Value) -> Result<usize, EditError> {
    let columns = node["attrs"]["columns"].as_u64().unwrap_or(2);
    if !(1..=MAX_COLUMNS as u64).contains(&columns) {
        return Err(limit_error());
    }
    Ok(if carousel(node) { 1 } else { columns as usize })
}

fn check_collection(node: &Value) -> Result<(), EditError> {
    if ty(node) != "imageCollection" || !matches!(attr(node, "layout"), "grid" | "carousel" | "") {
        return Err(selection_error());
    }
    row_size(node)?;
    let slots = children(node);
    if slots.len() > MAX_CELLS {
        return Err(limit_error());
    }
    for slot in slots {
        // Detaching an image in older notes may have left a caption alone.
        let valid = match children(slot) {
            [] => true,
            [one] => matches!(ty(one), "image" | "paragraph"),
            [image, caption] => ty(image) == "image" && ty(caption) == "paragraph",
            _ => false,
        };
        if ty(slot) != "imageSlot" || !valid {
            return Err(selection_error());
        }
    }
    Ok(())
}

fn slots_mut(node: &mut Value) -> Result<&mut Vec<Value>, EditError> {
    node["content"].as_array_mut().ok_or_else(selection_error)
}

fn pad(slots: &mut Vec<Value>, row: usize) -> Result<(), EditError> {
    let count = slots.len().next_multiple_of(row);
    if count > MAX_CELLS {
        return Err(limit_error());
    }
    slots.resize_with(count, empty_slot);
    Ok(())
}

fn group(photos: Vec<Photo>, columns: usize, carousel: bool) -> Result<Value, EditError> {
    if columns > MAX_COLUMNS || photos.len() > MAX_CELLS {
        return Err(limit_error());
    }
    let mut slots = photos.into_iter().map(Photo::into_slot).collect();
    if !carousel {
        pad(&mut slots, columns)?;
    }
    let mut node = markdown::node("imageCollection", slots);
    node["attrs"] =
        json!({"layout": if carousel { "carousel" } else { "grid" }, "columns": columns});
    Ok(node)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Format, authored_block};
    use OnFilled::{Replace, Swap};
    use PlaceTarget::*;

    fn at(block_index: usize, path: &[usize]) -> SemanticAnchor {
        SemanticAnchor {
            block_index,
            path: path.to_vec(),
            byte_in_value: 0,
        }
    }

    fn image(name: &str) -> Value {
        json!({"type":"image","attrs":{"src":name,"alt":name}})
    }

    fn rich(name: &str) -> Value {
        json!({"type":"image","attrs":{"src":name,"width":"50%","align":"left",
            "caption":name,"captionContent":[{"type":"text","text":name,"marks":[{"type":"bold"}]}]}})
    }

    fn collection(layout: &str, cells: &str) -> Value {
        let slots: Vec<_> = cells.chars().map(|name| {
            if name == '-' { return json!({"type":"imageSlot"}); }
            let name = name.to_string();
            json!({"type":"imageSlot","content":[image(&name),
                {"type":"paragraph","content":[{"type":"text","text":name,"marks":[{"type":"bold"}]}]}]})
        }).collect();
        json!({"type":"imageCollection","attrs":{"layout":layout,"columns":2},"content":slots})
    }

    fn doc(nodes: &[Value]) -> Document {
        Document::open(
            Format::Markdown,
            &nodes
                .iter()
                .map(authored_block)
                .collect::<Vec<_>>()
                .join("\n\n"),
        )
    }

    fn existing(image: SemanticAnchor) -> PlaceSource {
        PlaceSource::Existing { image, copy: false }
    }

    fn new(names: &str) -> PlaceSource {
        PlaceSource::New(names.chars().map(|c| image(&c.to_string())).collect())
    }

    fn cell(index: usize, filled: OnFilled) -> PlaceTarget {
        Cell {
            slot: at(0, &[index]),
            filled,
        }
    }

    fn boundary(at: SemanticAnchor, after: bool, arrange: Arrange) -> PlaceTarget {
        Boundary { at, after, arrange }
    }

    fn order(group: &Value) -> String {
        children(group)
            .iter()
            .map(|slot| {
                children(slot)
                    .first()
                    .map_or("-", |photo| attr(photo, "src"))
            })
            .collect()
    }

    fn assert_caption(slot: &Value, expected: &str) {
        assert_eq!(children(slot).len(), 2);
        let photo = &slot["content"][0];
        assert!(photo["attrs"].get("caption").is_none());
        assert!(photo["attrs"].get("captionContent").is_none());
        assert_eq!(
            slot["content"][1]["content"],
            rich(expected)["attrs"]["captionContent"]
        );
    }

    fn once(
        doc: &mut Document,
        source: PlaceSource,
        target: PlaceTarget,
        expected: SemanticAnchor,
    ) {
        let before = doc.source().to_owned();
        let placed = doc.place_rich_media(source, target).unwrap();
        assert_eq!(placed, expected);
        assert_eq!(ty(get(doc, &placed).unwrap()), "image");
        assert!(doc.undo());
        assert_eq!(doc.source(), before);
        assert!(!doc.undo());
        assert!(doc.redo());
    }

    #[test]
    fn new_images_fill_forward_then_extend_with_complete_rows_or_individual_pages() {
        for (layout, cells, index, incoming, expected) in [
            ("grid", "-a-b", 0, "xyz", "xaybz-"),
            ("grid", "-ab-", 1, "xy", "-xby"),
            ("carousel", "a-b", 0, "xyz", "xybz"),
            ("carousel", "a-b", 1, "x", "axb"),
        ] {
            let mut d = doc(&[collection(layout, cells)]);
            once(
                &mut d,
                new(incoming),
                cell(index, Replace),
                at(0, &[index, 0]),
            );
            let group = get(&d, &at(0, &[])).unwrap();
            assert_eq!(order(group), expected);
            if cells.as_bytes()[index] == b'a' {
                assert_caption(&children(group)[index], "a");
            }
        }
    }

    #[test]
    fn cell_swap_replace_copy_and_empty_destination_move_captions_with_images() {
        for (filled, copy, target, expected) in [
            (Swap, false, 1, "ba--"),
            (Replace, false, 1, "-a--"),
            (Swap, true, 1, "aa--"),
            (Swap, false, 2, "-ba-"),
        ] {
            let mut d = doc(&[collection("grid", "ab--")]);
            let source = PlaceSource::Existing {
                image: at(0, &[0, 0]),
                copy,
            };
            once(&mut d, source, cell(target, filled), at(0, &[target, 0]));
            let group = get(&d, &at(0, &[])).unwrap();
            assert_eq!(order(group), expected);
            for (slot, name) in children(group).iter().zip(expected.chars()) {
                if name == '-' {
                    assert!(slot.get("content").is_none());
                } else {
                    assert_caption(slot, &name.to_string());
                }
            }
        }
    }

    #[test]
    fn gap_absorbs_only_later_holes_and_reorders_without_changing_capacity() {
        for (layout, before, from, index, expected, first) in [
            ("grid", "ab-c", None, 1, "axybc-", 1),
            ("grid", "a-b-", None, 0, "xyab", 0),
            ("carousel", "-ab", None, 2, "-axyb", 2),
            ("grid", "abc-", Some(0), 3, "bca-", 2),
            ("carousel", "abc", Some(2), 0, "cab", 0),
        ] {
            let mut d = doc(&[collection(layout, before)]);
            let source = from.map_or_else(|| new("xy"), |i| existing(at(0, &[i, 0])));
            once(
                &mut d,
                source,
                Gap {
                    collection: at(0, &[]),
                    index,
                },
                at(0, &[first, 0]),
            );
            assert_eq!(order(get(&d, &at(0, &[])).unwrap()), expected);
        }
    }

    #[test]
    fn append_starts_a_new_row_or_page_even_if_there_are_holes() {
        for (layout, expected) in [("grid", "a-xyz-"), ("carousel", "a-xyz")] {
            let mut d = doc(&[collection(layout, "a-")]);
            once(
                &mut d,
                new("xyz"),
                Append {
                    collection: at(0, &[]),
                },
                at(0, &[2, 0]),
            );
            assert_eq!(order(get(&d, &at(0, &[])).unwrap()), expected);
        }
    }

    #[test]
    fn a_carousel_removal_rebases_the_destination_and_keeps_a_final_empty_page() {
        for (before, target, expected, path) in [
            ("abc", cell(2, Replace), "ba", vec![1, 0]),
            ("a-b", cell(1, Swap), "ab", vec![0, 0]),
            (
                "abc",
                Append {
                    collection: at(0, &[]),
                },
                "bca",
                vec![2, 0],
            ),
            ("a", boundary(at(0, &[]), true, Arrange::Grid), "-", vec![]),
        ] {
            let mut d = doc(&[collection("carousel", before)]);
            let placed = at(usize::from(path.is_empty()), &path);
            once(&mut d, existing(at(0, &[0, 0])), target, placed.clone());
            assert_eq!(order(get(&d, &at(0, &[])).unwrap()), expected);
            let image = get(&d, &placed).unwrap();
            assert_eq!(attr(image, "src"), "a");
            if path.is_empty() {
                assert_eq!(image["attrs"]["caption"], "a");
                assert_eq!(
                    image["attrs"]["captionContent"],
                    rich("a")["attrs"]["captionContent"]
                );
            }
        }
    }

    #[test]
    fn standalone_replacement_only_changes_the_image_resource() {
        let mut original = rich("a");
        original["attrs"]["title"] = "old".into();
        let mut d = doc(&[original]);
        once(
            &mut d,
            new("x"),
            Image {
                image: at(0, &[]),
                filled: Replace,
            },
            at(0, &[]),
        );
        let result = get(&d, &at(0, &[])).unwrap();
        for key in ["caption", "captionContent", "width", "align"] {
            assert_eq!(result["attrs"][key], rich("a")["attrs"][key]);
        }
        assert_eq!(attr(result, "src"), "x");
        assert_eq!(attr(result, "alt"), "x");
        assert_eq!(attr(result, "title"), "");
    }

    #[test]
    fn slot_and_block_swap_in_both_directions_and_copy_has_one_caption() {
        for (from_slot, copy) in [(true, false), (false, false), (false, true)] {
            let mut d = doc(&[collection("grid", "a-"), rich("b")]);
            let standalone = at(1, &[]);
            let slot = at(0, &[0, 0]);
            let (source, target, placed) = if from_slot {
                (
                    existing(slot),
                    Image {
                        image: standalone.clone(),
                        filled: Swap,
                    },
                    standalone.clone(),
                )
            } else {
                (
                    PlaceSource::Existing {
                        image: standalone.clone(),
                        copy,
                    },
                    cell(usize::from(copy), Swap),
                    at(0, &[usize::from(copy), 0]),
                )
            };
            once(&mut d, source, target, placed);
            assert_caption(get(&d, &at(0, &[usize::from(copy)])).unwrap(), "b");
            let expected = if copy { "b" } else { "a" };
            let image = get(&d, &standalone).unwrap();
            assert_eq!(attr(image, "src"), expected);
            assert_eq!(
                image["attrs"]["captionContent"],
                rich(expected)["attrs"]["captionContent"]
            );
        }
    }

    #[test]
    fn beside_inherits_layout_and_places_the_original_at_the_opposite_edge() {
        for (after, incoming, expected, original) in [(true, "x", "ax", 0), (false, "xy", "xya", 2)]
        {
            let mut d = doc(&[rich("a")]);
            once(
                &mut d,
                new(incoming),
                Beside {
                    image: at(0, &[]),
                    after,
                },
                at(0, &[usize::from(after), 0]),
            );
            let group = get(&d, &at(0, &[])).unwrap();
            assert_eq!(order(group), expected);
            assert_eq!(group["attrs"]["columns"], expected.len());
            assert_eq!(attr(group, "layout"), "grid");
            assert_eq!(attr(group, "width"), "50%");
            assert_eq!(attr(group, "align"), "left");
            assert_caption(&children(group)[original], "a");
        }
    }

    #[test]
    fn boundary_respects_arrangement_and_single_image_in_an_empty_note() {
        for (arrange, expected) in [
            (Arrange::Separate, "abcd"),
            (Arrange::Grid, "abcd--"),
            (Arrange::Carousel, "abcd"),
        ] {
            let mut d = Document::open(Format::Markdown, "相邻段落");
            let path = if arrange == Arrange::Separate {
                vec![]
            } else {
                vec![0, 0]
            };
            once(
                &mut d,
                new("abcd"),
                boundary(at(0, &[]), false, arrange),
                at(0, &path),
            );
            if arrange == Arrange::Separate {
                assert_eq!(d.block_slice().len(), 5);
                for (i, name) in expected.chars().enumerate() {
                    assert_eq!(attr(get(&d, &at(i, &[])).unwrap(), "src"), name.to_string());
                }
            } else {
                let group = get(&d, &at(0, &[])).unwrap();
                assert_eq!(order(group), expected);
                if arrange == Arrange::Grid {
                    assert_eq!(group["attrs"]["columns"], 3);
                } else {
                    assert_eq!(attr(group, "layout"), "carousel");
                }
            }
            let mut empty = Document::open(Format::Markdown, "");
            once(
                &mut empty,
                new("a"),
                boundary(at(0, &[]), true, arrange),
                at(0, &[]),
            );
        }
    }

    #[test]
    fn moving_within_a_callout_rebases_a_nested_slot_and_boundary() {
        let callout = json!({"type":"githubAlert","attrs":{"type":"note"},
            "content":[rich("a"),collection("grid","--"),{"type":"paragraph"}]});
        let mut d = doc(&[callout.clone()]);
        once(
            &mut d,
            existing(at(0, &[0])),
            Cell {
                slot: at(0, &[1, 1]),
                filled: Swap,
            },
            at(0, &[0, 1, 0]),
        );
        assert_caption(get(&d, &at(0, &[0, 1])).unwrap(), "a");
        let mut d = doc(&[callout]);
        once(
            &mut d,
            existing(at(0, &[0])),
            boundary(at(0, &[2]), false, Arrange::Separate),
            at(0, &[1]),
        );
        assert_eq!(attr(get(&d, &at(0, &[1])).unwrap(), "src"), "a");
    }

    #[test]
    fn cross_root_moves_preserve_intervening_bytes_and_undo_in_one_step() {
        for middle in ["", "正文  **原样**\r\n\r\n# 标题\r\n\r\n"] {
            let source = format!(
                "{}\r\n\r\n{middle}{}",
                authored_block(&rich("a")),
                authored_block(&collection("grid", "--"))
            );
            let mut d = Document::open(Format::Markdown, &source);
            let last = d.block_slice().len() - 1;
            once(
                &mut d,
                existing(at(0, &[])),
                Cell {
                    slot: at(last, &[0]),
                    filled: Replace,
                },
                at(last - 1, &[0, 0]),
            );
            assert!(d.source().contains(middle));
            assert_caption(get(&d, &at(last - 1, &[0])).unwrap(), "a");
        }
    }

    #[test]
    fn native_caption_round_trip_preserves_marks_breaks_and_the_collection_caption() {
        let mut d = Document::empty(Format::NoteBoard);
        let runs = json!([
            {"type":"text","text":"湖面","marks":[{"type":"bold"}]},
            {"type":"hardBreak"},
            {"type":"text","text":"倒影","marks":[{"type":"italic"}]}
        ]);
        let source = json!({"type":"image","attrs":{
            "src":"a.png","caption":"湖面\n倒影","captionContent":runs
        }});
        d.place_rich_media(
            PlaceSource::New(vec![source, image("b.png")]),
            boundary(at(0, &[]), false, Arrange::Grid),
        )
        .unwrap();
        let mut d = Document::open(Format::NoteBoard, &d.serialize());
        let slot = get(&d, &at(0, &[0])).unwrap();
        assert_eq!(slot["content"][1]["content"], runs);
        assert!(slot["content"][0]["attrs"].get("caption").is_none());
        let mut group = get(&d, &at(0, &[])).unwrap().clone();
        group["attrs"]["caption"] = "合照".into();
        let source = format!(
            "#!noteboard 1\n@block {}\n@child {}\n@child {}\n",
            json!({"type":"imageCollection","attrs":group["attrs"]}),
            group["content"][0],
            group["content"][1]
        );
        d = Document::open(Format::NoteBoard, &source);
        once(
            &mut d,
            existing(at(0, &[0, 0])),
            boundary(at(0, &[]), false, Arrange::Separate),
            at(0, &[]),
        );
        let reopened = Document::open(Format::NoteBoard, &d.serialize());
        let standalone = get(&reopened, &at(0, &[])).unwrap();
        assert_eq!(attr(standalone, "caption"), "湖面\n倒影");
        assert_eq!(standalone["attrs"]["captionContent"], runs);
        let grid = get(&reopened, &at(1, &[])).unwrap();
        assert_eq!(attr(grid, "caption"), "合照");
        assert_eq!(order(grid), "-b.png");
    }

    #[test]
    fn standalone_swap_and_replace_follow_the_original_block_addresses() {
        for (filled, copy, expected) in [
            (Swap, false, "ba"),
            (Replace, false, "a"),
            (Swap, true, "aa"),
        ] {
            let mut d = doc(&[rich("a"), rich("b")]);
            let source = PlaceSource::Existing {
                image: at(0, &[]),
                copy,
            };
            once(
                &mut d,
                source,
                Image {
                    image: at(1, &[]),
                    filled,
                },
                at(expected.len() - 1, &[]),
            );
            assert_eq!(d.block_slice().len(), expected.len());
            for (i, name) in expected.chars().enumerate() {
                let photo = get(&d, &at(i, &[])).unwrap();
                assert_eq!(attr(photo, "src"), name.to_string());
                assert_eq!(
                    photo["attrs"]["captionContent"],
                    rich(&name.to_string())["attrs"]["captionContent"]
                );
            }
        }
    }

    #[test]
    fn overlap_is_a_no_op_even_for_copy() {
        for (source, target) in [
            (
                at(0, &[]),
                Beside {
                    image: at(0, &[]),
                    after: true,
                },
            ),
            (
                at(0, &[]),
                Image {
                    image: at(0, &[]),
                    filled: Replace,
                },
            ),
            (
                at(1, &[0, 0]),
                Cell {
                    slot: at(1, &[0]),
                    filled: Swap,
                },
            ),
        ] {
            for copy in [false, true] {
                let mut d = doc(&[rich("a"), collection("grid", "b-")]);
                let before = d.source().to_owned();
                let placed = d
                    .place_rich_media(
                        PlaceSource::Existing {
                            image: source.clone(),
                            copy,
                        },
                        target.clone(),
                    )
                    .unwrap();
                assert_eq!(placed, source);
                assert_eq!(before, d.source());
                assert!(!d.undo());
            }
        }
    }

    #[test]
    fn a_lone_caption_survives_filling_copying_and_swapping() {
        let caption = json!({"type":"paragraph","content":[
            {"type":"text","text":"old","marks":[{"type":"italic"}]}
        ]});
        let mut grid = collection("grid", "a-");
        grid["content"][1]["content"] = json!([caption]);
        for (source, copy) in [(image("b"), false), (rich("b"), true), (rich("b"), false)] {
            let mut d = doc(&[grid.clone(), source.clone()]);
            once(
                &mut d,
                PlaceSource::Existing {
                    image: at(1, &[]),
                    copy,
                },
                cell(1, if copy { Replace } else { Swap }),
                at(0, &[1, 0]),
            );
            let slot = get(&d, &at(0, &[1])).unwrap();
            assert_eq!(attr(&children(slot)[0], "src"), "b");
            if copy || attr(&source, "caption").is_empty() {
                assert_eq!(children(slot)[1], caption);
                if copy {
                    assert_eq!(get(&d, &at(1, &[])).unwrap(), &source);
                } else {
                    assert_eq!(d.block_slice().len(), 1);
                }
            } else {
                assert_caption(slot, "b");
                assert_eq!(get(&d, &at(1, &[])).unwrap(), &caption);
            }
        }
        for filled in [Swap, Replace] {
            let mut d = doc(&[grid.clone()]);
            once(
                &mut d,
                existing(at(0, &[0, 0])),
                cell(1, filled),
                at(0, &[1, 0]),
            );
            assert_eq!(
                children(get(&d, &at(0, &[0])).unwrap()),
                std::slice::from_ref(&caption)
            );
            assert_caption(get(&d, &at(0, &[1])).unwrap(), "a");
        }
    }

    #[test]
    fn moving_the_only_photo_out_leaves_a_writable_container() {
        for kind in ["blockquote", "githubAlert", "disclosure"] {
            let container = json!({"type":kind,"content":[image("a")]});
            let mut d = doc(&[collection("grid", "--"), container]);
            once(
                &mut d,
                existing(at(1, &[0])),
                cell(0, Replace),
                at(0, &[0, 0]),
            );
            let root = get(&d, &at(1, &[])).unwrap();
            assert_eq!(ty(root), kind);
            assert_eq!(children(root), &[json!({"type":"paragraph"})]);
            assert_eq!(attr(get(&d, &at(0, &[0, 0])).unwrap(), "src"), "a");
        }
    }

    #[test]
    fn moving_to_an_adjacent_boundary_or_the_end_of_a_carousel_is_a_no_op() {
        let mut markdown = Document::open(Format::Markdown, "![a](a.png)\n\n![b](b.png)");
        let mut nested = doc(&[json!({"type":"blockquote","content":[image("a"), image("b")]})]);
        let unchanged = |d: &mut Document, from: SemanticAnchor, target| {
            let before = d.source().to_owned();
            let revision = d.revision();
            assert_eq!(
                d.place_rich_media(existing(from.clone()), target).unwrap(),
                from
            );
            assert_eq!(d.source(), before);
            assert_eq!(d.revision(), revision);
            assert!(!d.undo());
        };
        for (from, to, after) in [(0, 1, false), (1, 0, true)] {
            unchanged(
                &mut markdown,
                at(from, &[]),
                boundary(at(to, &[]), after, Arrange::Separate),
            );
            unchanged(
                &mut nested,
                at(0, &[from]),
                boundary(at(0, &[to]), after, Arrange::Separate),
            );
        }
        for pages in ["a", "abc"] {
            let mut d = doc(&[collection("carousel", pages)]);
            let last = at(0, &[pages.len() - 1, 0]);
            let append = Append {
                collection: at(0, &[]),
            };
            unchanged(&mut d, last.clone(), append.clone());
            once(
                &mut d,
                PlaceSource::Existing {
                    image: last,
                    copy: true,
                },
                append,
                at(0, &[pages.len(), 0]),
            );
            assert_eq!(
                order(get(&d, &at(0, &[])).unwrap()),
                format!("{pages}{}", &pages[pages.len() - 1..])
            );
        }
    }

    #[test]
    fn invalid_inputs_and_capacity_errors_leave_source_and_history_intact() {
        let full = collection("grid", &"-".repeat(MAX_CELLS));
        let mut d = doc(&[image("a"), full]);
        let before = d.source().to_owned();
        for (source, target) in [
            (
                existing(at(0, &[])),
                Append {
                    collection: at(1, &[]),
                },
            ),
            (
                new("xy"),
                Image {
                    image: at(0, &[]),
                    filled: Replace,
                },
            ),
            (
                new(&"x".repeat(MAX_COLUMNS)),
                Beside {
                    image: at(0, &[]),
                    after: true,
                },
            ),
            (
                new("xy"),
                Cell {
                    slot: at(1, &[MAX_CELLS - 1]),
                    filled: Replace,
                },
            ),
            (
                new("x"),
                Gap {
                    collection: at(1, &[]),
                    index: usize::MAX,
                },
            ),
            (new(""), boundary(at(0, &[]), true, Arrange::Separate)),
            (
                PlaceSource::New(vec![image("b"), json!({"type":"paragraph"})]),
                Cell {
                    slot: at(1, &[0]),
                    filled: Replace,
                },
            ),
        ] {
            assert!(d.place_rich_media(source, target).is_err());
            assert_eq!(before, d.source());
            assert!(!d.undo());
        }
    }
}
