import { forceParsing, highlightingFor, syntaxTree } from '@codemirror/language';
import type { Extension } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { tags } from '@lezer/highlight';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { HIGHLIGHT_AUTO_LIMIT } from '../../src/core/codeLanguages';
import { nbSyntaxHighlighting } from '../../src/features/editor-code/highlightStyle';
import { declarativeSourceExtensions } from '../../src/features/editor-md/sourceDeclarativeLanguage';
import { markdownSourceLanguage } from '../../src/features/editor-md/sourceMarkdownLanguage';

const views: EditorView[] = [];
afterEach(() => {
  for (const view of views.splice(0)) {
    const parent = view.dom.parentElement;
    view.destroy();
    parent?.remove();
  }
});

function sourceView(doc: string, mode: Extension = markdownSourceLanguage) {
  const view = new EditorView({ doc, parent: document.body.appendChild(document.createElement('div')), extensions: [mode, nbSyntaxHighlighting] });
  views.push(view);
  return view;
}

function tokenAt(view: EditorView, text: string) {
  forceParsing(view, view.state.doc.length, 30);
  const at = view.state.doc.toString().indexOf(text) + 1;
  return syntaxTree(view.state).resolveInner(at).name;
}

describe('fenced code in document source mode', () => {
  it('loads a declared language through an alias inside nested NB and Markdown containers', async () => {
    const source = [
      '> :::: fold title="Examples"', '> ::: tip', '> ~~~Py linenos',
      '> def greet(name):', '>     return "hello"', '> ~~~', '> :::', '> ::::',
    ].join('\n');
    const view = sourceView(source, declarativeSourceExtensions);
    await vi.waitFor(() => expect(tokenAt(view, 'return')).toBe('return'));
    const keywordClass = highlightingFor(view.state, [tags.controlKeyword]);
    expect(view.dom.getElementsByClassName(keywordClass!)[0]?.textContent).toBe('return');
    expect(view.dom.querySelectorAll('.nb-src-fence')).toHaveLength(4);
    expect(view.state.doc.toString()).toBe(source);
  });

  it('loads a legacy grammar in Markdown and removes it when changing its fence to plain text', async () => {
    const view = sourceView('> ```rb\n> def greet(name)\n>   puts "Hello"\n> end\n> ```');
    await vi.waitFor(() => expect(tokenAt(view, '"Hello"')).toBe('string'));
    view.dispatch({ changes: { from: 5, to: 7, insert: 'text' } });
    expect(tokenAt(view, '"Hello"')).toBe('CodeText');
  });

  it('infers language for an unlabelled fence and replaces stale colors after editing its content', async () => {
    const view = sourceView('```\nconst count = 12;\n```');
    await vi.waitFor(() => expect(tokenAt(view, 'const')).toBe('const'));
    const line = view.state.doc.line(2);
    view.dispatch({ changes: { from: line.from, to: line.to, insert: '这是一段普通文字' } });
    expect(tokenAt(view, '普通文字')).toBe('CodeText');
  });

  it('infers Python and multi-line JSON after removing quote and list prefixes', async () => {
    const view = sourceView([
      '> ```', '> # A comment', '> def twice(value):', '>     return value * 2', '> ```',
      '', '- ~~~', '  {', '    "answer": 42,', '    "values": [true, false]', '  }', '  ~~~',
    ].join('\n'));
    await vi.waitFor(() => {
      expect(tokenAt(view, 'twice')).toBe('VariableName');
      expect(tokenAt(view, '"answer"')).toBe('PropertyName');
    });
  });

  it('colors Mermaid and PlantUML diagram fences through the same lazy language registry', async () => {
    const view = sourceView([
      '```mermaid', 'flowchart LR', '  A[收集想法] --> B[整理结构]', '```',
      '', '```puml', '@startuml', 'actor Alice', '/\' comment', 'continues \'/', 'Alice -> Bob: Hello', '@enduml', '```',
    ].join('\n'));
    await vi.waitFor(() => {
      expect(tokenAt(view, 'flowchart')).toBe('keyword');
      expect(tokenAt(view, '收集想法')).toBe('string');
      expect(tokenAt(view, '-->')).toBe('operator');
      expect(tokenAt(view, '@startuml')).toBe('meta');
      expect(tokenAt(view, 'continues')).toBe('comment');
    });
  });

  it('uses plain code for explicit fallback, ambiguous content, and oversized unlabelled fences', () => {
    for (const [name, body] of [
      ['text', 'const value = 1;'],
      ['unknown', 'const value = 1;'],
      ['', 'ordinary notes about a project'],
      ['', 'Select the right answer from the list.'],
      ['', 'const value = 1;\n' + 'a'.repeat(HIGHLIGHT_AUTO_LIMIT)],
    ]) {
      const view = sourceView(`\`\`\`${name}\n${body}\n\`\`\``);
      expect(tokenAt(view, body.slice(0, 5))).toBe('CodeText');
    }
  });
});
