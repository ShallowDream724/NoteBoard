import { IMAGE_EDIT_HISTORY_LIMIT, type ImageEditHistory, type ImageEditOperation, type ImageEditSnapshot } from './model';

type ArchivedSnapshot = {
  recipe: Omit<ImageEditSnapshot['recipe'], 'operations'>;
  operations: readonly number[];
  nextMarker: number;
};
interface DraftArchive {
  version: 1;
  operations: readonly ImageEditOperation[];
  present: ArchivedSnapshot;
  past: readonly ArchivedSnapshot[];
  future: readonly ArchivedSnapshot[];
}

export function archiveImageDraft(history: ImageEditHistory): string {
  const indexes = new Map<ImageEditOperation, number>();
  const operations: ImageEditOperation[] = [];
  const pack = (state: ImageEditSnapshot): ArchivedSnapshot => {
    const { operations: snapshot, ...recipe } = state.recipe;
    const references = snapshot.map(operation => {
      const existing = indexes.get(operation);
      if (existing !== undefined) return existing;
      const index = operations.length;
      operations.push(operation);
      indexes.set(operation, index);
      return index;
    });
    return { recipe, operations: references, nextMarker: state.nextMarker };
  };
  const archive: DraftArchive = {
    version: 1, operations, present: pack(history.present),
    past: history.past.map(pack), future: history.future.map(pack),
  };
  return JSON.stringify(archive);
}

export function restoreImageDraft(data: string): ImageEditHistory {
  const archive = JSON.parse(data) as Partial<DraftArchive> | null;
  const invalid = () => new Error('图片暂存格式无效');
  if (archive?.version !== 1 || !Array.isArray(archive.operations) || !archive.present
      || !Array.isArray(archive.past) || !Array.isArray(archive.future)
      || archive.past.length + archive.future.length > IMAGE_EDIT_HISTORY_LIMIT) throw invalid();
  const operations: readonly ImageEditOperation[] = archive.operations;
  for (const operation of operations) {
    if (!operation || typeof operation.id !== 'string' || typeof operation.type !== 'string') throw invalid();
  }
  const unpack = (value: ArchivedSnapshot): ImageEditSnapshot => {
    if (value?.recipe?.version !== 1 || !value.recipe.crop || !Array.isArray(value.operations)
        || !Number.isInteger(value.nextMarker) || value.nextMarker < 1
        || !Number.isInteger(value.recipe.sourceWidth) || value.recipe.sourceWidth < 1
        || !Number.isInteger(value.recipe.sourceHeight) || value.recipe.sourceHeight < 1) throw invalid();
    const decoded = value.operations.map(index => {
      if (!Number.isInteger(index) || index < 0 || index >= operations.length) throw invalid();
      return operations[index];
    });
    return { recipe: { ...value.recipe, operations: decoded }, nextMarker: value.nextMarker };
  };
  return { present: unpack(archive.present), past: archive.past.map(unpack), future: archive.future.map(unpack) };
}
