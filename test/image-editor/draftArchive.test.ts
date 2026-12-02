import { describe, expect, it } from 'vitest';
import { archiveImageDraft, restoreImageDraft } from '../../src/features/image-editor/draftArchive';
import { commitImageEdit, createImageEditHistory, createImageEditRecipe, redoImageEdit, undoImageEdit, type ImageEditOperation } from '../../src/features/image-editor/model';

describe('specialty image drafts', () => {
  it('restores the undo tree and deduplicates immutable strokes across states', () => {
    const start = createImageEditRecipe(100, 100);
    const line: ImageEditOperation = {
      type: 'line', id: 'line-1', points: [{ x: 1, y: 1 }, { x: 7, y: 9 }],
      style: { width: 2, color: '#ff0000', pattern: 'solid' },
    };
    const marked = { ...start, operations: [line] };
    const history = commitImageEdit(
      commitImageEdit(createImageEditHistory(start), marked, 4),
      { ...marked, rotation: 1 },
    );
    const before = undoImageEdit(history);
    const archive = archiveImageDraft(before);
    expect(JSON.parse(archive).operations).toHaveLength(1);
    const restored = restoreImageDraft(archive);
    expect(restored).toEqual(before);
    expect(redoImageEdit(restored).present.recipe.rotation).toBe(1);
    expect(restored.present.recipe.operations[0]).toBe(restored.future[0].recipe.operations[0]);
    expect(undoImageEdit(restored).present.recipe.operations).toHaveLength(0);
  });
});
