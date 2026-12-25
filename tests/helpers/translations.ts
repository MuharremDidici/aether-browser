import ar from '../../src/renderer/src/i18n/locales/ar';
import de from '../../src/renderer/src/i18n/locales/de';
import en from '../../src/renderer/src/i18n/locales/en';
import es from '../../src/renderer/src/i18n/locales/es';
import fa from '../../src/renderer/src/i18n/locales/fa';
import fr from '../../src/renderer/src/i18n/locales/fr';
import he from '../../src/renderer/src/i18n/locales/he';
import tr from '../../src/renderer/src/i18n/locales/tr';
import type { LanguageCode, TranslationDictionary } from '../../src/renderer/src/i18n/types';

export {
  SUPPORTED_LANGUAGES,
  TRANSLATE_TARGET_LANGUAGES,
  isRtlLocaleCode,
  type LanguageCode,
  type LanguageOption,
  type TranslationDictionary,
} from '../../src/renderer/src/i18n/types';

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
