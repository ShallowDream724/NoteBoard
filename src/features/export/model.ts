import type { PdfPagePreferences } from '../../core/ipc/types';

export type ItemMode = 'auto' | 'fit' | 'wrap' | 'columns' | 'original';
export interface PdfOptions extends PdfPagePreferences {
  items: Record<string, ItemMode>;
}
export const DEFAULT_PAGE: PdfPagePreferences = {
  paper: 'A4', landscape: false, marginMm: 12, horizontalMarginMm: 12, fontFamily: '', fontPt: 10.5, lineHeight: 1.4, paragraphSpacingEm: 0.65,
  pageNumbers: true, pageNumberPosition: 'bottom-center', pageNumberStyle: 'number',
};
export const DEFAULT_PDF: PdfOptions = { ...DEFAULT_PAGE, items: {} };
export interface ExportItem { id: string; kind: 'formula' | 'table' | 'diagram'; label: string }
export interface LayoutIssue { id: string; message: string; blocking: boolean }
export type ExportInputFormat = 'markdown' | 'noteboard';
export interface ExportSnapshot {
  title: string;
  baseDirectory: string;
  source: string | import('@tiptap/core').JSONContent;
  inputFormat: ExportInputFormat;
}
export interface ExportDocument { title: string; html: string; items: ExportItem[]; baseDirectory: string; markdown: string; source?: string | import('@tiptap/core').JSONContent; inputFormat?: ExportInputFormat; richSummary?: import('./richProjection').RichExportSummary }
export interface PdfPayload { html: string; options: PdfOptions; title: string; fontCss: string }
export interface ItemLocation { id: string; page: number; rect: [number, number, number, number] }
export interface LayoutReport { issues: LayoutIssue[]; adjustable: string[] }
export interface PdfReceipt extends LayoutReport { id: string; revision: number; size: number; pages: number; locations: ItemLocation[] }
export function paperSize(options: PdfOptions) {
  const size = options.paper === 'Letter' ? [215.9, 279.4] : [210, 297];
  return options.landscape ? size.reverse() : size;
}
