export interface ImageEditorSaveMetadata {
  extension: 'png' | 'jpg' | 'webp';
  mimeType: string;
  width: number;
  height: number;
}
export interface ImageEditorOptions {
  key: string;
  src: string | Blob;
  name?: string;
  saveLabel?: string;
  onSave(blob: Blob, metadata: ImageEditorSaveMetadata, signal?: AbortSignal): Promise<boolean | void>;
  onSaveCopy?(blob: Blob, metadata: ImageEditorSaveMetadata, signal?: AbortSignal): Promise<boolean | void>;
  onCloseCancelled?(): void;
}
export type ImageEditorClose = 'discard' | 'suspend' | 'saved';
export interface ImageEditorController {
  suspend(): void;
  requestClose(token?: number): boolean;
  resumeClose(): void;
}
