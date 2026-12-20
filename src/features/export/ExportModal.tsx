import { useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { save } from '@tauri-apps/plugin-dialog';
import { Download, X, FileOutput, Printer } from 'lucide-react';
import { diagramPreviewIssues, type ExportSnapshot, type ItemMode } from './model';
import { useExportPreparation } from './useExportPreparation';
import { usePdfJob } from './usePdfJob';
import { usePdfOptions } from './usePdfOptions';
import { ExportDiagnostics, ExportSidebarFeedback } from './ExportDiagnostics';
import { ExportProgress } from './ExportProgress';
import { useSettingsStore } from '../../stores/settingsStore';
import { DEFAULT_NATIVE_EXTENSION } from '../../core/nativeDocument';
import { isPdfPaper, paperChoices } from '../../core/pdfPaper';
import { richExportDiagnostics } from './richDiagnostics';
import { formatFileSize } from '../../core/formatFileSize';
import { DraftNumberField } from './DraftNumberField';
import { FontSelect } from '../../components/settings/FontSelect';
import { validPdfFont } from './pdfPreferences';
import { sameKey } from '../explorer/pathUtils';
import './export.css';

type ExportCapture = (signal: AbortSignal) => Promise<ExportSnapshot>;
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
  const [previewTools, setPreviewTools] = useState<HTMLDivElement | null>(null);
  const [snapshot, setSnapshot] = useState<ExportSnapshot | null>(null);
  const [captureError, setCaptureError] = useState('');
  const [captureStartedAt, setCaptureStartedAt] = useState(() => performance.now());
  const [format, setFormat] = useState('pdf');
  const [omitAnnotations, setOmitAnnotations] = useState(false);
  const [error, setError] = useState(''); const [saving, setSaving] = useState(false);
  const [printing, setPrinting] = useState(false);
  const { options, updatePage, updateItem, resetPage } = usePdfOptions(error => setError(`无法记住页面设置：${String(error)}`));
  const [acceptedReceipt, setAcceptedReceipt] = useState<string>();
  const [item, setItem] = useState('');
  const [navigation, setNavigation] = useState<{ id: string; serial: number }>();
  const session = useRef<{ controller: AbortController; pandoc?: string } | null>(null);
  const savingRef = useRef(false);
  const navigateToItem = (id: string) => { setItem(id); setNavigation(value => ({ id, serial: (value?.serial ?? 0) + 1 })); };
  const [itemSearch, setItemSearch] = useState('');
  const path = useSettingsStore(s => s.settings.export?.pandocPath ?? '');
  const exportSource = useMemo(() => snapshot && omitAnnotations ? { ...snapshot, omitAnnotations: true } : snapshot,
    [snapshot, omitAnnotations]);
  const { document, PdfPreview, summary, loading, error: preparationError } = useExportPreparation(
    format === 'noteboard' ? snapshot : exportSource, format);
  const pdf = usePdfJob(document, options, format === 'pdf', captureStartedAt);
  const preparing = (!snapshot && !captureError) || loading;
  useEffect(() => {
    onActivity?.(preparing || saving || printing || pdf.busy);
  }, [onActivity, preparing, saving, printing, pdf.busy]);
  useEffect(() => { setAcceptedReceipt(undefined); }, [document, pdf.receipt?.id]);
  useEffect(() => {
    let disposed = false;
    setSnapshot(null); setOmitAnnotations(false); setCaptureError(''); setCaptureStartedAt(performance.now());
    const controller = new AbortController();
    const current = { controller } as { controller: AbortController; pandoc?: string }; session.current = current;
    const pending = capture ? capture(controller.signal)
      : import('./capture').then(({ captureDocument }) => captureDocument(docKey, controller.signal));
    void pending.then(value => { if (!disposed) setSnapshot(value); }).catch(error => { if (!disposed) setCaptureError(String(error)); });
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
      if (event.defaultPrevented || event.isComposing || dialog.current?.inert || dialog.current?.closest('[inert]')) return;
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
  const sidebarIssues = useMemo(() => {
    const notices = new Set(diagramPreviewIssues(pdf.receipt));
    return pdf.receipt?.issues.filter(issue => !notices.has(issue));
  }, [pdf.receipt]);
  const richDiagnostics = useMemo(() => richExportDiagnostics(summary, format), [summary, format]);
  const failure = captureError || preparationError || error;
  const diagnostics = useMemo(() => [failure, format === 'pdf' && pdf.error,
    ...(format === 'pdf' ? pdf.receipt?.issues.filter(issue => issue.blocking)
      .map(issue => `${itemIndex.get(issue.id)?.label ?? issue.id}：${issue.message}`) ?? [] : []),
  ].filter(Boolean).join('\n\n'), [failure, format, pdf.error, pdf.receipt, itemIndex]);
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
  const footerMessage = failure || (format === 'pdf' && pdf.error) || (blocked ? '请检查标记的内容，确认后再导出。' : '');
  const pdfSummary = format === 'pdf' && pdf.receipt
    ? <span className="export-pdf-meta" aria-label="已生成 PDF 信息">{pdf.receipt.pages} 页 · {formatFileSize(pdf.receipt.size)}{pdf.busy ? ' · 正在更新' : ''}</span>
    : undefined;
  const download = async () => {
    const current = session.current;
    if (!snapshot || !current || savingRef.current || preparing || preparationError) return;
    const { signal } = current.controller;
    savingRef.current = true;
    onActivity?.(true);
    setSaving(true); setError('');
    try {
      const extension = format === 'noteboard' ? DEFAULT_NATIVE_EXTENSION : format === 'html5' ? 'html' : format === 'latex' ? 'tex' : format;
      const copy = snapshot.sourcePath && ((format === 'noteboard' && snapshot.inputFormat === 'noteboard') ||
        (format === 'md' && snapshot.inputFormat === 'markdown'));
      const destination = await save({ defaultPath: snapshot.title.replace(/\.[^.]+$/, '') + (copy ? ' - 副本' : '') + '.' + extension,
        filters: [{ name: format === 'noteboard' ? 'NoteBoard 文档' : format.toUpperCase(), extensions: [extension] }] });
      signal.throwIfAborted();
      if (!destination) return;
      if (snapshot.sourcePath && sameKey(destination, snapshot.sourcePath)) {
        throw new Error('请选择其他文件名，避免覆盖正在编辑的原文档。');
      }
      let warnings = '';
      if (format === 'pdf' && pdf.receipt) await invoke('save_pdf', { id: pdf.receipt.id, revision: pdf.receipt.revision, path: destination });
      else if (format === 'md' || format === 'noteboard' || format === 'html5') {
        const { prepareTextExport, prepareHtmlExport } = await import('./documentConversion');
        const content = format === 'html5'
          ? await prepareHtmlExport(snapshot.source, snapshot.title, snapshot.baseDirectory, signal, snapshot.inputFormat, omitAnnotations)
          : await prepareTextExport(format === 'noteboard' && snapshot.nativeCopySource ? snapshot.nativeCopySource() : snapshot.source,
            format, snapshot.baseDirectory, signal, snapshot.inputFormat,
            undefined, format === 'noteboard' ? { sourcePath: snapshot.sourcePath, destination } : undefined,
            format !== 'noteboard' && omitAnnotations);
        signal.throwIfAborted();
        const { writeDocument } = await import('../../core/ipc/commands');
        const result = await writeDocument(destination, content, 'utf8', 'lf');
        if (!result.ok) throw new Error('文档导出失败：' + (result.error?.kind ?? '无法写入文件'));
      }
      else {
        const id = crypto.randomUUID(); current.pandoc = id;
        await invoke('begin_pandoc', { id }); signal.throwIfAborted();
        const { preparePandoc } = await import('./documentConversion');
        const source = await preparePandoc(snapshot.source, signal, snapshot.inputFormat, snapshot.baseDirectory, omitAnnotations); signal.throwIfAborted();
        warnings = await invoke<string>('pandoc_export', { id, path, format, source, directory: snapshot.baseDirectory, destination });
      }
      const notices = warnings || undefined;
      if (onExported) {
        await onExported(destination, notices);
        onClose();
      } else {
        const { presentExportedFile } = await import('./exportCompletion');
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
    <header><div><FileOutput size={18}/><strong>导出</strong><span className="export-title">{snapshot?.title}</span></div>
      <div className="export-header-actions">
        <div ref={setPreviewTools} />
        <button className="export-icon" aria-label="关闭导出" onClick={onClose}><X size={18}/></button>
      </div></header>
    <div className="export-body"><aside aria-label="导出设置">
      <section className="export-settings-section">
        <label className="export-field export-format">文件格式<select value={format} disabled={saving || printing} onChange={e => {
          setError('');
          if (e.target.value === 'pdf') setCaptureStartedAt(performance.now());
          setFormat(e.target.value);
        }}>
          <option value="pdf">PDF</option><option value="md">Markdown (.md)</option>
          <option value="noteboard">{snapshot?.inputFormat === 'noteboard' ? 'NoteBoard 副本 (.nb)' : 'NoteBoard 文档 (.nb)'}</option>
          <option value="docx">Word (.docx)</option><option value="html5">HTML</option><option value="latex">LaTeX</option>
        </select></label>
        {format !== 'noteboard' && (snapshot?.inputFormat === 'noteboard' || !!summary?.annotations || omitAnnotations) &&
          <label className="export-field export-format">补充说明<select disabled={saving || printing} value={omitAnnotations ? 'omit' : 'include'}
            onChange={e => { setError(''); setCaptureStartedAt(performance.now()); setOmitAnnotations(e.target.value === 'omit'); }}>
            <option value="include">全部保留</option><option value="omit">全部排除</option>
          </select></label>}
      </section>
      {format === 'pdf' ? <>
        <section className="export-settings-section">
        <div className="export-section-title"><h4>页面</h4>
          <button type="button" className="export-reset" aria-label="恢复 PDF 默认设置" onClick={() => { setError(''); resetPage(); }}>恢复默认</button>
        </div>
        <label className="export-field">纸张<select value={options.paper} onChange={e => {
          if (isPdfPaper(e.target.value)) updatePage('paper', e.target.value);
        }}>
          {paperChoices.map(({ value, label }) => <option key={value} value={value}>{label}</option>)}
        </select></label>
        <div className="export-two">
          <label className="export-field">方向<select value={String(options.landscape)} onChange={e => updatePage('landscape', e.target.value === 'true')}><option value="false">纵向</option><option value="true">横向</option></select></label>
          <label className="export-field export-page-numbers">页码<select value={String(options.pageNumbers)} onChange={e => updatePage('pageNumbers', e.target.value === 'true')}>
            <option value="true">显示页码</option><option value="false">不显示页码</option>
          </select></label>
        </div>
        <div className="export-two">{number('marginMm', '上下边距 (mm)', 0, 40, 1)}{number('horizontalMarginMm', '左右边距 (mm)', 0, 40, 1)}</div>
        {options.pageNumbers && <div className="export-two">
          <label className="export-field">页码位置<select value={options.pageNumberPosition} onChange={e => updatePage('pageNumberPosition', e.target.value as typeof options.pageNumberPosition)}>
            <option value="bottom-center">底部居中</option><option value="bottom-left">左下角</option><option value="bottom-right">右下角</option>
            <option value="top-center">顶部居中</option><option value="top-left">左上角</option><option value="top-right">右上角</option>
          </select></label>
          <label className="export-field">页码格式<select value={options.pageNumberStyle} onChange={e => updatePage('pageNumberStyle', e.target.value as typeof options.pageNumberStyle)}>
            <option value="number">1</option><option value="total">1 / 10</option><option value="dashes">– 1 –</option>
          </select></label>
        </div>}
        </section>
        <section className="export-settings-section"><h4>正文</h4>
        <div className="export-two export-typography">
          <div className="export-field">字体
            <FontSelect installedOnly label="正文字体" placeholder="跟随正文" defaultLabel="跟随正文" value={options.fontFamily}
              onChange={family => {
                if (!validPdfFont(family)) { setError('请输入有效的字体名称，长度不超过 128 个字符。'); return; }
                setError(''); updatePage('fontFamily', family);
              }} />
          </div>
          {number('fontPt', '字号 (pt)', 8, 24, .5)}
        </div>
        <div className="export-two">{number('lineHeight', '段内行距 (倍)', 1, 2.5, .1)}{number('paragraphSpacingEm', '段后距 (em)', 0, 2, .05)}</div>
        </section>
        {!!pdf.receipt?.adjustable.length && <section className="export-sidebar-section export-item-settings"><h4>超宽内容</h4>
          {pdf.receipt.adjustable.length > 20 && <input aria-label="搜索超宽内容" placeholder="搜索公式或表格" value={itemSearch} onChange={e => setItemSearch(e.target.value)}/>}
          <div className="export-item-list" aria-label="需要调整的内容">{visibleItems.map(value => <button key={value.id} title={value.label} className={(value.id === item ? 'selected ' : '') + (issueIds.has(value.id) ? 'has-error' : '')} onClick={() => navigateToItem(value.id)}>{value.label}</button>)}</div>
          {currentItem && <label className="export-field">排版方式<select value={options.items[item] ?? 'auto'} onChange={e => updateItem(item, e.target.value as ItemMode)}>
            <option value="auto">视觉最优</option><option value="fit">缩到正文宽度</option>{currentItem.kind === 'table' && <><option value="wrap">单表换行</option><option value="columns">分栏续表（重复首列）</option><option value="original">保留原列宽</option></>}
          </select></label>}
        </section>}
      </> : <p className="export-note">{format === 'md' ? '保留正文、链接和表格内容，移除专用样式。复杂表格使用标准 HTML 保留单元格内的内容。'
        : format === 'noteboard' ? snapshot?.inputFormat === 'noteboard' ? '另存一份可继续编辑的 .nb 副本，原文档保持打开。' : '将当前 Markdown 转为可在 NoteBoard 继续编辑的 .nb 文档。'
        : format === 'html5' ? '保留图片轮播、折叠与模糊揭示。打印时显示全部内容。本地图片随文件保存，网络图片保留链接。'
        : format === 'latex' ? '使用本机 Pandoc 生成 LaTeX 源文件。' : '使用本机 Pandoc 转换。Word 的分页会随打开它的软件变化。'}</p>}
      <ExportSidebarFeedback issues={format === 'pdf' ? sidebarIssues : undefined} items={itemIndex} notes={richDiagnostics} accepted={accepted} onNavigate={navigateToItem} onAccept={value => setAcceptedReceipt(value ? receiptKey : undefined)}/>
    </aside><main>{format === 'pdf' ? <>
      {pdf.receipt && PdfPreview ? <PdfPreview receipt={pdf.receipt} tools={previewTools} onSettled={pdf.previewSettled} selected={item} navigation={navigation} onSelect={id => { setItem(id); setNavigation(undefined); }} issues={issueIds}/>
        : pdf.error || captureError || preparationError ? <div className="export-empty">暂时无法生成预览</div>
        : <ExportProgress progress={pdf.progress ?? { phase: document ? 'starting' : 'preparing', startedAt: captureStartedAt }}/>}
      {pdf.receipt && pdf.busy && <div className="export-updating"><ExportProgress compact progress={pdf.progress ?? { phase: 'starting', startedAt: captureStartedAt }}/></div>}
    </> : <div className="export-empty"><FileOutput size={36}/><p>{preparing ? '正在准备文档…' : format === 'md' ? 'Markdown 文档' : format === 'noteboard' ? 'NoteBoard 文档' : format === 'docx' ? '可编辑的 Word 文档' : format === 'latex' ? 'LaTeX 源文件' : '独立 HTML 文件'}</p></div>}</main></div>
    <footer><ExportDiagnostics message={footerMessage} details={diagnostics}>{pdfSummary}</ExportDiagnostics>
      {!!footerMessage && pdfSummary}
      {onPrint && format === 'pdf' && <button className="export-primary export-print" disabled={preparing || !!preparationError || pdf.busy || saving || printing || !pdf.receipt || !!pdf.error || (blocked && !accepted)}
        onClick={() => void print()}><Printer size={16}/>打印</button>}
      <button className="export-primary" onClick={() => void download()} disabled={!snapshot || preparing || !!preparationError || saving || printing || (format === 'pdf' && (pdf.busy || !pdf.receipt || !!pdf.error || (blocked && !accepted)))}><Download size={16}/>{saving ? '导出中…' : '导出'}</button></footer>
  </div></div>;
}
