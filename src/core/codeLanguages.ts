// Pure metadata shared by file viewers, code-block pickers and lazy grammar loaders.
// Importing this module never initializes or downloads a syntax grammar.
import catalog from './codeLanguageCatalog.json';

type CodeId = keyof typeof catalog;
export type CodeGrammar = Exclude<CodeId, 'plaintext' | 'toml'>;
export interface CodeLanguage {
  value: CodeId;
  label: string;
  aliases: readonly string[];
  grammar: CodeGrammar | null;
}
export const CODE_LANGUAGES: readonly CodeLanguage[] = (Object.keys(catalog) as CodeId[]).map(value => ({
  ...catalog[value], value, grammar: catalog[value].grammar as CodeGrammar | null,
}));

export const LANGUAGE_ALIASES: Readonly<Record<string, string>> = Object.fromEntries(
  CODE_LANGUAGES.flatMap(language => language.aliases.map(alias => [alias, language.value])),
);
const languages = new Map<string, CodeLanguage>(CODE_LANGUAGES.map(language => [language.value, language]));

/** 规范化语言名（别名 → 标准名） */
export function normalizeLanguage(lang: string | null): string {
  if (!lang || lang.trim() === '') return 'plaintext';
  const normalized = lang.toLowerCase().trim();
  return LANGUAGE_ALIASES[normalized] ?? normalized;
}

export function getCodeLanguage(language: string): CodeLanguage | undefined {
  return languages.get(normalizeLanguage(language));
}

export function searchCodeLanguages(query: string): readonly CodeLanguage[] {
  const normalized = query.trim().toLowerCase();
  if (!normalized) return CODE_LANGUAGES;
  const terms = (language: CodeLanguage) => [language.value, language.label.toLowerCase(), ...language.aliases];
  return CODE_LANGUAGES.filter(language => terms(language).some(term => term.includes(normalized)))
    .sort((a, b) => Number(terms(b).some(term => term.startsWith(normalized))) - Number(terms(a).some(term => term.startsWith(normalized))));
}

/** highlightAuto 的字符上限 */
export const HIGHLIGHT_AUTO_LIMIT = 5000;

/** 单个代码块高亮的字符上限（超过则跳过） */
export const SINGLE_BLOCK_LIMIT = 20000;

/** Worker 单个代码块的字符上限 */
export const CODE_HIGHLIGHT_LIMIT = 512_000;
