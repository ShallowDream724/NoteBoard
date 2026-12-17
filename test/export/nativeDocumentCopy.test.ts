import { describe, expect, it } from 'vitest';
import { decodeNativeFile, encodeNativeDocument, type NativeMetadata } from '../../src/core/nativeDocument';
import { markdownLinkPath } from '../../src/features/document-format/nativeLink';
import { prepareNativeDocumentCopy } from '../../src/features/export/nativeDocumentCopy';

describe('native document copies', () => {
  const sourcePath = 'C:\\notes\\memo.nb';
  const metadata: NativeMetadata = {
    markdown: { path: './memo.md', baselineHash: 'previous', projectionVersion: 1 },
    authoring: { version: 1, source: '# Memo' },
    extension: { path: 'custom/value', opaque: ['a', 7] },
  };
  const source = encodeNativeDocument({ type: 'doc', content: [
    { type: 'image', attrs: { src: './assets/photo.png' } },
    { type: 'futureBlock', custom: { path: './other/path' } },
  ] }, metadata);

  it('keeps the original native source for a copy in the same directory', () => {
    const raw = source.replaceAll('\n', '\r\n') + 'invalid source record\r\n';
    const result = prepareNativeDocumentCopy(raw, 'C:\\notes', { sourcePath, destination: 'c:\\NOTES\\copy.nb' });
    expect(result).toBe(raw);
  });

  it('retargets the linked Markdown and the image while preserving the rest of the document', () => {
    const destination = 'C:\\exports\\copy.nb';
    const copy = decodeNativeFile(prepareNativeDocumentCopy(source, 'C:\\notes', { sourcePath, destination }));
    expect(copy.metadata).toEqual({ ...metadata, markdown: { ...metadata.markdown, path: '../notes/memo.md' } });
    expect(markdownLinkPath(destination, copy.metadata)).toBe(markdownLinkPath(sourcePath, metadata));
    expect(copy.document.content).toEqual([
      { type: 'image', attrs: { src: 'C:/notes/assets/photo.png' } },
      { type: 'futureBlock', custom: { path: './other/path' } },
    ]);
  });

  it('keeps a cross-share Markdown link absolute when no relative path resolves to it', () => {
    const sourcePath = '\\\\server\\one\\notes\\memo.nb';
    const destination = '\\\\server\\two\\exports\\copy.nb';
    const { metadata: copyMetadata } = decodeNativeFile(prepareNativeDocumentCopy(source, '', { sourcePath, destination }));
    expect(markdownLinkPath(destination, copyMetadata)).toBe('\\\\server\\one\\notes\\memo.md');
  });
});
