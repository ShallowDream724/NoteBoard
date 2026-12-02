import { readFileSync } from 'node:fs';
import { expect, it } from 'vitest';
import { documentParser } from '@/features/editor-md/documentExtensions';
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

