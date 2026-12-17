import type { PdfPagePreferences } from '../../core/ipc/types';
import { isPdfPaper } from '../../core/pdfPaper';
import { DEFAULT_PDF, type PdfOptions } from './model';

const ranges = { marginMm: [0, 40], horizontalMarginMm: [0, 40], fontPt: [8, 24], lineHeight: [1, 2.5], paragraphSpacingEm: [0, 2] } as const;

export function validPdfFont(value: unknown): value is string {
  return typeof value === 'string' && value.length <= 128 && !/\p{Cc}/u.test(value);
}

/** A family is a single CSS string, never a user-supplied list or declaration. */
export function pdfFontStack(family: string) {
  return validPdfFont(family) && family ? JSON.stringify(family) + ', var(--export-body-font, sans-serif)' : '';
}

/** A fresh session restores only valid page fields, never document-specific state. */
export function restorePdfOptions(saved: unknown): PdfOptions {
  const options = { ...DEFAULT_PDF, items: {} };
  if (!saved || typeof saved !== 'object' || Array.isArray(saved)) return options;
  const values = saved as Record<string, unknown>;
  for (const key of Object.keys(ranges) as Array<keyof typeof ranges>) {
    const value = values[key], [min, max] = ranges[key];
    if (typeof value === 'number' && Number.isFinite(value) && value >= min && value <= max) options[key] = value;
  }
  if (isPdfPaper(values.paper)) options.paper = values.paper;
  if (validPdfFont(values.fontFamily)) options.fontFamily = values.fontFamily;
  if (typeof values.landscape === 'boolean') options.landscape = values.landscape;
  if (typeof values.pageNumbers === 'boolean') options.pageNumbers = values.pageNumbers;
  if (['top-left', 'top-center', 'top-right', 'bottom-left', 'bottom-center', 'bottom-right'].includes(values.pageNumberPosition as string)) {
    options.pageNumberPosition = values.pageNumberPosition as PdfPagePreferences['pageNumberPosition'];
  }
  if (['number', 'total', 'dashes'].includes(values.pageNumberStyle as string)) {
    options.pageNumberStyle = values.pageNumberStyle as PdfPagePreferences['pageNumberStyle'];
  }
  return options;
}
