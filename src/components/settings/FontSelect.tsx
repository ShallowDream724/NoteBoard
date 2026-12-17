import { useId, useMemo, useRef, useState } from 'react';
import * as Popover from '@radix-ui/react-popover';
import { useVirtualizer } from '@tanstack/react-virtual';
import { ChevronDown, Search, Loader2, Check, X } from 'lucide-react';
import { Tooltip } from '../Tooltip';
import { filterFonts, fontSearchKey, loadFontCatalog, useFontCatalog, type FontFilterCategory } from './fontCatalog';
import './fontSelect.css';

export type { FontFilterCategory } from './fontCatalog';
interface FontSelectProps {
  value: string; onChange: (font: string) => void; label?: string;
  isMonospaceOnly?: boolean; filterType?: FontFilterCategory; placeholder?: string;
  defaultLabel?: string;
  installedOnly?: boolean;
}

export function FontSelect({ value, onChange, label, isMonospaceOnly = false, filterType, placeholder = '选择或输入字体', defaultLabel, installedOnly = false }: FontSelectProps) {
  const [open, setOpen] = useState(false);
  const catalog = useFontCatalog(!!value, false);
  const unavailable = installedOnly && value && !catalog.loading && !catalog.error && catalog.fonts.length > 0
    && !catalog.fonts.some(font => [font.family, ...font.aliases ?? []].some(name => name.toLowerCase() === value.toLowerCase()));
  return <Popover.Root open={open} onOpenChange={setOpen}>
    <Popover.Anchor asChild>
      <div className="nb-font-select" data-open={open || undefined}>
        <Popover.Trigger asChild>
          <button type="button" className="nb-font-trigger" aria-label={label ?? placeholder}
            title={unavailable ? `找不到字体“${value}”，请重新选择或恢复默认。` : undefined}>
            <span className="nb-font-name" style={{ fontFamily: value ? `${JSON.stringify(value)}, var(--ui-font-family)` : undefined, color: value ? undefined : 'var(--editor-text-muted)' }}>{unavailable ? `${value}（不可用）` : value || placeholder}</span>
            <ChevronDown size={14} />
          </button>
        </Popover.Trigger>
        {value && <Tooltip content={defaultLabel ?? '恢复系统默认'}><button type="button" className="nb-font-reset" aria-label={`${label ?? '字体'}：${defaultLabel ?? '恢复系统默认'}`} onClick={() => onChange('')}><X size={13} /></button></Tooltip>}
      </div>
    </Popover.Anchor>
    <Popover.Portal>
      <FontMenu value={value} label={label} defaultLabel={defaultLabel} installedOnly={installedOnly} initialCategory={filterType ?? (isMonospaceOnly ? 'mono' : 'all')}
        choose={font => { onChange(font); setOpen(false); }} />
    </Popover.Portal>
  </Popover.Root>;
}

/** Mounted only while the portal is open; async loading can never refocus a closed picker. */
function FontMenu({ value, label, defaultLabel, initialCategory, choose, installedOnly }: {
  installedOnly: boolean;
  value: string; label?: string; defaultLabel?: string; initialCategory: FontFilterCategory; choose: (font: string) => void;
}) {
  const [query, setQuery] = useState('');
  const [category, setCategory] = useState<FontFilterCategory>(initialCategory);
  const [active, setActive] = useState(-1);
  const catalog = useFontCatalog(true);
  const fonts = useMemo(() => filterFonts(catalog.fonts, category, query), [catalog.fonts, category, query]);
  const typed = query.trim();
  const searching = !!fontSearchKey(typed);
  const options = useMemo(() => searching ? fonts : [null, ...fonts], [searching, fonts]);
  const cursor = active >= 0 && active < options.length ? active : searching && options.length ? 0 : -1;
  const search = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const id = useId();
  const compact = options.length <= 12;
  const virtualizer = useVirtualizer({ count: options.length, enabled: !compact, getScrollElement: () => list.current, estimateSize: () => 40, overscan: 4 });
  const reset = () => {
    setActive(-1);
    if (list.current) list.current.scrollTop = 0;
  };
  const navigate = (index: number) => {
    if (!options.length) return;
    const next = Math.max(0, Math.min(options.length - 1, index));
    setActive(next);
    if (compact) list.current?.querySelector<HTMLElement>(`[data-index="${next}"]`)?.scrollIntoView({ block: 'nearest' });
    else virtualizer.scrollToIndex(next, { align: 'auto' });
  };
  return <Popover.Content className="nb-font-menu" data-compact={compact || undefined} data-shortcuts-suspended side="bottom" align="start" sideOffset={6} collisionPadding={12}
        aria-label={`${label ?? '字体'}选择`} onOpenAutoFocus={event => { event.preventDefault(); search.current?.focus({ preventScroll: true }); }}>
        <div className="nb-font-search">
          <Search size={14} />
          <input ref={search} role="combobox" aria-label="搜索或输入字体名称" aria-autocomplete="list" aria-expanded="true" aria-controls={id}
            aria-activedescendant={cursor >= 0 ? `${id}-${cursor}` : undefined}
            placeholder={installedOnly ? '搜索字体' : '搜索或输入字体名称'} value={query}
            onChange={event => { setQuery(event.currentTarget.value); reset(); }}
            onCompositionEnd={event => { setQuery(event.currentTarget.value); reset(); }}
            onKeyDown={event => {
              if (event.nativeEvent.isComposing || event.keyCode === 229) return;
              if (event.key === 'ArrowDown' || event.key === 'ArrowUp') { event.preventDefault(); navigate(cursor < 0 ? 0 : cursor + (event.key === 'ArrowDown' ? 1 : -1)); }
              if (event.key === 'Enter') {
                event.preventDefault();
                if (cursor >= 0) choose(options[cursor]?.family ?? '');
              }
            }} />
        </div>
        <div className="nb-font-categories" aria-label="字体分类">
          {([{ key: 'all', label: '全部' }, { key: 'zh', label: '中文' }, { key: 'en', label: '西文' }, { key: 'mono', label: '等宽' }] as const).map(item =>
            <button type="button" key={item.key} aria-pressed={category === item.key} onClick={() => { setCategory(item.key); reset(); search.current?.focus({ preventScroll: true }); }}>{item.label}</button>)}
        </div>
        {catalog.loading && (!catalog.fonts.length || !options.length) && <div className="nb-font-status" role="status"><Loader2 size={14} className="animate-spin" />读取系统字体…</div>}
        {catalog.error && <div className="nb-font-status" role="status">{catalog.error}<button type="button" onClick={() => void loadFontCatalog()}>重试</button></div>}
        <div ref={list} className="nb-font-list" role="listbox" id={id} aria-label="字体列表">
          <div style={compact ? undefined : { height: virtualizer.getTotalSize(), width: '100%', position: 'relative' }}>
            {(compact ? options.map((_, index) => ({ index, start: 0 })) : virtualizer.getVirtualItems()).map(item => {
              const font = options[item.index];
              if (font === undefined) return null;
              const selected = value === (font?.family ?? '');
              return <button type="button" role="option" aria-selected={selected} tabIndex={-1}
                id={`${id}-${item.index}`} key={font?.family ?? ''} data-index={item.index} ref={compact ? undefined : virtualizer.measureElement}
                className="nb-font-option" data-active={cursor === item.index || undefined}
                style={compact ? undefined : { position: 'absolute', top: 0, left: 0, transform: `translateY(${item.start}px)` }}
                onClick={() => choose(font?.family ?? '')}>
                <span className="nb-font-name" style={{ fontFamily: font ? `${JSON.stringify(font.family)}, sans-serif` : undefined }}>{font?.family ?? defaultLabel ?? '系统默认（跟随系统）'}</span>
                {font && catalog.applicationFonts.has(font.family.toLowerCase()) && <small>应用字体</small>}
                {font?.isMonospace && <small>等宽</small>}{selected && <Check size={14} />}
              </button>;
            })}
          </div>
        </div>
        {!options.length && !catalog.loading && !catalog.error && <div className="nb-font-status" role="status">
          找不到匹配的字体<button type="button" onClick={() => void loadFontCatalog()}>刷新</button>
        </div>}
        {!installedOnly && searching && !fonts.length && !catalog.loading && <button type="button" className="nb-font-custom" onClick={() => choose(typed)}>使用“{typed}”</button>}
      </Popover.Content>;
}
