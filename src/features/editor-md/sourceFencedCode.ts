import type { markdown } from '@codemirror/lang-markdown';
import { parseMixed } from '@lezer/common';
import { getCodeLanguage, HIGHLIGHT_AUTO_LIMIT } from '../../core/codeLanguages';
import type { LanguageId } from '../../core/ipc/types';
import { codeLanguageParser } from '../editor-code/languages';
import { diagramLanguage } from './diagramSyntax';

type MarkdownExtensions = NonNullable<NonNullable<Parameters<typeof markdown>[0]>['extensions']>;

const syntaxHints: readonly [LanguageId, RegExp][] = [
  ['python', /^ *(?:(?:async +)?def +\w+\([^\n]*\)(?: *->[^\n:]+)? *:|class +\w+(?:\([^\n]*\))? *:|from +[.\w]+ +import +[\w*(]|import +[\w.]+ +as +\w+)/m],
  ['typescript', /^ *(?:(?:export +)?type +\w+(?:<[^\n>]*>)? *=|(?:const|let|var) +[$\w]+ *: *[\w[{][^=\n]*=)/m],
  ['go', /^ *(?:package +main\s|func +(?:\([^\n]*\) +)?\w+\()/m],
  ['rust', /^ *(?:(?:pub +)?(?:async +)?fn +\w+\(|use +(?:std|crate|super)::)/m],
  ['cpp', /^ *(?:# *include *<(?:iostream|vector|string)>|(?:using +namespace +)?std::)/m],
  ['c', /^ *# *include *<(?:stdio|stdlib|stdint|string)\.h>/m],
  ['java', /^ *(?:import +java\.[\w.*]+;|public +static +void +main\(|System\.out\.print)/m],
  ['php', /^<\?php\b/],
  ['sql', /^ *(?:SELECT\s+(?:\*|DISTINCT\b)[^;]*?\s+FROM\s+\w|SELECT\s+[^;]+?\s+FROM\s+\w+\s*(?:WHERE\b|;)|INSERT\s+INTO\s+\w[^;]+?\s+VALUES\s*\(|CREATE\s+TABLE\s+\w+\s*\()/im],
  ['css', /^ *(?:[.#:]?[\w-]+|\*)\s*\{\s*[\w-]+\s*:[^;{}]+;/m],
  ['mermaid', /^(?:(?:flowchart|graph) +(?:TB|TD|BT|RL|LR)|sequenceDiagram)[ \t]*(?:\n|$)/i],
  ['plantuml', /^@start(?:uml|mindmap|wbs|gantt|salt)\b/i],
];

function declaredLanguage(info: string): LanguageId | undefined {
  if (/^x?html$/i.test(info)) return 'html';
  return diagramLanguage(info) ?? getCodeLanguage(info)?.value;
}

function inferLanguage(sample: string): LanguageId | undefined {
  const source = sample.trim();
  const shebang = /^#![^\n]*[\s/](python(?:3)?|node|bash|sh|zsh)(?=\s|$)/.exec(source);
  if (shebang) return declaredLanguage(shebang[1]);

  if (/^(?:\{\s*"|\[)/.test(source)) {
    try {
      const data: unknown = JSON.parse(source);
      if (!Array.isArray(data) || data.length > 1 || (data[0] && typeof data[0] === 'object')) return 'json';
    } catch { /* An incomplete object or array may be ordinary code. */ }
  }
  if (/^<!doctype +html\b/i.test(source)) return 'html';
  if (/^<\?xml\s|^<[\w:.-]+\b[^<>]*\/>$|^<([a-z][\w:.-]*)\b[^<>]*>[\s\S]*<\/\1\s*>$/i.test(source)) {
    return /^<(?:html|head|body|main|div|span|p|a|script|style)\b/i.test(source) ? 'html' : 'xml';
  }

  const matches = syntaxHints.filter(([, hint]) => hint.test(source));
  if (matches.length) return matches.length === 1 ? matches[0][0] : undefined;
  if (/^ *(?:(?:export +)?(?:const|let|var) +[$\w]+ *=|(?:export +)?(?:async +)?function +\w+\([^\n]*\) *\{|console\.(?:log|warn|error)\()/m.test(source)) {
    return 'javascript';
  }
}

/** Mount only the code payload so Markdown retains ownership of fences and quote/list markers. */
export const sourceFencedCode: MarkdownExtensions = {
  wrap: parseMixed((node, input) => {
    if (node.name !== 'FencedCode') return null;
    const fence = node.node;
    const firstText = fence.getChild('CodeText');
    if (!firstText) return null;
    const info = fence.getChild('CodeInfo');
    const language = info
      ? declaredLanguage(input.read(info.from, Math.min(info.from + 80, info.to)).split(/\s+/, 1)[0])
      : node.to - firstText.from <= HIGHLIGHT_AUTO_LIMIT
        ? inferLanguage(fence.getChildren('CodeText').map(text => input.read(text.from, text.to)).join(''))
        : undefined;
    const parser = language && codeLanguageParser(language);
    return parser ? { parser, overlay: child => child.name === 'CodeText', bracketed: true } : null;
  }),
};
