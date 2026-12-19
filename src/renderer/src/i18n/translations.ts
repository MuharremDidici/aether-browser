import ar from './locales/ar';
import de from './locales/de';
import en from './locales/en';
import es from './locales/es';
import fa from './locales/fa';
import fr from './locales/fr';
import he from './locales/he';
import tr from './locales/tr';
import type { LanguageCode, TranslationDictionary } from './types';

export {
  SUPPORTED_LANGUAGES,
  TRANSLATE_TARGET_LANGUAGES,
  isRtlLocaleCode,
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
  ar,
  he,
  fa,
};
