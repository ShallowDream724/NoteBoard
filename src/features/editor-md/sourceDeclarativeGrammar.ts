import { jsonLanguage } from '@codemirror/lang-json';
import { markdown } from '@codemirror/lang-markdown';
import type { LanguageSupport } from '@codemirror/language';
import { parseMixed } from '@lezer/common';
import { Tag, tags } from '@lezer/highlight';
import { readParameterTokens } from '../declarative/registry';
import {
  blockCommandBoundary, blockCommandOpening, readInlineCommand,
  type DelimitedGroup, type InlineCommandRanges,
} from '../declarative/syntax';
import { sourceFormattingGrammar } from './sourceFormattingGrammar';
import { sourceFencedCode } from './sourceFencedCode';
import { mathClosingDelimiter, ownLineMathFence } from './mathSyntax';

export const declarativeSourceTags = {
  fence: Tag.define(),
  command: Tag.define(),
  parameter: Tag.define(),
  parameterValue: Tag.define(),
  operator: Tag.define(),
  group: Tag.define(),
  literal: Tag.define(),
};

type MarkdownConfiguration = Exclude<NonNullable<NonNullable<Parameters<typeof markdown>[0]>['extensions']>, readonly unknown[]>;
type Line = Parameters<NonNullable<NonNullable<MarkdownConfiguration['parseBlock']>[number]['parse']>>[1];
type InlineContext = Parameters<NonNullable<MarkdownConfiguration['parseInline']>[number]['parse']>[0];
type Element = ReturnType<InlineContext['elt']>;
type ElementFactory = Pick<InlineContext, 'elt'>;

function containerLine(opening: Line): (line: Line) => boolean {
  const indent = opening.baseIndent;
  const markers = opening.markers.length;
  return line => line.markers.length >= markers && (!line.next || line.baseIndent >= indent);
}

function displayMathOpening(line: Line) {
  if (line.next !== 36 && line.next !== 92) return undefined;
  const marker = ownLineMathFence(line.text.slice(line.basePos));
  return marker === '\\]' ? undefined : marker;
}

function parameterValue(context: ElementFactory, source: string, from: number): Element {
  const to = from + source.length;
  // The registry's list value is a JSON array of widths. Quoted values and
  // colors stay whole so their internal punctuation belongs to the value.
  if (!source.startsWith('[')) return context.elt('NBParameterValue', from, to);
  const closed = source.endsWith(']');
  const children = [context.elt('NBArgumentsOpen', from, from + 1)];
  const innerEnd = closed ? to - 1 : to;
  if (innerEnd > from + 1) children.push(context.elt('NBParameterValue', from + 1, innerEnd));
  if (closed) children.push(context.elt('NBArgumentsClose', innerEnd, to));
  return context.elt('NBArguments', from, to, children);
}

function parameters(context: ElementFactory, source: string, offset: number): Element[] {
  const elements: Element[] = [];
  for (const { text, from, to } of readParameterTokens(source).tokens) {
    const assignment = /^([a-z][a-z0-9-]*)=/i.exec(text);
    if (!assignment) {
      elements.push(parameterValue(context, source.slice(from, to), offset + from));
      continue;
    }
    const nameTo = from + assignment[1].length;
    const operator = source.indexOf('=', nameTo);
    const value = source.slice(operator + 1, to);
    const trimmed = value.trimStart();
    elements.push(context.elt('NBParameter', offset + from, offset + nameTo));
    elements.push(context.elt('NBParameterOperator', offset + operator, offset + operator + 1));
    if (trimmed) elements.push(parameterValue(context, trimmed, offset + to - trimmed.length));
  }
  return elements;
}

function group(
  context: InlineContext, offset: number, boundary: DelimitedGroup, end: number,
  names: readonly [string, string, string], content: (from: number, to: number) => Element[],
): Element {
  const from = offset + boundary.from;
  const closed = boundary.close >= 0;
  const to = closed ? offset + boundary.close : end;
  const children = [context.elt(names[1], from, from + 1), ...content(from + 1, to)];
  if (closed) children.push(context.elt(names[2], to, to + 1));
  return context.elt(names[0], from, to + Number(closed), children);
}

const grammar: MarkdownConfiguration = {
  defineNodes: [
    { name: 'NBBlock', block: true },
    { name: 'NBDisplayMath', block: true, style: tags.special(tags.string) },
    'NBMarkdownBody', 'NBJsonBody', 'NBBodyText', 'NBInlineCommand', 'NBArguments', 'NBContentGroup',
    { name: 'NBBlockOpen', style: declarativeSourceTags.fence },
    { name: 'NBBlockClose', style: declarativeSourceTags.fence },
    { name: 'NBCommand', style: declarativeSourceTags.command },
    { name: 'NBParameter', style: declarativeSourceTags.parameter },
    { name: 'NBParameterValue', style: declarativeSourceTags.parameterValue },
    { name: 'NBParameterOperator', style: declarativeSourceTags.operator },
    { name: 'NBArgumentsOpen', style: declarativeSourceTags.group },
    { name: 'NBArgumentsClose', style: declarativeSourceTags.group },
    { name: 'NBContentOpen', style: declarativeSourceTags.group },
    { name: 'NBContentClose', style: declarativeSourceTags.group },
    { name: 'NBInlineLiteral', style: declarativeSourceTags.literal },
  ],
  parseBlock: [{
    name: 'NoteBoardDisplayMath',
    before: 'FencedCode',
    endLeaf: (_context, line) => !!displayMathOpening(line),
    parse(context, line) {
      const opening = displayMathOpening(line);
      if (!opening) return false;
      const inContainer = containerLine(line);
      const closing = mathClosingDelimiter(opening);
      const from = context.lineStart + line.pos;
      let to = context.lineStart + line.text.length;
      while (context.nextLine() && inContainer(line)) {
        const marker = ownLineMathFence(line.text.slice(line.basePos));
        if (opening === '\\[' && marker === opening) break;
        to = context.lineStart + line.text.length;
        if (marker === closing) {
          context.nextLine();
          break;
        }
      }
      context.addElement(context.elt('NBDisplayMath', from, to));
      return true;
    },
  }, {
    name: 'NoteBoardBlock',
    before: 'FencedCode',
    endLeaf(_context, line) {
      return line.next === 58 && !!blockCommandOpening(line.text.slice(line.basePos));
    },
    parse(context, line) {
      if (line.next !== 58) return false;
      const opening = blockCommandOpening(line.text.slice(line.basePos));
      if (!opening) return false;
      const base = context.lineStart + line.basePos;
      const from = base + opening.indent;
      const children = [
        context.elt('NBBlockOpen', from, from + opening.length),
        context.elt('NBCommand', base + opening.nameFrom, base + opening.parametersFrom),
        ...parameters(context, opening.parameters, base + opening.parametersFrom),
      ];
      const boundary = blockCommandBoundary(opening);
      const inContainer = containerLine(line);
      const bodyFrom = context.lineStart + line.text.length + 1;
      const ranges: { from: number; to: number }[] = [];
      const marks: Element[] = [];
      const addBodyRange = (start: number, end: number) => {
        if (start >= end) return;
        const previous = ranges[ranges.length - 1];
        if (previous?.to === start) previous.to = end;
        else ranges.push({ from: start, to: end });
      };
      let bodyTo = bodyFrom;
      let to = bodyFrom - 1;
      let close: Element | undefined;
      while (context.nextLine() && inContainer(line)) {
        const closing = boundary(line.text.slice(line.basePos));
        to = context.lineStart + line.text.length;
        if (closing) {
          marks.push(...line.markers);
          close = context.elt('NBBlockClose', context.lineStart + line.basePos + closing.from, context.lineStart + line.basePos + closing.to);
          context.nextLine();
          break;
        }
        addBodyRange(bodyTo, context.lineStart);
        marks.push(...line.markers);
        bodyTo = to;
        addBodyRange(context.lineStart + line.basePos, bodyTo);
      }
      if (ranges.length) {
        const bodyType = opening.name === 'native' ? 'NBJsonBody' : 'NBMarkdownBody';
        const bodyMarks = marks.filter(mark => mark.to <= bodyTo);
        const bodyText = ranges.map(range => context.elt('NBBodyText', range.from, range.to));
        const bodyChildren = [...bodyMarks, ...bodyText].sort((a, b) => a.from - b.from);
        children.push(context.elt(bodyType, bodyFrom, bodyTo, bodyChildren));
      }
      children.push(...marks.filter(mark => mark.to > bodyTo || !ranges.length));
      if (close) children.push(close);
      context.addElement(context.elt('NBBlock', from, to, children));
      return true;
    },
  }],
  parseInline: [{
    name: 'NoteBoardInlineCommand',
    before: 'NoteBoardFormatting',
    parse(context, next, position) {
      if (next !== 92) return -1;
      const firstLetter = context.char(position + 1) | 32;
      if (firstLetter < 97 || firstLetter > 122) return -1;
      const ranges: InlineCommandRanges = { groups: [] };
      const command = readInlineCommand(context.slice(position, context.end), ranges);
      if (!command || ranges.nameTo === undefined) return -1;
      const end = position + command.raw.length;
      const children = [context.elt('NBCommand', position, position + ranges.nameTo)];
      if (ranges.parameters) {
        children.push(group(context, position, ranges.parameters, end, ['NBArguments', 'NBArgumentsOpen', 'NBArgumentsClose'],
          (from, to) => parameters(context, context.slice(from, to), from)));
      }
      for (const boundary of ranges.groups) {
        children.push(group(context, position, boundary, end, ['NBContentGroup', 'NBContentOpen', 'NBContentClose'],
          (from, to) => {
            if (from === to) return [];
            if (command.name === 'native') return [context.elt('NBInlineLiteral', from, to)];
            return boundary.close < 0 ? [] : context.parser.parseInline(context.slice(from, to), from);
          }));
      }
      return context.addElement(context.elt('NBInlineCommand', position, end, children));
    },
  }],
  wrap: parseMixed(node => {
    if (node.name !== 'NBJsonBody' && node.name !== 'NBMarkdownBody') return null;
    return {
      parser: node.name === 'NBJsonBody' ? jsonLanguage.parser : declarativeSourceLanguage.language.parser,
      overlay: child => child.name === 'NBBodyText',
    };
  }),
};

export const declarativeSourceLanguage: LanguageSupport = markdown({
  extensions: [sourceFormattingGrammar, grammar, sourceFencedCode],
});
