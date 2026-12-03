import catalog from './fileIconCatalog.json';

/** Presentation metadata only. Document support and save policy remain in docKind. */
export type FileIconTone = 'gray' | 'red' | 'vermilion' | 'orange' | 'yellow'
  | 'green' | 'mint' | 'teal' | 'cyan' | 'blue' | 'indigo' | 'purple' | 'pink' | 'brown';

export interface FileIconDescriptor {
  readonly symbol: string;
  readonly tone: FileIconTone;
  readonly secondaryTone?: FileIconTone;
  readonly native?: true;
}

type IconKind = keyof typeof catalog.icons;
type Rule = readonly [IconKind, readonly string[]];

export const FILE_ICONS = Object.freeze(catalog.icons as Record<IconKind, FileIconDescriptor>);
for (const icon of Object.values(FILE_ICONS)) Object.freeze(icon);

function table(rules: readonly Rule[]): Readonly<Record<string, FileIconDescriptor>> {
  const result: Record<string, FileIconDescriptor> = Object.create(null);
  for (const [kind, names] of rules) for (const name of names) result[name] = FILE_ICONS[kind];
  return Object.freeze(result);
}

const byExtension = table(Object.entries(catalog.extensionRules) as Rule[]);
const byFilename = table([
  ...Object.entries(catalog.filenameRules) as Rule[],
  ...(Object.entries(catalog.configFamilies) as Rule[]).map(([kind, names]): Rule => [
    kind, names.flatMap(name => catalog.configSuffixes.map(suffix => name + suffix)),
  ]),
]);
const byPrefix = Object.entries(catalog.prefixRules) as [string, IconKind][];
const bySuffix = Object.entries(catalog.suffixRules) as [string, IconKind][];

export function resolveFileIcon(path: string, isDir = false, isOpen = false): FileIconDescriptor {
  if (isDir) return isOpen ? FILE_ICONS.folderOpen : FILE_ICONS.folder;
  const name = path.slice(Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\')) + 1).toLowerCase();
  const exact = byFilename[name];
  if (exact) return exact;
  for (const [prefix, kind] of byPrefix) if (name.startsWith(prefix)) return FILE_ICONS[kind];
  for (const [suffix, kind] of bySuffix) if (name.endsWith(suffix)) return FILE_ICONS[kind];
  const dot = name.lastIndexOf('.');
  return (dot >= 0 ? byExtension[name.slice(dot + 1)] : undefined) ?? FILE_ICONS.file;
}
