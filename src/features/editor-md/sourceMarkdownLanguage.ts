import { markdown } from '@codemirror/lang-markdown';
import { sourceFencedCode } from './sourceFencedCode';
import { sourceFormattingGrammar } from './sourceFormattingGrammar';

export const markdownSourceLanguage = markdown({ extensions: [sourceFormattingGrammar, sourceFencedCode] });
