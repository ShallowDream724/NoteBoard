export interface TableWidths { natural: number[]; minimum: number[] }
import { renderedScale } from './layoutMetrics';
import { buildLogicalTableGrid } from '../editor-md/tableGrid';

export interface TablePresentation { style: string; columns: Element[]; rows: Array<{ height: string; minimum: string }> }
/** Keep column metadata and row heights, not another copy of every cell. */
export function captureTablePresentation(table: HTMLElement): TablePresentation {
  return { style: table.style.cssText, columns: Array.from(table.querySelectorAll(':scope > colgroup'), group => group.cloneNode(true) as Element),
    rows: Array.from((table as HTMLTableElement).rows, row => ({ height: row.style.height, minimum: row.style.minHeight })) };
}
export function restoreTablePresentation(table: HTMLElement, presentation: TablePresentation) {
  table.style.cssText = presentation.style;
  table.querySelectorAll(':scope > colgroup').forEach(group => group.remove());
  table.prepend(...presentation.columns.map(group => group.cloneNode(true)));
  Array.from((table as HTMLTableElement).rows).forEach((row, index) => {
    row.style.height = presentation.rows[index]?.height ?? ''; row.style.minHeight = presentation.rows[index]?.minimum ?? '';
  });
}
export function tableColumnWidths(table: HTMLTableElement): number[] {
  const scale = renderedScale(table);
  const columns = Array.from(table.querySelectorAll<HTMLTableColElement>(':scope > colgroup > col'), column => column.getBoundingClientRect().width / scale);
  if (columns.length && columns.every(width => width > 0)) return columns;
  return Array.from(table.rows[0]?.cells ?? []).flatMap(cell => Array(cell.colSpan).fill(cell.getBoundingClientRect().width / cell.colSpan / scale));
}

/** Preserve compact columns before distributing the remaining space. Long
 * content has a bounded claim on the page; math resolves its own safe breaks. */
export function allocateTableWidths({ natural, minimum }: TableWidths, available: number): number[] | null {
  if (!natural.length || natural.length !== minimum.length || available <= 0) return null;
  if (natural.reduce((sum, value) => sum + value, 0) <= available) return [...natural];
  const compactLimit = Math.min(available / 3, 160);
  const compact = natural.map(value => value <= compactLimit);
  const fixed = natural.reduce((sum, value, index) => sum + (compact[index] ? value : 0), 0);
  const flexible = compact.filter(value => !value).length;
  if (!flexible || fixed + flexible * 48 > available) return null;
  const budget = available - fixed;
  const floors = minimum.map((value, index) => compact[index] ? natural[index] : Math.min(value, budget / flexible));
  let remainder = available - floors.reduce((sum, value) => sum + value, 0);
  const result = [...floors];
  const demand = natural.map((value, index) => compact[index] ? 0 : Math.max(0, value - floors[index]));
  const total = demand.reduce((sum, value) => sum + value, 0);
  if (total > 0) result.forEach((value, index) => { result[index] = value + remainder * demand[index] / total; });
  else { remainder /= flexible; result.forEach((value, index) => { if (!compact[index]) result[index] = value + remainder; }); }
  return result;
}

/** Measure only width-constrained tables, without their editor column widths.
 * This also lets automatic printing reclaim unused space in manual columns.
 * Each bounded batch performs
 * a natural-width read, then (only if useful) a minimum-width read. Grouping the
 * writes avoids forcing document layout twice for every table. Temporary DOM
 * is bounded by 10k nodes or one larger table, never a full document copy. */
export function measureTableWidths(tables: readonly HTMLTableElement[], available: number | ((table: HTMLTableElement) => number)): Map<HTMLTableElement, TableWidths> {
  const result = new Map<HTMLTableElement, TableWidths>();
  let batch: Array<{ table: HTMLTableElement; clone: HTMLTableElement }> = [], nodes = 0;
  const widths = (table: HTMLTableElement) => Array.from(table.rows[0].cells, cell => Math.ceil(cell.getBoundingClientRect().width / renderedScale(table)) + 2);
  const flush = () => {
    try {
      const natural = batch.map(({ clone }) => widths(clone));
      const needsMinimum = natural.map((columns, index) => {
        const limit = typeof available === 'number' ? available : available(batch[index].table);
        return columns.reduce((sum, width) => sum + width, 0) > limit && columns.some(width => width > Math.min(limit / 3, 160));
      });
      batch.forEach(({ clone }, index) => {
        if (needsMinimum[index]) { clone.style.width = 'min-content'; clone.classList.add('export-table-measure-min'); }
      });
      batch.forEach(({ table, clone }, index) => {
        if (natural[index].every(value => value > 2)) result.set(table, {
          natural: natural[index], minimum: needsMinimum[index] ? widths(clone) : natural[index],
        });
      });
    } finally { batch.forEach(({ clone }) => clone.remove()); batch = []; nodes = 0; }
  };
  try {
    for (const table of tables) {
      const rows = Array.from(table.rows), count = rows[0]?.cells.length ?? 0;
      if (!count || rows.some(row => row.cells.length !== count || Array.from(row.cells).some(cell => cell.colSpan > 1 || cell.rowSpan !== 1))) continue;
      const cost = table.getElementsByTagName('*').length;
      if (batch.length && nodes + cost > 10_000) flush();
      const clone = table.cloneNode(true) as HTMLTableElement;
      batch.push({ table, clone }); nodes += cost;
      clone.removeAttribute('data-export-item'); clone.classList.add('export-table-measure');
      clone.style.cssText = 'position:absolute;visibility:hidden;left:0;top:0;width:max-content;max-width:none;min-width:0;table-layout:auto;zoom:1';
      clone.querySelectorAll(':scope > colgroup').forEach(group => group.remove());
      table.parentElement!.append(clone);
    }
    if (batch.length) flush();
  } finally { batch.forEach(({ clone }) => clone.remove()); }
  return result;
}

export function setAutomaticTableWidths(table: HTMLTableElement, widths: readonly number[]) {
  // A temporary print plan replaces the column group as a unit. The session
  // restores its small original presentation snapshot before the next plan.
  table.querySelectorAll(':scope > colgroup').forEach(group => group.remove());
  const columns = document.createElement('colgroup'); columns.dataset.exportColumns = 'true';
  for (const width of widths) { const column = document.createElement('col'); column.style.width = `${width}px`; columns.append(column); }
  table.prepend(columns); table.classList.add('table-wrap');
  const width = `${widths.reduce((sum, value) => sum + value, 0)}px`;
  table.style.width = width; table.style.minWidth = '0';
  table.style.setProperty('--export-table-width', width);
}

/** Cell-owned outer rules stop at real row boundaries when a table fragments.
 * Track both outer columns through rowspans. Rowspans stop at their section. */
export function markTableEdges(table: HTMLTableElement) {
  // Worker DOMs expose the serialized tree but may omit browser-only table APIs.
  const rows = table.rows ? Array.from(table.rows) : Array.from(table.querySelectorAll<HTMLTableRowElement>(':scope > thead > tr, :scope > tbody > tr, :scope > tfoot > tr, :scope > tr'));
  const sections = [];
  let width = 0;
  let start = 0;
  while (start < rows.length) {
    let end = start + 1;
    while (end < rows.length && rows[end].parentElement === rows[start].parentElement) end++;
    const cells = rows.slice(start, end).map(row => row.cells ? Array.from(row.cells)
      : Array.from(row.children).filter(child => ['TD', 'TH'].includes(child.tagName)) as HTMLTableCellElement[]);
    const grid = buildLogicalTableGrid(cells, cell => {
      const rowspan = cell.rowSpan ?? Number(cell.getAttribute('rowspan') ?? 1);
      const colspan = cell.colSpan ?? Number(cell.getAttribute('colspan') ?? 1);
      return { colspan, rowspan: rowspan === 0 ? cells.length : rowspan };
    });
    width = Math.max(width, grid.width);
    sections.push({ rows: grid.rows, header: rows[start].parentElement?.tagName === 'THEAD' });
    start = end;
  }
  sections.forEach(({ rows: section, header }, index) => {
    for (const cells of section) {
      for (const { cell, row, column, colspan, rowspan } of cells) {
        const edges: string[] = [];
        if (column === 0) edges.push('left');
        if (column + colspan === width) edges.push('right');
        if (index === 0 && row === 0) edges.push('top');
        if (index === sections.length - 1 && row + rowspan >= section.length) edges.push('bottom');
        if (header && row + rowspan >= section.length) edges.push('header');
        else if (header && colspan > 1) edges.push('group');
        if (edges.length) cell.dataset.exportEdge = edges.join(' '); else delete cell.dataset.exportEdge;
      }
    }
  });
}
