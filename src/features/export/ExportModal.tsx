import { useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { save } from '@tauri-apps/plugin-dialog';
import { Download, X, FileOutput, Printer } from 'lucide-react';
import { captureDocument } from './capture';
import { type ExportDocument, type ItemMode } from './model';
import { usePdfJob } from './usePdfJob';
import { usePdfOptions } from './usePdfOptions';
import { PdfPreview } from './PdfPreview';
import { ExportDiagnostics, ExportSidebarFeedback } from './ExportDiagnostics';
import { ExportProgress } from './ExportProgress';
import { useSettingsStore } from '../../stores/settingsStore';
import { presentExportedFile } from './exportCompletion';
import { DEFAULT_NATIVE_EXTENSION } from '../../core/nativeDocument';
import { richExportDiagnostics } from './richProjection';
import { formatFileSize } from '../../core/formatFileSize';
import { DraftNumberField } from './DraftNumberField';
import './export.css';

type ExportCapture = (signal: AbortSignal) => Promise<ExportDocument>;
type Props = {
  docKey: string;
  onClose: () => void;
  capture?: ExportCapture;
  onExported?: (path: string, warnings?: string) => Promise<void>;
  onPrint?: (id: string, revision: number) => Promise<void>;
  onActivity?: (busy: boolean) => void;
};

export function ExportModal({ docKey, onClose, capture, onExported, onPrint, onActivity }: Props) {
  const dialog = useRef<HTMLDivElement>(null);
  const [document, setDocument] = useState<ExportDocument | null>(null);
  const [captureStartedAt, setCaptureStartedAt] = useState(() => performance.now());
  const [format, setFormat] = useState('pdf');
  const [error, setError] = useState(''); const [saving, setSaving] = useState(false);
  const [printing, setPrinting] = useState(false);
  const { options, updatePage, updateItem } = usePdfOptions(error => setError(`无法记住页面设置：${String(error)}`));
  const [acceptedReceipt, setAcceptedReceipt] = useState<string>();
  const [item, setItem] = useState('');
  const [navigation, setNavigation] = useState<{ id: string; serial: number }>();
  const session = useRef<{ controller: AbortController; pandoc?: string } | null>(null);
  const savingRef = useRef(false);
  const navigateToItem = (id: string) => { setItem(id); setNavigation(value => ({ id, serial: (value?.serial ?? 0) + 1 })); };
  const [itemSearch, setItemSearch] = useState('');
  const path = useSettingsStore(s => s.settings.export?.pandocPath ?? '');
  const pdf = usePdfJob(document, options, format === 'pdf', captureStartedAt);
  useEffect(() => {
    onActivity?.((!document && !error) || saving || printing || pdf.busy);
  }, [onActivity, document, error, saving, printing, pdf.busy]);
  useEffect(() => { setAcceptedReceipt(undefined); }, [document, pdf.receipt?.id]);
  useEffect(() => {
    let disposed = false;
    setDocument(null); setCaptureStartedAt(performance.now());
    const controller = new AbortController();
    const current = { controller } as { controller: AbortController; pandoc?: string }; session.current = current;
    const pending = capture ? capture(controller.signal) : captureDocument(docKey, controller.signal);
    void pending.then(value => { if (!disposed) setDocument(value); }).catch(error => { if (!disposed) setError(String(error)); });
    return () => {
      disposed = true; controller.abort();
      if (current.pandoc) void invoke('cancel_pandoc', { id: current.pandoc }).catch(() => {});
      if (session.current === current) session.current = null;
    };
  }, [docKey, capture]);
  useEffect(() => {
    const previous = window.document.activeElement as HTMLElement | null;
    dialog.current?.focus({ preventScroll: true });
    const key = (event: KeyboardEvent) => {
      if (event.key === 'Escape') { event.preventDefault(); onClose(); }
      if (event.key === 'Tab') {
        const controls = Array.from(dialog.current?.querySelectorAll<HTMLElement>('button:not(:disabled),input,select,[tabindex="0"]') ?? []);
        const first = controls[0], last = controls.at(-1);
        const active = window.document.activeElement;
        if (event.shiftKey && (active === first || active === dialog.current)) { event.preventDefault(); last?.focus(); }
        else if (!event.shiftKey && (active === last || active === dialog.current)) { event.preventDefault(); first?.focus(); }
      }
    };
    window.addEventListener('keydown', key); return () => { window.removeEventListener('keydown', key); if (previous?.isConnected) previous.focus(); };
  }, [onClose]);
  const itemIndex = useMemo(() => new Map(document?.items.map(value => [value.id, value])), [document]);
  const currentItem = itemIndex.get(item);
  const issueIds = useMemo(() => new Set(pdf.receipt?.issues.filter(issue => issue.blocking).map(issue => issue.id) ?? []), [pdf.receipt]);
  const richDiagnostics = useMemo(() => richExportDiagnostics(document?.richSummary, format), [document?.richSummary, format]);
  const diagnostics = useMemo(() => [error && error !== '已导出' ? error : '', pdf.error,
    ...richDiagnostics, ...(pdf.receipt?.issues.map(issue => `${itemIndex.get(issue.id)?.label ?? issue.id}: ${issue.message}`) ?? [])].filter(Boolean).join('\n\n'), [error, pdf.error, pdf.receipt, itemIndex, richDiagnostics]);
  const visibleItems = useMemo(() => {
    const result = []; const query = itemSearch.toLowerCase();
    for (const id of pdf.receipt?.adjustable ?? []) {
      const value = itemIndex.get(id);
      if (value && value.label.toLowerCase().includes(query)) result.push(value);
      if (result.length === 100) break;
    }
    return result;
  }, [pdf.receipt, itemIndex, itemSearch]).slice();
  if (currentItem && !visibleItems.includes(currentItem)) visibleItems.unshift(currentItem);
  const blocked = pdf.receipt?.issues.some(issue => issue.blocking);
  const receiptKey = pdf.receipt ? `${pdf.receipt.id}:${pdf.receipt.revision}` : undefined;
  const accepted = acceptedReceipt !== undefined && acceptedReceipt === receiptKey;
  const footerMessage = error || pdf.error || (blocked ? '有内容超出页面，点击红色标记调整。' : '');
  const pdfSummary = format === 'pdf' && pdf.receipt
    ? <span className="export-pdf-meta" aria-label="已生成 PDF 信息">{pdf.receipt.pages} 页 · {formatFileSize(pdf.receipt.size)}{pdf.busy ? ' · 正在更新' : ''}</span>
    : undefined;
  const download = async () => {
    const current = session.current;
    if (!document || !current || savingRef.current) return;
    const { signal } = current.controller;
    savingRef.current = true;
    onActivity?.(true);
    setSaving(true); setError('');
    try {
      const extension = format === 'noteboard' ? DEFAULT_NATIVE_EXTENSION : format === 'html5' ? 'html' : format === 'latex' ? 'tex' : format;
      const destination = await save({ defaultPath: document.title.replace(/\.[^.]+$/, '') + '.' + extension,
        filters: [{ name: format === 'noteboard' ? 'NoteBoard 文档' : format.toUpperCase(), extensions: [extension] }] });
      signal.throwIfAborted();
      if (!destination) return;
      let warnings = '';
      if (format === 'pdf' && pdf.receipt) await invoke('save_pdf', { id: pdf.receipt.id, revision: pdf.receipt.revision, path: destination });
      else if (format === 'md' || format === 'noteboard' || format === 'html5') {
        const { prepareTextExport, prepareHtmlExport } = await import('./documentConversion');
        const content = format === 'html5'
          ? await prepareHtmlExport(document.source ?? document.markdown, document.title, document.baseDirectory, signal, document.inputFormat)
          : await prepareTextExport(document.source ?? document.markdown, format, document.baseDirectory, signal, document.inputFormat);
        signal.throwIfAborted();
        const { writeDocument } = await import('../../core/ipc/commands');
        const result = await writeDocument(destination, content, 'utf8', 'lf');
        if (!result.ok) throw new Error('文档导出失败：' + (result.error?.kind ?? '无法写入文件'));
      }
      else {
        const id = crypto.randomUUID(); current.pandoc = id;
        await invoke('begin_pandoc', { id }); signal.throwIfAborted();
        const { preparePandoc } = await import('./documentConversion');
        const source = await preparePandoc(document.source ?? document.markdown, signal, document.inputFormat, document.baseDirectory); signal.throwIfAborted();
        warnings = await invoke<string>('pandoc_export', { id, path, format, source, directory: document.baseDirectory, destination });
      }
      const notices = [...richDiagnostics, warnings].filter(Boolean).join('\n') || undefined;
      if (onExported) {
        await onExported(destination, notices);
        onClose();
      } else {
        onClose();
        await presentExportedFile(destination, notices);
      }
    } catch (error) { if (!signal.aborted) setError(String(error)); } finally {
      if (current.pandoc) { void invoke('cancel_pandoc', { id: current.pandoc }).catch(() => {}); current.pandoc = undefined; }
      savingRef.current = false;
      if (!signal.aborted) setSaving(false);
    }
  };
  const print = async () => {
    if (!pdf.receipt || !onPrint || printing) return;
    onActivity?.(true);
    setPrinting(true);
    try { await onPrint(pdf.receipt.id, pdf.receipt.revision); }
    catch (reason) { setError(String(reason)); }
    finally { setPrinting(false); }
  };
  const number = (key: 'marginMm' | 'horizontalMarginMm' | 'fontPt' | 'lineHeight' | 'paragraphSpacingEm', label: string, min: number, max: number, step: number) =>
    <DraftNumberField label={label} value={options[key]} min={min} max={max} step={step}
      onCommit={value => updatePage(key, value)}/>;
  return <div className="export-backdrop"><div ref={dialog} tabIndex={-1} data-shortcuts-suspended role="dialog" aria-modal="true" aria-label="导出文档" className="export-dialog">
    <header><div><FileOutput size={18}/><strong>导出</strong><span className="export-title">{document?.title}</span></div>
      <button className="export-icon" aria-label="关闭导出" onClick={onClose}><X size={18}/></button></header>
    <div className="export-body"><aside aria-label="导出设置">
      <section className="export-settings-section"><h4>导出文件</h4>
      <label className="export-field">文件格式<select value={format} onChange={e => { if (e.target.value === 'pdf') setCaptureStartedAt(performance.now()); setFormat(e.target.value); }}><option value="pdf">PDF</option><option value="md">Markdown (.md)</option><option value="noteboard">{document?.inputFormat === 'noteboard' ? 'NoteBoard 副本 (.nb)' : 'NoteBoard 文档 (.nb)'}</option><option value="docx">Word (.docx)</option><option value="html5">HTML</option><option value="latex">LaTeX</option></select></label>
      </section>
      {format === 'pdf' ? <>
        <section className="export-settings-section"><h4>页面</h4>
        <div className="export-two"><label className="export-field">纸张<select value={options.paper} onChange={e => updatePage('paper', e.target.value as 'A4' | 'Letter')}><option>A4</option><option>Letter</option></select></label>
          <label className="export-field">方向<select value={String(options.landscape)} onChange={e => updatePage('landscape', e.target.value === 'true')}><option value="false">纵向</option><option value="true">横向</option></select></label></div>
        <div className="export-two">{number('marginMm', '上下边距 (mm)', 0, 40, 1)}{number('horizontalMarginMm', '左右边距 (mm)', 0, 40, 1)}</div>
        </section>
        <section className="export-settings-section"><h4>正文</h4>
        {number('fontPt', '正文字号 (pt)', 8, 24, .5)}
        <div className="export-two">{number('lineHeight', '段内行距 (倍)', 1, 2.5, .1)}{number('paragraphSpacingEm', '段后距 (em)', 0, 2, .05)}</div>
        </section>
        <section className="export-settings-section"><h4>页码</h4>
        <label className="export-check export-page-numbers"><input type="checkbox" checked={options.pageNumbers} onChange={e => updatePage('pageNumbers', e.target.checked)}/>页码</label>
        {options.pageNumbers && <div className="export-two">
          <label className="export-field">页码位置<select value={options.pageNumberPosition} onChange={e => updatePage('pageNumberPosition', e.target.value as typeof options.pageNumberPosition)}>
            <option value="bottom-center">底部居中</option><option value="bottom-left">左下角</option><option value="bottom-right">右下角</option>
            <option value="top-center">顶部居中</option><option value="top-left">左上角</option><option value="top-right">右上角</option>
          </select></label>
          <label className="export-field">页码格式<select value={options.pageNumberStyle} onChange={e => updatePage('pageNumberStyle', e.target.value as typeof options.pageNumberStyle)}>
            <option value="number">仅页码（1）</option><option value="total">页码 / 总页数（1 / 10）</option><option value="dashes">横线页码（- 1 -）</option>
          </select></label>
        </div>}
        </section>
        {!!pdf.receipt?.adjustable.length && <section className="export-sidebar-section export-item-settings"><h4>超宽内容</h4>
          {pdf.receipt.adjustable.length > 20 && <input aria-label="搜索超宽内容" placeholder="搜索公式或表格" value={itemSearch} onChange={e => setItemSearch(e.target.value)}/>}
          <div className="export-item-list" aria-label="需要调整的内容">{visibleItems.map(value => <button key={value.id} title={value.label} className={(value.id === item ? 'selected ' : '') + (issueIds.has(value.id) ? 'has-error' : '')} onClick={() => navigateToItem(value.id)}>{value.label}</button>)}</div>
          {currentItem && <label className="export-field">排版方式<select value={options.items[item] ?? 'auto'} onChange={e => updateItem(item, e.target.value as ItemMode)}>
            <option value="auto">视觉最优</option><option value="fit">缩到正文宽度</option>{currentItem.kind === 'table' && <><option value="wrap">单表换行</option><option value="columns">分栏续表（重复首列）</option><option value="original">保留原列宽</option></>}
          </select></label>}
        </section>}
      </> : <p className="export-note">{format === 'md' ? '保留正文、链接和表格内容，移除专用样式。复杂表格使用标准 HTML 保留单元格内的内容。' : format === 'noteboard' ? document?.inputFormat === 'noteboard' ? '另存一个可继续编辑的 .nb 副本；当前打开的文件不会切换到副本。' : '将当前 Markdown 转为可在 NoteBoard 继续编辑的 .nb 文档。' : format === 'html5' ? '保留图片轮播、折叠与模糊揭示。打印时显示全部内容。本地图片随文件保存，可直接分享；网络图片保留链接。' : '由本机 Pandoc 转换。Word 的分页会随打开它的软件变化。'}</p>}
      <ExportSidebarFeedback issues={format === 'pdf' ? pdf.receipt?.issues : undefined} items={itemIndex} notes={richDiagnostics} accepted={accepted} onNavigate={navigateToItem} onAccept={value => setAcceptedReceipt(value ? receiptKey : undefined)}/>
    </aside><main>{format === 'pdf' ? <>
      {pdf.receipt ? <PdfPreview receipt={pdf.receipt} onSettled={pdf.previewSettled} selected={item} navigation={navigation} onSelect={id => { setItem(id); setNavigation(undefined); }} issues={issueIds}/>
        : pdf.error || (!document && error) ? <div className="export-empty">暂时无法生成预览</div>
        : <ExportProgress progress={pdf.progress ?? { phase: document ? 'starting' : 'preparing', startedAt: captureStartedAt }}/>}
      {pdf.receipt && pdf.busy && <div className="export-updating"><ExportProgress compact progress={pdf.progress ?? { phase: 'starting', startedAt: captureStartedAt }}/></div>}
    </> : <div className="export-empty"><FileOutput size={36}/><p>{format === 'md' ? 'Markdown 文档' : format === 'noteboard' ? 'NoteBoard 文档' : format === 'docx' ? '可编辑的 Word 文档' : format === 'latex' ? 'LaTeX 源文件' : '独立 HTML 文件'}</p></div>}</main></div>
    <footer><ExportDiagnostics message={footerMessage} details={diagnostics}>{pdfSummary}</ExportDiagnostics>
      {!!footerMessage && pdfSummary}
      {onPrint && format === 'pdf' && <button className="export-primary" disabled={pdf.busy || printing || !pdf.receipt || !!pdf.error || (blocked && !accepted)}
        onClick={() => void print()}><Printer size={16}/>打印</button>}
      <button className="export-primary" onClick={() => void download()} disabled={!document || saving || (format === 'pdf' && (pdf.busy || !pdf.receipt || !!pdf.error || (blocked && !accepted)))}><Download size={16}/>{saving ? '导出中…' : '导出'}</button></footer>
  </div></div>;
}
