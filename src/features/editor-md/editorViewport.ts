import { NodeSelection } from '@tiptap/pm/state';
import type { EditorView } from '@tiptap/pm/view';
import { clientBounds, contentViewport } from '../../core/dom/contentViewport';
import { findScrollContainer } from '../../core/dom/scrollContainer';

/** The disclosure toggle updates its local reading state without editing the document. */
export function revealEditorPosition(view: EditorView, position: number) {
  const { node } = view.domAtPos(position);
  const element = node instanceof Element ? node : node.parentElement;
  for (let parent = element; parent && parent !== view.dom; parent = parent.parentElement) {
    if (parent.classList.contains('nb-disclosure')) {
      parent.querySelector<HTMLButtonElement>(':scope > .nb-disclosure-header .nb-disclosure-toggle[aria-expanded="false"]')?.click();
    }
  }
}

function revealInScrollport(scroller: HTMLElement, target: { left: number; right: number; top: number; bottom: number }, axis: 'x' | 'y') {
  const start = axis === 'x' ? 'left' : 'top', end = axis === 'x' ? 'right' : 'bottom';
  const size = axis === 'x' ? scroller.clientWidth : scroller.clientHeight;
  const extent = axis === 'x' ? scroller.scrollWidth : scroller.scrollHeight;
  if (!size || extent <= size) return;
  const bounds = clientBounds(scroller), length = bounds[end] - bounds[start];
  if (!length) return;
  const inset = Math.min(5, length / 10);
  const maximum = bounds[end] - inset, minimum = bounds[start] + inset;
  const delta = target[start] < minimum ? target[start] - minimum : Math.max(0, Math.min(target[end] - maximum, target[start] - minimum));
  if (delta) scroller.scrollTo({ [start]: (axis === 'x' ? scroller.scrollLeft : scroller.scrollTop) + delta * size / length, behavior: 'instant' });
}

export function centerEditorSelection(view: EditorView, control?: HTMLElement) {
  if (view.isDestroyed || !view.dom.isConnected || view.dom.closest('[inert]')) return;
  const owner = findScrollContainer(view.dom);
  const bounds = clientBounds(owner);
  if (!bounds.height || !owner.clientHeight) return;
  const selection = view.state.selection;
  const dom = control ?? (selection instanceof NodeSelection ? view.nodeDOM(selection.from) : view.domAtPos(selection.head).node);
  let element = dom instanceof HTMLElement ? dom : dom?.parentElement;
  if (!element) return;
  const caret = !control && !(selection instanceof NodeSelection) ? view.coordsAtPos(selection.head) : null;
  const visibleCaret = caret && caret.bottom > caret.top;
  if (!visibleCaret) {
    // A folded code line or other hidden descendant still has a visible owner.
    while (element && !element.getBoundingClientRect().height) element = element.parentElement;
    if (!element || element === view.dom) return;
  }
  const targetElement = element;
  const measure = visibleCaret ? () => view.coordsAtPos(selection.head) : () => targetElement.getBoundingClientRect();
  const { scrollX, scrollY } = contentViewport(element, owner);
  if (scrollY !== owner) revealInScrollport(scrollY, measure(), 'y');
  if (scrollX !== owner) revealInScrollport(scrollX, measure(), 'x');
  revealInScrollport(owner, measure(), 'x');
  const target = measure();
  const center = target.top + Math.min((target.bottom - target.top) / 2, bounds.height / 4);
  const top = owner.scrollTop + (center - (bounds.top + bounds.height / 2)) * owner.clientHeight / bounds.height;
  owner.scrollTo({ top, behavior: 'instant' });
}

/** Explicit editor actions scroll only their owner, once, after the transaction.
 * Leading-edge reveal also handles blocks taller than the viewport without
 * pulling the user to the bottom of a newly inserted table or image. */
export function revealEditorBlock(view: EditorView, position: number, align: 'nearest' | 'start' = 'nearest'): HTMLElement | null {
  const block = view.nodeDOM(position);
  if (!(block instanceof HTMLElement)) return null;
  const scroller = findScrollContainer(view.dom);
  const bounds = scroller.getBoundingClientRect(), target = block.getBoundingClientRect();
  const inset = Math.min(40, bounds.height / 6);
  const isTable = view.state.doc.nodeAt(position)?.type.name === 'table';
  const lineHeight = isTable ? parseFloat(getComputedStyle(view.dom).lineHeight) : 0;
  const bottomInset = isTable && Number.isFinite(lineHeight) ? Math.min(lineHeight * 4, bounds.height / 3) : inset;
  let delta = 0;
  const tallTable = isTable && target.height > bounds.height - inset - bottomInset;
  if (align === 'start' || tallTable || target.top < bounds.top + inset) delta = target.top - bounds.top - inset;
  else if (target.height <= bounds.height - inset - bottomInset && target.bottom > bounds.bottom - bottomInset) {
    delta = target.bottom - bounds.bottom + bottomInset;
  } else if (target.top > bounds.bottom - inset) delta = target.top - bounds.top - inset;
  if (delta) scroller.scrollTo({ top: Math.max(0, scroller.scrollTop + delta), behavior: 'instant' });
  return scroller;
}
