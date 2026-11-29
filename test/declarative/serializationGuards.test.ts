import { describe, expect, it, vi } from 'vitest';
import { MarkdownManager } from '@tiptap/markdown';
import type { JSONContent } from '@tiptap/core';
import { buildDocumentExtensions, documentParser, materializeDocument, parseMarkdownDocument } from '../../src/features/editor-md/documentExtensions';
import { createMarkdownLexer } from '../../src/features/editor-md/markdownLexer';
import { installAuthoringCodec } from '../../src/features/declarative/codec';
import { inheritAuthoringSource, parseAuthoring, rememberAuthoringSource, serializeAuthoring } from '../../src/features/declarative/authoring';
import { writeAuthoring } from '../../src/features/declarative/write';

const paragraph = (text = '内容'): JSONContent => ({ type: 'paragraph', content: [{ type: 'text', text }] });
function preserves(content: JSONContent[]) {
  const { schema } = documentParser(), doc = schema.nodeFromJSON({ type: 'doc', content }); doc.check();
  const written = writeAuthoring(doc.toJSON(), schema), parsed = parseAuthoring(written.text);
  expect(parsed.diagnostics.filter(item => item.severity === 'error')).toEqual([]);
  expect(schema.nodeFromJSON(parsed.document).toJSON()).toEqual(doc.toJSON()); return written;
}
function table(rows: Array<Array<Record<string, unknown>>>): JSONContent {
  return { type: 'table', content: rows.map((cells, row) => ({ type: 'tableRow', content: cells.map(attrs => ({ type: row ? 'tableCell' : 'tableHeader', attrs, content: [paragraph()] })) })) };
}
describe('declarative serialization preservation guards', () => {
  it('preserves the null color of standard highlight instead of emitting an invalid bg command', () => {
    const doc = parseMarkdownDocument('==中文=='), written = writeAuthoring(doc.toJSON(), doc.type.schema);
    expect(written.text).not.toContain('\\bg[]'); expect(parseMarkdownDocument(written.text).toJSON()).toEqual(doc.toJSON());
  });
  it('retains nondefault ordered list markers in explicit native content', () => {
    const list = { type: 'orderedList', attrs: { start: 3, type: 'a' }, content: [{ type: 'listItem', content: [paragraph()] }] };
    expect(preserves([list]).text).toContain('native');
  });
  it('retains differing row widths, partial widths, row alignments and merged cell dimensions', () => {
    for (const rows of [
      [[{ colwidth: [80] }], [{ colwidth: [120] }]],
      [[{ colwidth: [80] }, {}], [{ colwidth: [80] }, {}]],
      [[{ align: 'left' }], [{ align: 'right' }]],
      [[{ colspan: 2, colwidth: [80, 90] }]],
    ]) expect(preserves([table(rows)]).text).toContain('native');
    expect(preserves([table([[{ colwidth: [80], align: 'left' }, { colwidth: [90], align: 'right' }], [{ colwidth: [80], align: 'left' }, { colwidth: [90], align: 'right' }]])]).text).toContain('widths=[80,90]');
  });
  it('retains image titles, legacy widths and caption representation', () => {
    const base = { type: 'image', attrs: { src: 'image.png', alt: '图片', title: '' } };
    expect(preserves([base]).text).toContain('native');
    for (const image of [
      { ...base, attrs: { ...base.attrs, width: '320px' } },
      { ...base, attrs: { ...base.attrs, alt: null } },
      { ...base, attrs: { ...base.attrs, caption: '纯文本图注', captionContent: null } },
    ]) expect(preserves([image]).text).toContain('native');
    const slotImage = { ...base, attrs: { ...base.attrs, align: 'right' } };
    expect(preserves([{ type: 'imageCollection', attrs: { columns: 1 }, content: [{ type: 'imageSlot', content: [slotImage] }] }]).text).toContain('native');
  });
  it('retains nondefault link attributes and inline display-math ownership', () => {
    expect(preserves([{ type: 'paragraph', content: [{ type: 'text', text: '链接', marks: [{ type: 'link', attrs: { href: 'https://example.test', target: '_self', rel: 'author' } }] }] }]).text).toContain('native');
    expect(preserves([{ type: 'paragraph', content: [{ type: 'mathInline', attrs: { latex: 'x', delimiter: '$$' } }] }]).text).toContain('native');
  });
  it('retains explicit left alignment and adds explain only once around styled blocks', () => {
    expect(preserves([{ ...paragraph(), attrs: { textAlign: 'left' } }]).text).toContain('::: left');
    const written = preserves([{ ...paragraph(), attrs: { textAlign: 'right', blockBackground: '#eff6ff', annotationId: 'note1' } }, { type: 'annotationStore', content: [{ type: 'annotationBody', attrs: { id: 'note1' }, content: [paragraph('说明')] }] }]);
    expect(written.text.match(/explain ref=note1/g)).toHaveLength(1);
  });
  it('keeps adjacent independent lists separate', () => { preserves([{ type: 'bulletList', content: [{ type: 'listItem', content: [paragraph('一')] }] }, { type: 'bulletList', content: [{ type: 'listItem', content: [paragraph('二')] }] }]); });
  it('selects the authoring codec only for nondefault presentation attributes', () => {
    const { manager, schema } = documentParser();
    const ordinary = schema.nodeFromJSON({ type: 'doc', content: [paragraph()] }).toJSON();
    expect(manager.serialize(ordinary)).not.toContain('native');
    const align = schema.nodeFromJSON({ type: 'doc', content: [{ ...paragraph(), attrs: { textAlign: 'right' } }] }).toJSON();
    expect(manager.serialize(align)).toContain('::: right');
    const indent = schema.nodeFromJSON({ type: 'doc', content: [{ ...paragraph(), attrs: { indent: 2 } }] }).toJSON();
    expect(manager.serialize(indent)).toContain('native');
  });
  it('keeps aligned GFM, Markdown emphasis and default highlights beside an authored block without source provenance', () => {
    const plain = '| **Item** | ==Detail== |\n| :--- | ---: |\n| one-two | 1.25 |';
    const table = parseMarkdownDocument(plain).firstChild!.toJSON();
    const { markdown, doc } = materializeDocument({ type: 'doc', content: [
      table, { ...paragraph('Styled'), attrs: { textAlign: 'right' } },
    ] });
    expect(markdown).toContain(plain);
    expect(markdown).toContain('::: right');
    expect(markdown).not.toMatch(/::: table|noteboard-styles|\\native/);
    expect(parseMarkdownDocument(markdown).eq(doc)).toBe(true);
  });
  it('preserves list-shaped prose on the first save beside and inside enhanced Markdown blocks', () => {
    const text = 'files=[{"path": ...}, ...]';
    const { markdown, doc } = materializeDocument({ type: 'doc', content: [
      paragraph(text), { ...paragraph(text), attrs: { textAlign: 'right' } },
    ] });
    expect(markdown).toContain(text);
    expect(parseMarkdownDocument(markdown).eq(doc)).toBe(true);
  });
  it('checks a full mixed document with one parse regardless of paragraph count', () => {
    const manager = new MarkdownManager({ extensions: buildDocumentExtensions(), marked: createMarkdownLexer() });
    const parse = vi.spyOn(manager, 'parse'), { schema } = documentParser();
    installAuthoringCodec(manager, schema);
    const content = Array.from({ length: 250 }, (_, i) => paragraph('Section ' + i));
    content.push({ ...paragraph('Styled'), attrs: { textAlign: 'right' } });
    expect(manager.serialize(schema.nodeFromJSON({ type: 'doc', content }).toJSON())).toContain('Section 249\n\n::: right');
    expect(parse).toHaveBeenCalledTimes(1);
  });
  it('keeps code payload newlines, distinct empty paragraphs and multiline heading text on first save', () => {
    const { markdown, doc } = materializeDocument({ type: 'doc', content: [
      { type: 'heading', attrs: { level: 3 }, content: [{ type: 'text', text: 'First\nSecond' }] },
      { type: 'codeBlock', attrs: { language: 'ts' }, content: [{ type: 'text', text: 'first\n\n' }] },
      { type: 'paragraph' }, { type: 'paragraph' }, paragraph('last'),
    ] });
    expect(parseMarkdownDocument(markdown).eq(doc), markdown).toBe(true);
  });
  it('keeps literal text from becoming block syntax, formulas or HTML entities', () => {
    for (const value of ['# 标题', '- 列表', '1. 顺序', '::: tip', '$x$', '&amp;', '    四个空格', '甲  \n乙', '甲\n\n乙']) preserves([paragraph(value)]);
  });
  it('leaves prose plus signs literal and protects plus signs that would form lists', () => {
    const prose = '从左侧的 + 添加 C++ 和 a++，也可以写 ++说明++';
    expect(preserves([paragraph(prose)]).text).toBe(prose);
    expect(preserves([paragraph('+5'), paragraph('+ 正文'), paragraph('+'), paragraph('中文\n+ continuation\n+')]).text)
      .toBe('+5\n\n\\+ 正文\n\n\\+\n\n中文\n\\+ continuation\n+');
    expect(preserves([{ ...paragraph('+ 标题'), type: 'heading', attrs: { level: 1 } }]).text).toBe('# + 标题');
    expect(preserves([{ type: 'bulletList', content: [{ type: 'listItem', content: [paragraph('+ 不是另一个列表')] }] }]).text)
      .toBe('- \\+ 不是另一个列表');
  });
  it('preserves plus signs and emphasis delimiters inside code and math', () => {
    const source = '`C++ \\+ **code**` 和 $x+1$\n\n```cpp\n++i;\n```\n\n$$\na+b\n$$';
    expect(preserves(parseAuthoring(source).document.content!).text).toBe(source);
  });
  it('keeps a plus sign literal when removing a mark within a bound source line', () => {
    const { schema } = documentParser();
    const parsed = parseAuthoring('\\u{前}\\b{+ 字}');
    const doc = schema.nodeFromJSON(parsed.document);
    rememberAuthoringSource(doc, parsed);
    const edited = schema.node('doc', null, schema.node('paragraph', null, [doc.firstChild!.firstChild!, schema.text('+ 字')]));
    inheritAuthoringSource(doc, edited);
    expect(serializeAuthoring(edited).text).toBe('\\u{前}+ 字');
  });
  it('round-trips both bold syntaxes and retains the authored spelling', () => {
    const { schema } = documentParser();
    const markdown = '甲**添加与整理：**乙 C++ **bold**';
    const command = '甲\\b{添加与整理：}乙 C++ \\b{bold}';
    expect(parseAuthoring(markdown).document).toEqual(parseAuthoring(command).document);
    for (const source of [markdown, command]) {
      const parsed = parseAuthoring(source), doc = schema.nodeFromJSON(parsed.document);
      rememberAuthoringSource(doc, parsed);
      expect(serializeAuthoring(doc).text).toBe(source);
    }
    expect(preserves(parseAuthoring(command).document.content!).text).toBe(markdown);
    const exact = 'prefix\\b{**中文**}suffix \\b{ 含空格 } \\b{\\i{粗斜体}}';
    expect(preserves(parseAuthoring(exact).document.content!).text).toBe('prefix\\b{中文}suffix \\b{ 含空格 } \\b{\\i{粗斜体}}');
  });
  it.each([' ', '\t', ' \t ', ' \n '])('preserves a paragraph containing only whitespace %j', value => {
    preserves([paragraph('正文'), paragraph(value), paragraph('后文')]);
  });
  it('preserves a final hardBreak and annotation ids that match alignment aliases', () => {
    preserves([{ type: 'paragraph', content: [{ type: 'text', text: 'a' }, { type: 'hardBreak' }] }]);
    for (const id of ['left', 'center', 'right', 'L', 'M', 'R', 'middle', 'centre']) {
      const written = preserves([{ type: 'paragraph', content: [{ type: 'text', text: '引用', marks: [{ type: 'annotationReference', attrs: { id } }] }] }, { type: 'annotationStore', content: [{ type: 'annotationBody', attrs: { id }, content: [paragraph('说明')] }] }]);
      expect(written.text).toContain(`annotation id=${id}`);
      expect(parseAuthoring(`::: annotation ${id}\n说明\n:::`).diagnostics.filter(item => item.severity === 'error')).toEqual([]);
    }
  });
});
