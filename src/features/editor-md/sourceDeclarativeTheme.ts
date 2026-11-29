import { syntaxHighlighting } from '@codemirror/language';
import { EditorView } from '@codemirror/view';
import { tagHighlighter } from '@lezer/highlight';
import { declarativeSourceTags as tag } from './sourceDeclarativeGrammar';

const notation = tagHighlighter([
  { tag: tag.fence, class: 'nb-src-token nb-src-fence' },
  { tag: tag.command, class: 'nb-src-token nb-src-command' },
  { tag: tag.parameter, class: 'nb-src-token nb-src-parameter' },
  { tag: tag.parameterValue, class: 'nb-src-token nb-src-value' },
  { tag: [tag.operator, tag.group], class: 'nb-src-token nb-src-punctuation' },
  { tag: tag.literal, class: 'nb-src-token nb-src-literal' },
]);

export const declarativeSourceTheme = [
  syntaxHighlighting(notation),
  EditorView.theme({
    '.nb-src-fence': { color: 'var(--hljs-punctuation)' },
    '.nb-src-command': { color: 'var(--hljs-keyword)', fontWeight: '600' },
    '.nb-src-parameter': { color: 'var(--hljs-attr)' },
    '.nb-src-value': { color: 'var(--hljs-class)' },
    '.nb-src-punctuation': { color: 'var(--hljs-punctuation)' },
    '.nb-src-literal': { color: 'var(--hljs-string)' },
    '&.cm-focused .cm-nonmatchingBracket': {
      borderRadius: '2px',
      outline: '1px dotted var(--error-500)',
      outlineOffset: '-1px',
    },
    '.cm-content .nb-md-declaration-match': {
      backgroundColor: 'color-mix(in srgb, var(--hljs-keyword) 13%, transparent)',
      boxShadow: 'inset 0 0 0 1px color-mix(in srgb, var(--hljs-keyword) 48%, transparent)',
      outline: 'none',
      borderRadius: '3px',
      textDecoration: 'none',
    },
    '@media (forced-colors: active)': {
      '.cm-content .nb-md-declaration-match': {
        outline: '1px solid Highlight',
        outlineOffset: '-1px',
      },
    },
  }),
];
