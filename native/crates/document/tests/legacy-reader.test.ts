import { readFileSync } from 'node:fs';
import { expect, it } from 'vitest';
import { documentParser, parseMarkdownDocument } from '@/features/editor-md/documentExtensions';
import { parseNativeNode, serializeNativeNode } from '@/features/editor-md/editorDocumentCodec';
import { decodeNativeFile } from '@/core/nativeDocument';
import { parseNativeAuthoring } from '@/features/editor-md/nativeAuthoringSource';

it('opens the native-edited example with the released editor codec and schema', () => {
  const source = readFileSync(process.env.NOTEBOARD_CODEC_PROBE_OUTPUT!, 'utf8');
  const decoded = decodeNativeFile(source);
  expect(decoded.diagnostics).toEqual([]);
  const document = parseNativeNode(source, documentParser().schema);
  document.check();
  const types: string[] = [];
  document.descendants(node => { types.push(node.type.name); });
  expect(types).not.toContain('nativeError');
  expect(types).toEqual(expect.arrayContaining(['imageCollection', 'table', 'mermaidBlock', 'mathBlock']));
  expect(document.textContent).toContain('欢迎使用 NoteBoard Native');
  expect(serializeNativeNode(document)).toBe(source);
});

it('agrees on authored annotation identities, anchor marks and stored source', () => {
  const source = readFileSync(process.env.NOTEBOARD_ANNOTATION_PROBE_OUTPUT!, 'utf8');
  const { diagnostics, metadata } = decodeNativeFile(source);
  expect(diagnostics).toEqual([]);
  const schema = documentParser().schema;
  const parsed = parseNativeNode(source, schema, '');
  parsed.check();
  const authored = parseNativeAuthoring(String(metadata.authoring?.source), '');
  expect(authored.diagnostics.filter(item => item.severity === 'error')).toEqual([]);
  expect(schema.nodeFromJSON(authored.document).eq(parsed)).toBe(true);
});

it('opens a Rust-edited Markdown table with the released Markdown extensions', () => {
  const source = readFileSync(process.env.NOTEBOARD_TABLE_PROBE_OUTPUT!, 'utf8');
  const document = parseMarkdownDocument(source);
  document.check();
  expect(document.firstChild?.attrs.tableStyle).toBe('three-line');
  const row = document.child(1).child(1);
  expect(row.attrs.height).toBe(57);
  const cell = row.child(0);
  expect(cell.attrs).toMatchObject({ colwidth: [100, 135], colspan: 2, rowspan: 2, background: '#bfdbfe' });
  expect(cell.child(0).textContent).toBe('甲');
  expect(cell.child(1).textContent).toBe('乙');
});

it('decodes an NB table edited as a compact grid through the print companion path', () => {
  const disk = readFileSync(process.env.NOTEBOARD_COMPACT_TABLE_PROBE_OUTPUT!, 'utf8');
  const { document, diagnostics } = decodeNativeFile(disk);
  expect(diagnostics).toEqual([]);
  const parsed = documentParser().schema.nodeFromJSON(document);
  parsed.check();
  const table = parsed.firstChild!;
  expect(table.attrs.caption).toBe('表注');
  expect(table.child(0).child(0).attrs.rowspan).toBe(2);
  expect(table.child(0).child(1).attrs.colspan).toBe(2);
  expect(table.child(1).attrs.height).toBe(42);
  expect(table.child(1).child(1).attrs.background).toBe('#dceee1');
  expect(table.child(1).child(1).textContent).toBe('36');
});

