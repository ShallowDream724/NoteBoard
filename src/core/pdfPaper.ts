/** Physical sheet dimensions in millimetres, before rotation. */
export const PDF_PAPERS = {
  A3: [297, 420], A4: [210, 297], A5: [148, 210], A6: [105, 148],
  B4: [250, 353], B5: [176, 250], B6: [125, 176],
  'JIS-B4': [257, 364], 'JIS-B5': [182, 257],
  Letter: [215.9, 279.4], Legal: [215.9, 355.6], Tabloid: [279.4, 431.8],
} as const;
export type PdfPaper = keyof typeof PDF_PAPERS;

export function isPdfPaper(value: unknown): value is PdfPaper {
  return typeof value === 'string' && Object.prototype.hasOwnProperty.call(PDF_PAPERS, value);
}

const names: Partial<Record<PdfPaper, string>> = {
  'JIS-B4': '日规 B4', 'JIS-B5': '日规 B5',
  Letter: '美国信纸 Letter', Legal: '美国法律纸 Legal', Tabloid: '小报纸 Tabloid',
};

export const paperChoices = (Object.keys(PDF_PAPERS) as PdfPaper[]).map(value => {
  const [width, height] = PDF_PAPERS[value];
  return { value, label: `${names[value] ?? value} · ${width} × ${height} mm` };
});
