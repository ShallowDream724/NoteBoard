import { matchBrackets, syntaxTree, type MatchResult } from '@codemirror/language';
import { StateField, type EditorState } from '@codemirror/state';
import { Decoration, EditorView, type DecorationSet } from '@codemirror/view';

const partner = new Map([
  ['NBBlockOpen', 'NBBlockClose'],
  ['NBBlockClose', 'NBBlockOpen'],
  ['NBArgumentsOpen', 'NBArgumentsClose'],
  ['NBArgumentsClose', 'NBArgumentsOpen'],
  ['NBContentOpen', 'NBContentClose'],
  ['NBContentClose', 'NBContentOpen'],
]);
const declarationMark = Decoration.mark({ class: 'nb-md-declaration-match' });
const matchingMark = Decoration.mark({ class: 'cm-matchingBracket' });
const nonmatchingMark = Decoration.mark({ class: 'cm-nonmatchingBracket' });
const plainBrackets = '()[]{}';
const literalNodes = new Set(['Escape', 'InlineCode', 'NBParameterValue', 'String']);

type BracketMatch = MatchResult & { declared?: true };

function matchAt(state: EditorState, pos: number, side: -1 | 1, selectionEnd?: number): BracketMatch | null {
  const tree = syntaxTree(state);
  const at = side < 0 ? pos - 1 : pos;
  if (at < 0 || at >= tree.length) return null;

  const node = tree.resolveInner(pos, side);
  const opposite = partner.get(node.name);
  if (opposite) {
    if (selectionEnd !== undefined && (node.from !== pos || node.to !== selectionEnd)) return null;
    // The pair lives on the parent's edges, even when its body contains nested declarations.
    const other = node.name.endsWith('Open') ? node.parent?.lastChild : node.parent?.firstChild;
    const end = other?.name === opposite ? other : undefined;
    return { start: node, end, matched: Boolean(end), declared: true };
  }

  if (selectionEnd !== undefined && selectionEnd !== at + 1) return null;
  if (literalNodes.has(node.name)) return null;
  const index = plainBrackets.indexOf(state.sliceDoc(at, at + 1));
  if (index < 0) return null;
  return index % 2 === 0 ? matchBrackets(state, at, 1) : matchBrackets(state, at + 1, -1);
}

function matchDecorations(state: EditorState): DecorationSet {
  const decorations = [];
  for (const range of state.selection.ranges) {
    const match = range.empty
      ? matchAt(state, range.head, -1) ?? matchAt(state, range.head, 1)
      : matchAt(state, range.from, 1, range.to);
    if (!match) continue;

    const { start, end, matched, declared } = match;
    if (declared && !matched) continue;
    const mark = declared ? declarationMark : matched ? matchingMark : nonmatchingMark;
    decorations.push(mark.range(start.from, start.to));
    if (end) decorations.push(mark.range(end.from, end.to));
  }
  return Decoration.set(decorations, true);
}

export const declarativeBracketMatching = StateField.define<DecorationSet>({
  create: matchDecorations,
  update(decorations, transaction) {
    if (transaction.docChanged || transaction.selection || syntaxTree(transaction.startState) !== syntaxTree(transaction.state)) {
      return matchDecorations(transaction.state);
    }
    return decorations;
  },
  provide: (field) => EditorView.decorations.from(field),
});
