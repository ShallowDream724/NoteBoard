import { describe, expect, it } from 'vitest';
import { highlightTree, tagHighlighter, tags } from '@lezer/highlight';
import { declarativeSourceLanguage, declarativeSourceTags } from '../../src/features/editor-md/sourceDeclarativeGrammar';

const parser = declarativeSourceLanguage.language.parser;
const parse = (...lines: string[]) => parser.parse(lines.join('\n'));

function highlighted(source: string) {
  const result: [string, string][] = [];
  const styles = tagHighlighter([
    ...Object.entries(declarativeSourceTags).map(([name, tag]) => ({ tag, class: name })),
    { tag: tags.link, class: 'link' },
    { tag: tags.propertyName, class: 'property' },
    { tag: tags.string, class: 'string' },
    { tag: tags.number, class: 'number' },
    { tag: tags.bool, class: 'boolean' },
  ]);
  highlightTree(parser.parse(source), styles, (from, to, style) => result.push([source.slice(from, to), style]));
  return result;
}

describe('NoteBoard source grammar', () => {
  it('assigns separate tokens to fences, names, keys, operators, and values', () => {
    const source = ['::: fold title = "A [label]"', '\\color[#2563eb]{[link](url)}', ':::'].join('\n');
    expect(highlighted(source)).toEqual([
      [':::', 'fence'], ['fold', 'command'], ['title', 'parameter'], ['=', 'operator'], ['"A [label]"', 'parameterValue'],
      ['\\color', 'command'], ['[', 'group'], ['#2563eb', 'parameterValue'], [']', 'group'], ['{', 'group'], ['[link](url)', 'link'],
      ['}', 'group'], [':::', 'fence'],
    ]);
  });

  it('parses native records as JSON across multiple lines and nested arrays', () => {
    const source = [
      '::: native version=1', '{', '  "content": [', '    {"type":"text","marks":[],"active":true,"order":2}',
      '  ]', '}', ':::', '', '[a](https://example.com)',
    ].join('\n');
    const tree = parser.parse(source);
    expect(tree.resolveInner(source.indexOf('"content"') + 1).name).toBe('PropertyName');
    expect(tree.resolveInner(source.indexOf('"marks"') + 8, 1).name).toBe('[');
    expect(highlighted(source)).toEqual(expect.arrayContaining([
      ['"content"', 'property'], ['"text"', 'string'], ['true', 'boolean'], ['2', 'number'],
    ]));
    expect(highlighted(source).filter(([, style]) => style.includes('link'))).toEqual([['[a](https://example.com)', 'link']]);
  });

  it('keeps nested declarative blocks and Markdown containers structurally separate', () => {
    const lines = ['> :::: fold "Title"', '> ::: tip', '> **bold** \\b{\\i{text}}', '> :::', '> ::::'];
    const source = lines.join('\n');
    const tree = parse(...lines);
    const nested = tree.resolveInner(source.indexOf(':::', source.indexOf('\n')) + 1).parent!;
    expect(nested.name).toBe('NBBlock');
    expect(nested.lastChild?.name).toBe('NBBlockClose');
    expect(source.slice(nested.lastChild!.from, nested.lastChild!.to)).toBe(':::');
    expect(tree.resolveInner(source.indexOf('bold')).name).toBe('StrongEmphasis');
    expect(tree.resolveInner(source.indexOf('\\i') + 1).name).toBe('NBCommand');
    expect(tree.resolveInner(source.lastIndexOf('::::') + 1).parent?.firstChild?.from).toBe(2);
  });

  it('does not recognize commands in fenced code or inline code', () => {
    const source = ['::: tip', '```', '::: native', '\\b{literal}', ':::', '```', '', '`\\b{literal}`', ':::'].join('\n');
    expect(highlighted(source).filter(([, style]) => style === 'command')).toEqual([['tip', 'command']]);
    expect(parser.parse(source).resolveInner(source.indexOf('::: native') + 1).name).toBe('CodeText');
  });

  it('keeps declaration-like text and colon runs inside display math opaque', () => {
    const source = ['::: tip', '$$', '::: note', '\\b{literal}', ':::', '$$', ':::'].join('\n');
    expect(highlighted(source).filter(([, style]) => style === 'command')).toEqual([['tip', 'command']]);
    expect(parser.parse(source).resolveInner(source.indexOf('::: note') + 1).name).toBe('NBDisplayMath');
  });
});
