import { isRichDocument } from '../../core/docKind';
import { getEditorCapabilities } from '../../core/editor/editorRegistry';
import { useDocumentStore } from '../../stores/documentStore';
import { useWindowStore } from '../../stores/windowStore';
import { readMarkdownSnapshot } from '../editor-md/readDocumentSnapshot';
import { getMdTipTapEditor } from '../editor-md/editorInstances';
import { getEditorNativeMetadata, serializeNativeNode } from '../editor-md/editorDocumentCodec';
import type { ExportSnapshot } from './model';

export async function captureDocument(key: string, signal?: AbortSignal): Promise<ExportSnapshot> {
  // Give the dialog a paint before materializing the immutable document snapshot.
  await new Promise<void>(resolve => requestAnimationFrame(() => setTimeout(resolve, 0)));
  signal?.throwIfAborted();
  const document = useDocumentStore.getState().getDocument(key);
  const tab = useWindowStore.getState().tabs.find(tab => tab.key === key);
  if (!tab || !document) throw new Error('当前文档暂时无法导出');
  const nativeEditor = tab.kind === 'noteboard' && tab.viewMode !== 'source' ? getMdTipTapEditor(key) : undefined;
  const content = isRichDocument(tab.kind) ? readMarkdownSnapshot(key) : null;
  // Capture the immutable node and its metadata together. Only a native copy
  // needs the original records and authoring source in addition to the JSON.
  let nativeCopySource: ExportSnapshot['nativeCopySource'];
  if (nativeEditor && !nativeEditor.isDestroyed) {
    const node = nativeEditor.state.doc, metadata = getEditorNativeMetadata(nativeEditor);
    nativeCopySource = () => serializeNativeNode(node, '', metadata);
  }
  const capability = getEditorCapabilities(key);
  const snapshot = content == null && capability ? await capability.flush('export') : null;
  if (content == null && capability && snapshot?.content == null) throw new Error('当前文档暂时无法导出');
  const captured = content ?? snapshot?.content ?? document.content;
  if (captured == null) throw new Error('当前文档没有可导出的文本');
  return { title: tab.displayName, baseDirectory: document.dirPath ?? '', source: captured, nativeCopySource,
    ...(key.startsWith('untitled:') ? {} : { sourcePath: key }),
    inputFormat: tab.kind === 'noteboard' ? 'noteboard' : 'markdown' };
}
