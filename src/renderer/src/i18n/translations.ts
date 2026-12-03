import de from './locales/de';
import en from './locales/en';
import es from './locales/es';
import fr from './locales/fr';
import tr from './locales/tr';
import type { LanguageCode, TranslationDictionary } from './types';

export {
  SUPPORTED_LANGUAGES,
  TRANSLATE_TARGET_LANGUAGES,
  type LanguageCode,
  type LanguageOption,
  type TranslationDictionary,
} from './types';

export const TRANSLATIONS: Record<LanguageCode, TranslationDictionary> = {
  tr,
  en,
  de,
  fr,
  es,
};
