// Native parsers retain folding; StreamLanguage retains lexical state and CM's
// incremental, time-sliced parsing for the remaining code-block languages.
// Every grammar is lazy: startup and the language picker load metadata only.
import type { Extension } from '@codemirror/state';
import { LanguageSupport, ParseContext, StreamLanguage, type Language, type StreamParser } from '@codemirror/language';
import type { Parser } from '@lezer/common';
import type { LanguageId } from '../../core/ipc/types';

type CodeMode = Language | LanguageSupport;
const stream = (parser: StreamParser<unknown>) => StreamLanguage.define(parser);
const loaders: Record<LanguageId, (() => Promise<CodeMode>) | null> = {
  markdown: () => import('@codemirror/lang-markdown').then(m => m.markdown()),
  sql: () => import('@codemirror/lang-sql').then(m => m.sql()),
  json: () => import('@codemirror/lang-json').then(m => m.json()),
  yaml: () => import('@codemirror/lang-yaml').then(m => m.yaml()),
  infographic: () => import('@codemirror/lang-yaml').then(m => m.yaml()),
  xml: () => import('@codemirror/lang-xml').then(m => m.xml()),
  html: () => import('@codemirror/lang-html').then(m => m.html()),
  javascript: () => import('@codemirror/lang-javascript').then(m => m.javascript({ jsx: true })),
  typescript: () => import('@codemirror/lang-javascript').then(m => m.javascript({ typescript: true, jsx: true })),
  python: () => import('@codemirror/lang-python').then(m => m.python()),
  c: () => import('@codemirror/lang-cpp').then(m => m.cpp()),
  cpp: () => import('@codemirror/lang-cpp').then(m => m.cpp()),
  php: () => import('@codemirror/lang-php').then(m => m.php()),
  css: () => import('@codemirror/lang-css').then(m => m.css()),
  java: () => import('@codemirror/legacy-modes/mode/clike').then(m => stream(m.java)),
  csharp: () => import('@codemirror/legacy-modes/mode/clike').then(m => stream(m.csharp)),
  kotlin: () => import('@codemirror/legacy-modes/mode/clike').then(m => stream(m.kotlin)),
  dart: () => import('@codemirror/legacy-modes/mode/clike').then(m => stream(m.dart)),
  go: () => import('@codemirror/legacy-modes/mode/go').then(m => stream(m.go)),
  rust: () => import('@codemirror/legacy-modes/mode/rust').then(m => stream(m.rust)),
  ruby: () => import('@codemirror/legacy-modes/mode/ruby').then(m => stream(m.ruby)),
  swift: () => import('@codemirror/legacy-modes/mode/swift').then(m => stream(m.swift)),
  lua: () => import('@codemirror/legacy-modes/mode/lua').then(m => stream(m.lua)),
  r: () => import('@codemirror/legacy-modes/mode/r').then(m => stream(m.r)),
  matlab: () => import('@codemirror/legacy-modes/mode/octave').then(m => stream(m.octave)),
  toml: () => import('@codemirror/legacy-modes/mode/toml').then(m => stream(m.toml)),
  ini: () => import('@codemirror/legacy-modes/mode/properties').then(m => stream(m.properties)),
  latex: () => import('@codemirror/legacy-modes/mode/stex').then(m => stream(m.stex)),
  bash: () => import('@codemirror/legacy-modes/mode/shell').then(m => stream(m.shell)),
  powershell: () => import('@codemirror/legacy-modes/mode/powershell').then(m => stream(m.powerShell)),
  dockerfile: () => import('@codemirror/legacy-modes/mode/dockerfile').then(m => stream(m.dockerFile)),
  mermaid: () => import('./diagramLanguages').then(m => m.mermaidSourceLanguage),
  plantuml: () => import('./diagramLanguages').then(m => m.plantUmlSourceLanguage),
  plaintext: null,
};

interface LanguageRequest {
  ready: Promise<CodeMode | null>;
  mode?: CodeMode | null;
  placeholder?: Parser;
}

const cache = new Map<LanguageId, LanguageRequest>();

function requestLanguage(lang: LanguageId, retry: boolean): LanguageRequest | undefined {
  const load = loaders[lang];
  if (!load) return;
  let request = cache.get(lang);
  if (!request || (retry && request.mode === null)) {
    const current: LanguageRequest = { ready: load().catch(() => null) };
    void current.ready.then(mode => { current.mode = mode; });
    cache.set(lang, current);
    request = current;
  }
  return request;
}

/** A transient chunk failure stays readable and can be retried on the next open. */
export async function loadLanguageExtension(lang: LanguageId): Promise<Extension> {
  return await requestLanguage(lang, true)?.ready ?? [];
}

/** CodeMirror reparses skipped fence bodies once their shared grammar arrives. */
export function codeLanguageParser(lang: LanguageId): Parser | null {
  const request = requestLanguage(lang, false);
  if (!request || request.mode === null) return null;
  if (request.mode instanceof LanguageSupport) return request.mode.language.parser;
  if (request.mode) return request.mode.parser;
  return request.placeholder ??= ParseContext.getSkippingParser(request.ready);
}

export async function loadLanguageFromPath(path: string): Promise<Extension> {
  const { languageFromPath } = await import('../../core/docKind');
  return loadLanguageExtension(languageFromPath(path));
}
