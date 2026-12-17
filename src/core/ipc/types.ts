// NoteBoard 前后端共享类型
// 与 src-tauri/src/dto.rs 手工同步
// 序列化约定：结构体字段 camelCase，枚举变体 kebab-case

import { CODE_LANGUAGES, type CodeLanguage } from '../codeLanguages';

export type DocumentKind = 'markdown' | 'noteboard' | 'code' | 'board' | 'image' | 'pdf' | 'mindmap' | 'drawio' | 'bitable' | 'unsupported';
// infographic：NoteBoard 自研信息图声明式源码（YAML/JSON），与 md 内嵌 ```infographic 块同源
export type LanguageId = CodeLanguage['value'] | 'html' | 'mermaid' | 'plantuml' | 'infographic';
export type SavePolicy = 'auto' | 'manual';
export type ViewMode = 'visual' | 'source';
export type Encoding = typeof TEXT_ENCODINGS[number]['id'];
export type Eol = 'crlf' | 'lf';
export type ThemeId = 'chen-guang' | 'hu-po' | 'mo-ye';
export type ThemeMode = ThemeId | 'system';
// 编辑区宽度：预设档位或自定义百分比字符串（如 '75%'）
export type ContentWidth = 'narrow' | 'standard' | 'wide' | 'full' | (string & {});

// ── 枚举清单（与 Rust build.rs 生成的 contract-enums.json 一致）──

export const ALL_DOCUMENT_KINDS: DocumentKind[] = ['markdown', 'noteboard', 'code', 'board', 'image', 'pdf', 'mindmap', 'drawio', 'bitable', 'unsupported'];
export const TEXT_ENCODINGS = [
  { id: 'utf8', label: 'UTF-8', shortLabel: 'UTF-8' },
  { id: 'utf8-bom', label: 'UTF-8 BOM', shortLabel: 'UTF-8 BOM' },
  { id: 'utf16-le', label: 'UTF-16 LE', shortLabel: 'UTF-16 LE' },
  { id: 'utf16-be', label: 'UTF-16 BE', shortLabel: 'UTF-16 BE' },
  { id: 'gb18030', label: '简体中文 (GB18030)', shortLabel: 'GB18030' },
  { id: 'gbk', label: '简体中文 (GBK)', shortLabel: 'GBK' },
  { id: 'big5', label: '繁体中文 (Big5)', shortLabel: 'Big5' },
  { id: 'shift-jis', label: '日文 (Shift JIS)', shortLabel: 'Shift JIS' },
  { id: 'euc-jp', label: '日文 (EUC-JP)', shortLabel: 'EUC-JP' },
  { id: 'euc-kr', label: '韩文 (EUC-KR)', shortLabel: 'EUC-KR' },
  { id: 'windows-1252', label: '西欧 (Windows 1252)', shortLabel: 'Windows 1252' },
  { id: 'mac-roman', label: '西欧 (Mac Roman)', shortLabel: 'Mac Roman' },
  { id: 'windows-1250', label: '中欧 (Windows 1250)', shortLabel: 'Windows 1250' },
  { id: 'windows-1251', label: '西里尔文 (Windows 1251)', shortLabel: 'Windows 1251' },
  { id: 'koi8-r', label: '西里尔文 (KOI8-R)', shortLabel: 'KOI8-R' },
  { id: 'windows-1253', label: '希腊文 (Windows 1253)', shortLabel: 'Windows 1253' },
  { id: 'windows-1254', label: '土耳其文 (Windows 1254)', shortLabel: 'Windows 1254' },
  { id: 'windows-1255', label: '希伯来文 (Windows 1255)', shortLabel: 'Windows 1255' },
  { id: 'windows-1256', label: '阿拉伯文 (Windows 1256)', shortLabel: 'Windows 1256' },
  { id: 'windows-1257', label: '波罗的海语言 (Windows 1257)', shortLabel: 'Windows 1257' },
  { id: 'windows-1258', label: '越南文 (Windows 1258)', shortLabel: 'Windows 1258' },
  { id: 'windows-874', label: '泰文 (Windows 874)', shortLabel: 'Windows 874' },
] as const;
export const ALL_ENCODINGS: Encoding[] = TEXT_ENCODINGS.map(({ id }) => id);
export const ALL_EOLS: Eol[] = ['crlf', 'lf'];
export const ALL_LANGUAGE_IDS: LanguageId[] = [...CODE_LANGUAGES.map(language => language.value), 'html', 'mermaid', 'plantuml', 'infographic'];
export const ALL_THEME_IDS: ThemeId[] = ['chen-guang', 'hu-po', 'mo-ye'];

// ── 文档载荷 ──

export interface DocumentPayload {
  key: string;
  displayName: string;
  dirPath: string;
  kind: DocumentKind;
  language: LanguageId;
  content: string | null;
  encoding: Encoding;
  eol: Eol;
  size: number;
  mtime: number;
  readonly: boolean;
}

export interface WriteResult {
  ok: boolean;
  mtime: number;
  size: number;
  error: WriteError | null;
}

export interface ExpectedDisk {
  mtime: number;
  size: number;
  encoding: Encoding;
  content: string;
}

export type WriteError =
  | { kind: 'permission-denied'; path: string }
  | { kind: 'disk-full' }
  | { kind: 'file-locked'; path: string }
  | { kind: 'readonly'; path: string }
  | { kind: 'path-not-found'; path: string }
  | { kind: 'encoding' | 'conflict'; message: string }
  | { kind: 'io'; message: string };

// ── 文件树节点 ──

export interface FileTreeNode {
  path: string;
  name: string;
  isDir: boolean;
  kind: DocumentKind | null;
  size: number | null;
  mtime: number | null;
  isHidden: boolean;
  isSymlink: boolean;
}

// ── 窗口意图 ──

export type WindowIntent =
  | { type: 'empty' }
  | { type: 'open-files'; paths: string[] }
  | { type: 'adopt-documents'; docs: TransferredDocument[] };

/**
 * 迁移文档（S04 扩充字段；旧字段保留兼容读入）。
 * kind/language/encoding/eol/readonly/mtime/size/baseline/revision/history 为新增，
 * 缺省时由 adopt 侧按集中策略补齐（按 key 推断类型、utf8/lf、基线取 content）。
 */
export interface TransferredDocument {
  key: string;
  content: string | null;
  boardScene: unknown | null;
  isDirty: boolean;
  viewMode: ViewMode | null;
  viewState: ViewStateDto;
  kind?: DocumentKind | null;
  language?: string | null;
  encoding?: string | null;
  encodingOverride?: Encoding | null;
  eol?: string | null;
  persistedEol?: Eol | null;
  readonly?: boolean;
  mtime?: number;
  size?: number;
  baseline?: string | null;
  persistedContent: string | null;
  revision?: number;
  history?: unknown;
  /** R06：编辑器侧 captureViewState 的判别联合快照（选区/滚动/折叠/查看变换） */
  viewStateSnapshot?: unknown;
}

// ── 打开请求队列（S04 C 节协议） ──

/** 打开请求来源 */
export type OpenRequestSource = 'cli' | 'second-instance' | 'drop' | 'dialog' | 'restore';

/** 单个文件的打开请求 */
export interface OpenRequestDto {
  requestId: string;
  batchId: string;
  sequence: number;
  source: OpenRequestSource;
  path: string;
  cwd: string | null;
}

/** list_open_requests 返回条目（携带读取时队列版本） */
export interface OpenRequestItemDto {
  request: OpenRequestDto;
  queueVersion: number;
}

/** 打开请求处理结果（业务处理有明确结果才 ack） */
export type OpenOutcome = 'opened' | 'focused' | 'cancelled' | 'failed';

/** 监听就绪握手结果 */
export interface WindowBootDto {
  protocolVersion: number;
  consumerId: string;
  /** empty | explicit-open | handoff */
  startupMode: 'empty' | 'explicit-open' | 'handoff';
  transferId: string | null;
  queueVersion: number;
}

// ── 文档迁移（transferId 协议） ──

/** 迁移状态机 */
export type TransferState = 'preparing' | 'target-prepared' | 'committed' | 'aborted';

/** 迁移发起响应 */
export interface BeginTransferResponse {
  transferId: string;
  targetLabel: string;
}

/** 迁移状态查询结果 */
export interface TransferStatusDto {
  transferId: string;
  state: TransferState;
  key: string | null;
}

// ── S07 统一文件准备判别结果（G 节） ──

/** already-open precedes reads; known external files carry metadata only.
 * Text candidates are bounded and validated; rejected content becomes unsupported. */
export type PreparedDocument =
  | { type: 'confirmation-required'; key: string; displayName: string; size: number }
  | { type: 'directory'; path: string }
  | {
      type: 'image';
      key: string;
      displayName: string;
      dirPath: string;
      language: string;
      size: number;
      mtime: number;
    }
  | { type: 'text' | 'pdf'; payload: DocumentPayload }
  | {
      type: 'unsupported';
      key: string;
      displayName: string;
      dirPath: string;
      language: string;
      size: number;
      encodingRequired?: boolean;
      encodingMessage?: string;
    }
  | { type: 'already-open'; key: string; ownerLabel: string; ownerIsSelf: boolean }
  | { type: 'failed'; message: string; missing: boolean };

export interface ViewStateDto {
  selection: { anchor: number; head: number } | null;
  scrollTop: number;
  boardViewport: { scrollX: number; scrollY: number; zoom: number } | null;
  foldedRanges: Array<{ from: number; to: number }>;
}

// ── 注册结果 ──

export type RegisterResult =
  | { type: 'ok' }
  | { type: 'already-open'; ownerLabel: string };

// ── 字体 ──

export interface FontFamily {
  family: string;
  aliases?: string[];
  userFaces?: { path: string; weight: number; style: string }[];
  isMonospace: boolean;
  hasCjk: boolean;
}

/** S06 新增 verifying：后台校验中（faces 为空，未验证完成不得当 ready 使用） */
export type FontPackState = 'missing' | 'verifying' | 'ready' | 'invalid';

/** 后端已校验的单个字体字形；path 仅指向 NoteBoard 应用数据目录。 */
export interface FontPackFace {
  family: string;
  weight: string;
  style: string;
  path: string;
}

/** 字体包状态与可注册字形清单。 */
export interface FontPackStatus {
  id: string;
  version: string;
  state: FontPackState;
  installedSizeBytes: number;
  downloadSizeBytes: number;
  downloadUrl: string;
  faces: FontPackFace[];
}

/** 下载进度事件统一使用字节数，totalBytes 在服务端未返回长度时允许为空。 */
export interface DownloadProgress {
  downloadedBytes: number;
  totalBytes?: number | null;
  percent?: number | null;
}

// ── 设置 ──

export interface Settings {
  schemaVersion: number;
  revision: number;
  appearance: AppearanceSettings;
  typography: TypographySettings;
  editor: EditorSettings;
  file: FileSettings;
  layout: LayoutSettings;
  export?: ExportSettings;
  updates?: UpdateSettings;
  shortcuts?: { overrides: Record<string, string[] | null> };
  imageEditor?: ImageEditorPreferences;
}

/** Only changed leaf fields; revision/schema ownership stays in Rust. */
export type SettingsPatch = {
  [Section in 'appearance' | 'typography' | 'editor' | 'file' | 'layout' | 'export' | 'updates' | 'shortcuts']?: Partial<NonNullable<Settings[Section]>>;
} & { imageEditor?: ImageEditorPreferences };

export type ImagePreferenceTool = 'pen' | 'highlighter' | 'line' | 'polyline' | 'rectangle' | 'ellipse'
  | 'text' | 'marker' | 'mosaic' | 'mosaic-brush' | 'spotlight' | 'magnifier' | 'eraser' | 'object-eraser';

/** Style defaults only: content, positions, marker sequence and edit recipes are document state. */
export interface ImageToolPreferences {
  color?: string;
  width?: number;
  pattern?: 'solid' | 'dash' | 'dashdot';
  startHead?: 'none' | 'open' | 'filled';
  endHead?: 'none' | 'open' | 'filled';
  fontSize?: number;
  bold?: boolean;
  italic?: boolean;
  markerSize?: number;
  markerFormat?: 'decimal' | 'roman' | 'alpha';
  markerShape?: 'circle' | 'square';
  markerAppearance?: 'filled' | 'outlined' | 'ring';
  blockSize?: number;
  opacity?: number;
  zoom?: number;
  radius?: number;
  spotlightShape?: 'rectangle' | 'ellipse';
}

export interface ImageEditorPreferences {
  tools?: Partial<Record<ImagePreferenceTool, ImageToolPreferences>>;
  mosaicMode?: 'brush' | 'rectangle';
  magnifierMode?: 'circle' | 'ellipse';
}

/** Reusable page defaults; document item overrides and export acceptance are session state. */
export interface PdfPagePreferences {
  paper: import('../pdfPaper').PdfPaper;
  landscape: boolean;
  marginMm: number;
  horizontalMarginMm: number;
  fontFamily: string;
  fontPt: number;
  lineHeight: number;
  paragraphSpacingEm: number;
  pageNumbers: boolean;
  pageNumberPosition: 'top-left' | 'top-center' | 'top-right' | 'bottom-left' | 'bottom-center' | 'bottom-right';
  pageNumberStyle: 'number' | 'total' | 'dashes';
}
export interface ExportSettings { pandocPath: string; pdf?: Partial<PdfPagePreferences> }
export interface UpdateSettings { ignoredVersion: string }

export interface AppearanceSettings {
  themeMode: ThemeMode;
  systemLightTheme: ThemeId;
  systemDarkTheme: ThemeId;
}

export interface TypographySettings {
  // 正文西文字体（留空跟随系统）
  contentFontFamily: string;
  // 正文中文字体（留空跟随系统）
  contentFontFamilyZh?: string;
  // 代码西文等宽字体
  monoFontFamily: string;
  // 代码中文等宽/中文字体
  monoFontFamilyZh?: string;
  /** Missing source means an older, unclassified preference and must be preserved. */
  monoFontFamilySource?: 'automatic' | 'user' | 'legacy';
  monoFontFamilyZhSource?: 'automatic' | 'user' | 'legacy';
  contentFontSize: number;
  monoFontSize: number;
  contentLineHeight: number;
  // 代码/纯文本行高
  monoLineHeight?: number;
  // Markdown / 正文编辑区最大宽度（预设 wide/standard 等或百分比，默认 wide）
  contentWidth: ContentWidth;
  // 代码 / 纯文本编辑区最大宽度（预设 full/wide 等或百分比，默认 full）
  monoContentWidth?: ContentWidth;
  // 文件树西文字体（留空跟随系统）
  explorerFontFamily?: string;
  // 文件树中文字体（留空跟随系统）
  explorerFontFamilyZh?: string;
  // 文件树字号 (px)
  explorerFontSize?: number;
  // 文件树条目行高 (px)
  explorerLineHeight?: number;
  // 软件界面 UI 西文字体（留空跟随系统）
  uiFontFamily?: string;
  // 软件界面 UI 中文字体（留空跟随系统）
  uiFontFamilyZh?: string;
  // 软件界面 UI 字号 (px)
  uiFontSize?: number;
}

export interface EditorSettings {
  pureMarkdown?: boolean;
  navigationPanelMode?: 'floating' | 'docked';
  tableColumnResizeMode?: 'grow' | 'adjacent';
  selectionToolbarPosition?: 'below' | 'above';
  defaultViewMode: ViewMode;
  softWrap: boolean;
  showLineNumbers: boolean;
  showIndentGuides: boolean;
  tabSize: number;
  insertSpaces: boolean;
  enableMath: boolean;
  enableMermaid: boolean;
  enableAlerts: boolean;
  enableBlockHandle: boolean;
  // 显示空格与空白字符（点/箭头）
  showWhitespace: boolean;
  // 显示换行符号（↵）
  showLineEndings: boolean;
}

export interface FileSettings {
  // 自动保存设置：Markdown / 画板 / 其他文本（默认均关闭，即手动保存）
  autoSaveMarkdown: boolean;
  autoSaveBoard: boolean;
  autoSaveOther: boolean;
  forceManualSave: boolean;
  showHiddenFiles: boolean;
  restoreSession: boolean;
  imageDirName: string;
  imageDeletionPolicy?: 'ask' | 'keep' | 'trash';
  imageCaptionDeletionPolicy?: 'ask' | 'remove' | 'keep';
  largeFileConfirmMb: number;
  // 未保存文件的用户可见暂存目录（绝对路径）
  stagingDirectory: string;
}

// ── 暂存 ──

export interface StagingDocument {
  key: string;
  displayName: string;
  content: string;
  encoding: Encoding;
  eol: Eol;
  // 首次为空，后续传回既有路径以覆盖同一份副本
  targetPath: string | null;
}

export interface StagingResult {
  key: string;
  targetPath: string;
}

// ── 最近关闭窗口 ──

/** A tab remembers navigation intent, never a directory tree or cache. */
export interface ExplorerContext {
  root: string;
  source: 'workspace' | 'tree' | 'parent' | 'locate';
}

type ReadingSelection = { anchor: number; head: number } | null;
export type ReadingState =
  | { kind: 'markdown'; mode: 'source' | 'visual'; selection: ReadingSelection; scrollTop: number; scrollLeft: number }
  | { kind: 'code'; selection: ReadingSelection; scrollTop: number; foldedRanges: { from: number; to: number }[] }
  | {
    kind: 'pdf';
    page: number;
    zoom: number;
    scrollLeft: number;
    /** Offset within the page for legacy sessions lacking a normalized position. */
    scrollTop: number;
    verticalRatio?: number;
    horizontalRatio?: number;
  };

export interface SessionTabSnapshot {
  key: string;
  readingState?: ReadingState;
  isPinned: boolean;
  viewMode: ViewMode | null;
  sourcePath: string | null;
  encoding?: Encoding | null;
  stagedPath: string | null;
  displayName: string;
  explorerContext?: ExplorerContext | null;
}

export interface SessionWindowSnapshot {
  seq: number;
  explorerRoot: string;
  /** The manually opened folder remains distinct from a tab's explicit navigation. */
  explorerWorkspaceRoot?: string | null;
  layout: {
    explorerVisible: boolean;
    explorerWidth: number;
    outlineVisible: boolean;
    outlineWidth: number;
  };
  tabs: SessionTabSnapshot[];
  activeKey: string;
}

export interface SessionSnapshot {
  schemaVersion: number;
  savedAt: number;
  windows: SessionWindowSnapshot[];
}

export interface LayoutSettings {
  statusBarVisible: boolean;
  uiScale: number;
}

// ── 事件载荷 ──

export interface ExternalChangePayload {
  key: string;
  changeType: 'modified' | 'deleted' | 'renamed';
  mtime: number;
  size: number;
  newPath?: string;
}

export interface CreateWindowResponse {
  label: string;
}

export interface ProbeResult {
  size: number;
  kind: DocumentKind;
  isText: boolean;
  exists: boolean;
  isDir: boolean;
}

export interface PathExistsResult {
  exists: boolean;
  isDir: boolean;
}

export interface ReconcileResult {
  removed: string[];
}

export interface ConfirmHandoffResult {
  done: boolean;
}

// ── 应用更新相关类型 ──

export interface UpdateCheckResult {
  // 当前运行客户端版本
  currentVersion: string;
  // 远程 GitHub 最新发布版本
  latestVersion: string;
  // Release 标题
  releaseName?: string | null;
  // GitHub Release 页面链接
  releaseUrl: string;
  // 发布时间戳字符串
  publishedAt?: string | null;
  // 是否有可用新版本
  updateAvailable: boolean;
  // 匹配到的 Windows 安装包文件名
  installerAssetName?: string | null;
  // 安装包直接下载链接
  installerDownloadUrl?: string | null;
  // 安装包文件大小（字节数）
  installerSize?: number | null;
  // Release 更新说明
  releaseBody?: string | null;
}

export interface UpdateDownloadProgress {
  version: string;
  // 已下载字节数
  downloadedBytes: number;
  // 文件总字节数
  totalBytes?: number;
  // 当前进度百分比 (0-100)
  percent?: number;
}

// ── 收藏夹相关类型 ──

export interface FavoriteFileItem {
  id: string;
  type: 'file';
  name: string;
  path: string;
  createdAt: number;
}

export interface FavoriteFolderItem {
  id: string;
  type: 'folder';
  name: string;
  createdAt: number;
  children: FavoriteNode[];
}

export type FavoriteNode = FavoriteFileItem | FavoriteFolderItem;

export interface FavoritesData {
  schemaVersion: number;
  roots: FavoriteNode[];
}


