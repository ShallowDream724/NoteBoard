import { EditorState } from '@codemirror/state';
import { describe, expect, it } from 'vitest';

import { declarativeSourceLanguage } from '../../src/features/editor-md/sourceDeclarativeGrammar';
import { declarativeBracketMatching } from '../../src/features/editor-md/sourceDeclarativeMatching';

const declaration = 'nb-md-declaration-match';
const standard = 'cm-matchingBracket';

function setup(doc: string, anchor: number) {
  return EditorState.create({
    doc,
    selection: { anchor },
    extensions: [declarativeSourceLanguage, declarativeBracketMatching],
  });
}

function matchRanges(state: EditorState) {
  const ranges: { from: number; to: number; className: string }[] = [];
  state.field(declarativeBracketMatching).between(0, state.doc.length, (from, to, value) => {
    ranges.push({ from, to, className: value.spec.class });
  });
  return ranges.sort((a, b) => a.from - b.from);
}

function expectPair(state: EditorState, first: number, last: number, length: number, className = declaration) {
  expect(matchRanges(state)).toEqual([
    { from: first, to: first + length, className },
    { from: last, to: last + length, className },
  ]);
}

describe('NB source delimiter matching', () => {
  it('matches only each nested block’s own markers, including the full multi-colon runs', () => {
    const doc = ':::: fold "Details"\n::: note\n正文\n:::\n::::';
    const innerOpen = doc.indexOf('::: note');
    const innerClose = doc.indexOf('\n:::\n') + 1;
    const outerClose = doc.lastIndexOf('::::');
    let state = setup(doc, 2);
    expectPair(state, 0, outerClose, 4);

    state = state.update({ selection: { anchor: innerOpen } }).state;
    expectPair(state, innerOpen, innerClose, 3);

    state = state.update({ selection: { anchor: innerClose + 3, head: innerClose } }).state;
    expectPair(state, innerOpen, innerClose, 3);

    state = state.update({ selection: { anchor: innerOpen, head: innerOpen + 4 } }).state;
    expect(matchRanges(state)).toEqual([]);
  });

  it('favors an adjacent left argument marker and then looks to the right', () => {
    const doc = '\\color[red]{正文}';
    const argsOpen = doc.indexOf('[');
    const argsClose = doc.indexOf(']');
    const contentOpen = doc.indexOf('{');
    const contentClose = doc.indexOf('}');
    let state = setup(doc, contentOpen);
    expectPair(state, argsOpen, argsClose, 1);

    state = state.update({ selection: { anchor: argsOpen } }).state;
    expectPair(state, argsOpen, argsClose, 1);

    state = state.update({ selection: { anchor: contentOpen, head: contentOpen + 1 } }).state;
    expectPair(state, contentOpen, contentClose, 1);
  });

  it('keeps nested inline content groups separate when closing braces touch', () => {
    const doc = '\\note{锚点}{\\blur{正文}}';
    const outerOpen = doc.indexOf('}{') + 1;
    const innerOpen = doc.lastIndexOf('{');
    const innerClose = doc.indexOf('}}');
    let state = setup(doc, innerClose + 1);
    expectPair(state, innerOpen, innerClose, 1);

    state = state.update({ selection: { anchor: doc.length } }).state;
    expectPair(state, outerOpen, innerClose + 1, 1);
  });

  it('pairs width-list brackets in block arguments', () => {
    const doc = '::: table 1*2 widths=[40,60]\n:::';
    const argsOpen = doc.indexOf('[');
    expectPair(setup(doc, argsOpen), argsOpen, doc.indexOf(']'), 1);
  });

  it('clears marks when an edit removes the closing fence', () => {
    const doc = '::: note\n正文\n:::';
    const close = doc.lastIndexOf(':::');
    let state = setup(doc, 3);
    expectPair(state, 0, close, 3);

    state = state.update({ changes: { from: close, to: doc.length } }).state;
    expect(matchRanges(state)).toEqual([]);
  });

  it.each([
    ['fenced code', '```md\n::: note\n:::\n```', '::: note'],
    ['inline code', '`\\color[red]{正文}`', '['],
    ['escaped text', '\\{\\}', '{'],
    ['a quoted argument', '::: fold "title [] {}"\n正文\n:::', '['],
  ])('skips delimiter lookalikes in %s', (_, doc, token) => {
    expect(matchRanges(setup(doc, doc.indexOf(token) + 1))).toEqual([]);
  });

  it('matches ordinary brackets and structural JSON but skips punctuation in JSON strings', () => {
    const doc = '正文 (示例)\n\n::: native version=1\n{"type":"paragraph","marks":[],"text":"{}"}\n:::';
    const plainOpen = doc.indexOf('(');
    const plainClose = doc.indexOf(')');
    const jsonOpen = doc.indexOf('{');
    const jsonClose = doc.lastIndexOf('}');
    const quotedOpen = doc.indexOf('{}');
    let state = setup(doc, plainClose);
    expectPair(state, plainOpen, plainClose, 1, standard);

    state = state.update({ selection: { anchor: jsonOpen } }).state;
    expectPair(state, jsonOpen, jsonClose, 1, standard);

    state = state.update({ selection: { anchor: quotedOpen + 1 } }).state;
    expect(matchRanges(state)).toEqual([]);
  });
});
