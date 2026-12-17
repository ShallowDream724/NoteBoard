import { rebaseDocumentReferences } from '../../core/documentReferences';
import { decodeNativeFile, encodeNativeDocument } from '../../core/nativeDocument';
import { markdownLinkPath, parentDirectory, relativeDocumentPath } from '../document-format/nativeLink';
import { sameKey } from '../explorer/pathUtils';

export interface NativeCopyDestination {
  sourcePath?: string;
  destination: string;
}

/** Keep the paths of external resources when copying across directories. */
export function prepareNativeDocumentCopy(source: string, directory: string, { sourcePath, destination }: NativeCopyDestination): string {
  const baseDirectory = directory || (sourcePath ? parentDirectory(sourcePath) : '');
  if (!baseDirectory || sameKey(baseDirectory, parentDirectory(destination))) return source;

  const { document, metadata } = decodeNativeFile(source);
  rebaseDocumentReferences(document, baseDirectory);
  const markdown = sourcePath ? markdownLinkPath(sourcePath, metadata) : null;
  if (markdown && metadata.markdown) {
    const relativeLink = { ...metadata.markdown, path: relativeDocumentPath(destination, markdown) };
    // A relative path can only resolve to a target on the same drive or UNC share.
    metadata.markdown = sameKey(markdown, markdownLinkPath(destination, { markdown: relativeLink }))
      ? relativeLink : { ...relativeLink, path: markdown.replace(/\\/g, '/') };
  }
  return encodeNativeDocument(document, metadata);
}
