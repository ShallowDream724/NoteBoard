import { declarativeSourceLanguage } from './sourceDeclarativeGrammar';
import { declarativeBracketMatching } from './sourceDeclarativeMatching';
import { declarativeSourceTheme } from './sourceDeclarativeTheme';
import { declarativePlainBracketExtension } from './sourcePlainBracket';
import { sourceTypingAssist } from './sourceTypingAssist';

export const declarativeSourceExtensions = [
  declarativeSourceLanguage,
  declarativeBracketMatching,
  declarativeSourceTheme,
  declarativePlainBracketExtension,
  sourceTypingAssist,
];
