import { invoke } from '@tauri-apps/api/core';
import { createLayoutSession } from './layout';
import { listen } from '@tauri-apps/api/event';
import { paperSize, type PdfPayload, type PdfOptions } from './model';
import './document.css';
import { waitForExportFonts } from './fontsReady';
import { pdfFontStack } from './pdfPreferences';
import { syncUserFontFaces } from '../../app/userFontFaces';
import type { FontFamily } from '../../core/ipc/types';

async function prepareFonts(root: HTMLElement) {
  // The hidden pagination window has its own FontFaceSet. Reuse the host's
  // inventory, including any refresh made while the print dialog was open.
  const fonts = await invoke<FontFamily[]>('list_system_fonts').catch(() => []);
  syncUserFontFaces(fonts);
  await waitForExportFonts(root);
}

async function render() {
  const id = location.hash.slice(1);
  try {
    const payload = await invoke<PdfPayload>('pdf_payload', { id });
    const { options } = payload;
    const style = document.createElement('style'); style.textContent = payload.fontCss; document.head.append(style);
    document.title = payload.title;
    const applyTypography = (options: PdfOptions) => {
      // System print uses CSS margin boxes. PDF page numbers are drawn separately.
      document.head.querySelector('style#nb-system-print-page')?.remove();
      document.documentElement.style.setProperty('--export-font-family', pdfFontStack(options.fontFamily));
      document.documentElement.style.setProperty('--export-font', `${options.fontPt}pt`);
      document.documentElement.style.setProperty('--export-line', String(options.lineHeight));
      document.documentElement.style.setProperty('--export-paragraph-spacing', `${options.paragraphSpacingEm}em`);
      document.documentElement.style.setProperty('--export-paragraph-before', '0em');
      document.documentElement.style.setProperty('--export-width', `${paperSize(options)[0] - options.horizontalMarginMm * 2}mm`);
    };
    // Establish final metrics before fonts/layout are resolved for the first time.
    applyTypography(options);
    const root = document.getElementById('document')!; root.innerHTML = payload.html;
    const layout = createLayoutSession(root);
    let family = options.fontFamily;
    const update = async (options: PdfOptions, revision: number) => {
      try {
        applyTypography(options);
        if (family !== options.fontFamily) {
          await prepareFonts(root);
          family = options.fontFamily;
        }
        await invoke('pdf_layout_started', { id, revision });
        const report = await layout.update(options);
        await invoke('pdf_ready', { id, revision, ...report, error: null });
      } catch (error) { await invoke('pdf_ready', { id, revision, issues: [], adjustable: [], error: String(error) }); }
    };
    await listen<{ options: PdfOptions; revision: number }>('export-options', ({ payload }) => void update(payload.options, payload.revision));
    await prepareFonts(root);
    await Promise.all(Array.from(root.querySelectorAll('img')).map(image => image.decode().catch(() => {})));
    await update(options, 0);
  } catch (error) { await invoke('pdf_ready', { id, issues: [], error: String(error) }); }
}
void render();
