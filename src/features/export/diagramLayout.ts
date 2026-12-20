import { diagramSvgSize } from '../diagram-preview/svgSizing';
import { renderedScale } from './layoutMetrics';

const MINIMUM_DIAGRAM_FONT_PT = 8;

type Bounds = { width: number; height: number };
const fitRatio = (size: Bounds, bounds: Bounds) =>
  Math.min(1, Math.max(1, bounds.width) / size.width, Math.max(1, bounds.height) / size.height);

function verticalSpace(diagram: HTMLElement, root: HTMLElement) {
  // Account for the box around the SVG and nested decorations that can repeat on
  // continuation pages. Leave two CSS pixels for fractional page rounding.
  let padding = 2;
  for (let element: HTMLElement | null = diagram; element && element !== root; element = element.parentElement) {
    const style = getComputedStyle(element);
    padding += (parseFloat(style.paddingTop) || 0) + (parseFloat(style.paddingBottom) || 0)
      + (parseFloat(style.borderTopWidth) || 0) + (parseFloat(style.borderBottomWidth) || 0)
      + (parseFloat(style.marginTop) || 0) + (parseFloat(style.marginBottom) || 0);
  }
  return padding;
}

/** Measure visible SVG and foreignObject text in physical page units. The CTM
 * includes the viewBox, both fit constraints and individual label transforms. */
function diagramFontPt(svg: SVGSVGElement) {
  const matrices = new Map<SVGGraphicsElement, number>();
  let smallest = Infinity;
  const walker = document.createTreeWalker(svg, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const label = node.parentElement;
    if (!node.textContent?.trim() || !label) continue;
    const graphics = label.closest('text, foreignObject');
    if (!(graphics instanceof SVGGraphicsElement) || graphics.closest('defs, symbol')) continue;
    const style = getComputedStyle(label);
    if (style.display === 'none' || style.visibility !== 'visible') continue;
    let scale = matrices.get(graphics);
    if (scale === undefined) {
      const matrix = graphics.getScreenCTM();
      scale = matrix ? Math.hypot(matrix.c, matrix.d) : 0;
      matrices.set(graphics, scale);
    }
    // tspan transforms and nested SVG text runs can have their own text matrix.
    const matrix = label instanceof SVGGraphicsElement && label !== graphics ? label.getScreenCTM() : null;
    const pt = parseFloat(style.fontSize) * (matrix ? Math.hypot(matrix.c, matrix.d) : scale) * .75;
    if (pt > 0) smallest = Math.min(smallest, pt);
  }
  return smallest;
}

/** Keep the complete vector on one page. Read typography after sizing, since
 * merely measuring the SVG element width misses letterboxed viewBox content. */
export function fitPrintDiagram(diagram: HTMLElement, svg: SVGSVGElement, root: HTMLElement, page: Bounds, landscape?: Bounds) {
  const size = diagramSvgSize(svg);
  if (!size) return;
  const zoom = renderedScale(diagram);
  const style = getComputedStyle(diagram);
  const inset = (parseFloat(style.paddingLeft) || 0) + (parseFloat(style.paddingRight) || 0);
  const width = Math.max(1, Math.min(page.width, (diagram.clientWidth - inset) * zoom));
  const vertical = verticalSpace(diagram, root);
  const ratio = fitRatio(size, { width: width / zoom, height: (page.height - vertical) / zoom });
  const displayedWidth = size.width * ratio;
  svg.style.width = `${displayedWidth}px`;
  svg.style.height = `${size.height * ratio}px`;
  diagram.style.setProperty('--export-diagram-width', `${displayedWidth}px`);
  const font = diagramFontPt(svg);
  if (font >= MINIMUM_DIAGRAM_FONT_PT) return;
  const message = `图中文字最小约 ${Math.max(.1, Math.round(font * 10) / 10)} pt。可在文档中单独导出 SVG。`;
  if (!landscape || diagram.parentElement !== root) return message;
  const projected = font * fitRatio(size, { width: landscape.width, height: landscape.height - vertical }) / ratio;
  // Recommend landscape only when both the relative and absolute improvement
  // are large enough to notice.
  return projected >= Math.max(font + 1, font * 1.2) ? `${message} 改用横向可放大图表。` : message;
}
