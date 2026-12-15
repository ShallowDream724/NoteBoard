use super::{
    Document, EditError, SemanticAnchor, node_at_mut, project_change, selection_error, ty,
};

impl Document {
    /// Move the image node, including its own attributes and marks, next to
    /// its collection. The slot and its optional paragraph stay in place.
    pub fn detach_rich_image(&mut self, at: &SemanticAnchor, after: bool) -> Result<(), EditError> {
        let [path @ .., slot, image] = at.path.as_slice() else {
            return Err(selection_error());
        };
        let block = self
            .block_slice()
            .get(at.block_index)
            .ok_or_else(selection_error)?;
        let mut roots = vec![block.node.clone().ok_or_else(selection_error)?];
        let (siblings, index) = if let Some((&index, parent)) = path.split_last() {
            let container = node_at_mut(&mut roots[0], parent).ok_or_else(selection_error)?;
            (
                container["content"]
                    .as_array_mut()
                    .ok_or_else(selection_error)?,
                index,
            )
        } else {
            (&mut roots, 0)
        };
        let group = siblings
            .get_mut(index)
            .filter(|n| ty(n) == "imageCollection")
            .ok_or_else(selection_error)?;
        let cell = group["content"]
            .get_mut(*slot)
            .filter(|n| ty(n) == "imageSlot")
            .ok_or_else(selection_error)?;
        let nodes = cell["content"].as_array_mut().ok_or_else(selection_error)?;
        if !nodes.get(*image).is_some_and(|n| ty(n) == "image") {
            return Err(selection_error());
        }
        let photo = nodes.remove(*image);
        if nodes.is_empty() {
            cell.as_object_mut()
                .ok_or_else(selection_error)?
                .remove("content");
        }
        siblings.insert(index + usize::from(after), photo);
        project_change(self, block.edit_range(), &roots)?.commit(self)
    }
}
