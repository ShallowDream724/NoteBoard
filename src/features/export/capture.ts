import { isRichDocument } from '../../core/docKind';
import { getEditorCapabilities } from '../../core/editor/editorRegistry';
import { useDocumentStore } from '../../stores/documentStore';
import { useWindowStore } from '../../stores/windowStore';
import { readMarkdownSnapshot } from '../editor-md/readDocumentSnapshot';
import type { ExportSnapshot } from './model';

export async function captureDocument(key: string, signal?: AbortSignal): Promise<ExportSnapshot> {
  // Give the dialog a paint before materializing the immutable document snapshot.
  await new Promise<void>(resolve => requestAnimationFrame(() => setTimeout(resolve, 0)));
  signal?.throwIfAborted();
  const document = useDocumentStore.getState().getDocument(key);
  const tab = useWindowStore.getState().tabs.find(tab => tab.key === key);
  if (!tab || !document) throw new Error('当前文档暂时无法导出');
  const content = isRichDocument(tab.kind) ? readMarkdownSnapshot(key) : null;
  const capability = getEditorCapabilities(key);
  const snapshot = content == null && capability ? await capability.flush('export') : null;
  if (content == null && capability && snapshot?.content == null) throw new Error('当前文档暂时无法导出');
  const captured = content ?? snapshot?.content ?? document.content;
  if (captured == null) throw new Error('当前文档没有可导出的文本');
  return { title: tab.displayName, baseDirectory: document.dirPath ?? '', source: captured,
    inputFormat: tab.kind === 'noteboard' ? 'noteboard' : 'markdown' };
}
