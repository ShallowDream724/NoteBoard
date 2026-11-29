import { StreamLanguage, type StringStream } from '@codemirror/language';

type TokenRule = readonly [RegExp, string];
const commonRules: readonly TokenRule[] = [
  [/^"(?:[^"\\]|\\.)*(?:"|$)/, 'string'],
  [/^(?:<?<?[-.=]+(?:[ox]|>>?)|<?[-.=]{2,}|[ox][-.=]{2,})/i, 'operator'],
  [/^\d+(?:\.\d+)?\b/, 'number'],
  [/^[\p{L}_][\p{L}\p{N}_]*(?:-[\p{L}\p{N}_]+)*/u, 'variableName'],
  [/^[[\]{}(),;:|]/, 'punctuation'],
];

function token(stream: StringStream, rules: readonly TokenRule[]) {
  for (const [pattern, style] of rules) if (stream.match(pattern)) return style;
  stream.next();
  return null;
}

const mermaidRules: readonly TokenRule[] = [
  [/^%%.*/, 'comment'],
  [/^(?:\[[^\]\n]*\]|\|[^|\n]+\|)/, 'string'],
  [/^(?:flowchart|graph|sequenceDiagram|classDiagram|stateDiagram(?:-v2)?|erDiagram|gantt|pie|journey|gitGraph|mindmap|timeline|quadrantChart|xychart-beta|sankey-beta|block-beta|subgraph|direction|participant|actor|classDef|class|style|linkStyle|click|end|alt|opt|loop|par|rect|note|over|activate|deactivate|TB|TD|BT|RL|LR)\b/i, 'keyword'],
  ...commonRules,
];

export const mermaidSourceLanguage = StreamLanguage.define({
  name: 'mermaid',
  token: stream => stream.eatSpace() ? null : token(stream, mermaidRules),
});

const plantUmlRules: readonly TokenRule[] = [
  [/^'.*/, 'comment'],
  [/^(?:@(?:start|end)\w+|![a-z][\w_]*)/i, 'meta'],
  [/^(?:actor|participant|as|boundary|control|entity|database|collections|queue|component|interface|class|enum|package|namespace|object|state|rectangle|node|cloud|folder|note|title|caption|legend|skinparam|autonumber|activate|deactivate|alt|else|opt|loop|group|end|start|stop|if|then|endif|fork|split|while|endwhile)\b/i, 'keyword'],
  ...commonRules,
];

export const plantUmlSourceLanguage = StreamLanguage.define({
  name: 'plantuml',
  startState: () => ({ comment: false }),
  token(stream, state) {
    if (state.comment || stream.match("/'")) {
      state.comment = !stream.match(/^.*?'\//);
      if (state.comment) stream.skipToEnd();
      return 'comment';
    }
    return stream.eatSpace() ? null : token(stream, plantUmlRules);
  },
});
