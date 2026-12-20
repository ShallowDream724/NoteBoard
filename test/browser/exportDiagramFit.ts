import { sizeDiagramSvg } from '../../src/features/diagram-preview/svgSizing';
import { createLayoutSession } from '../../src/features/export/layout';
import { DEFAULT_PDF, paperSize } from '../../src/features/export/model';
import { renderExportDiagrams } from '../../src/features/export/renderDiagrams';
import '../../src/features/export/document.css';

const root = document.querySelector<HTMLElement>('#document')!;
const id = 'diagram-1';
let layout = createLayoutSession(root);

Object.assign(window, { exportDiagramFitQA: {
  async render(direction: string, count: number, spacer: number, example?: string) {
    const labels = Array.from({ length: count }, (_, index) => `NODE${String(index + 1).padStart(2, '0')}`);
    const code = example ?? (`flowchart ${direction}\n` + labels.slice(1).map((label, index) => `${labels[index]} --> ${label}`).join('\n'));
    const [diagram] = await renderExportDiagrams([{ kind: 'mermaid', code }]);
    if (diagram.error) throw new Error(diagram.error);
    root.innerHTML = `<div style="height:${spacer}px"></div><div class="export-diagram" data-export-item="${id}">${diagram.html}</div>`;
    sizeDiagramSvg(root.querySelector('svg')!);
    layout = createLayoutSession(root);
    await document.fonts.ready;
    return labels;
  },
  async layout(landscape: boolean) {
    const options = { ...DEFAULT_PDF, landscape };
    const [width, height] = paperSize(options);
    document.documentElement.style.cssText = `--export-font:10.5pt;--export-line:1.4;--export-width:${width - 24}mm`;
    const report = await layout.update(options);
    const svg = root.querySelector('svg')!.getBoundingClientRect();
    return { report, fits: svg.width <= (width - 24) * 96 / 25.4 + 1 && svg.height <= (height - 24) * 96 / 25.4 + 1 };
  },
} });
