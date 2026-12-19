import { useSyncExternalStore } from 'react';

export function currentMermaidFont(): string {
  if (typeof document === 'undefined') return '';
  const root = document.documentElement;
  return root.style.getPropertyValue('--mermaid-font-family').trim()
    || getComputedStyle(root).getPropertyValue('--content-font-family').trim();
}

const listeners = new Set<() => void>();
let observer: MutationObserver | undefined;

function subscribe(listener: () => void) {
  listeners.add(listener);
  if (!observer) {
    let previous = currentMermaidFont();
    observer = new MutationObserver(() => {
      const font = currentMermaidFont();
      if (font === previous) return;
      previous = font;
      listeners.forEach(notify => notify());
    });
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ['style'] });
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size) return;
    observer?.disconnect();
    observer = undefined;
  };
}

/** All mounted Mermaid previews share one typography observer. */
export function useMermaidFont(): string {
  return useSyncExternalStore(subscribe, currentMermaidFont, () => '');
}
