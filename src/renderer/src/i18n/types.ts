export type LanguageCode = 'tr' | 'en' | 'de' | 'fr' | 'es' | 'ar' | 'he' | 'fa';

export type ExtendedLocaleCode =
  | LanguageCode
  | 'ja'
  | 'zh-CN'
  | 'zh-TW'
  | 'ko'
  | 'ru'
  | 'uk'
  | 'pl';

export function isRtlLocaleCode(code?: string | null): boolean {
  const primary = (code ?? '').trim().split(/[-_]/)[0]?.toLowerCase() ?? '';
  return primary === 'ar' || primary === 'he' || primary === 'fa' || primary === 'iw';
}

export interface LanguageOption {
  code: LanguageCode;
  nativeName: string;
  flag: string;
}

export type TranslationDictionary = Record<string, string>;

export const SUPPORTED_LANGUAGES: LanguageOption[] = [
  { code: 'tr', nativeName: 'Türkçe', flag: 'TR' },
  { code: 'en', nativeName: 'English', flag: 'EN' },
  { code: 'de', nativeName: 'Deutsch', flag: 'DE' },
  { code: 'fr', nativeName: 'Français', flag: 'FR' },
  { code: 'es', nativeName: 'Español', flag: 'ES' },
  { code: 'ar', nativeName: 'العربية', flag: 'AR' },
  { code: 'he', nativeName: 'עברית', flag: 'HE' },
  { code: 'fa', nativeName: 'فارسی', flag: 'FA' },
];

export const TRANSLATE_TARGET_LANGUAGES: { code: string; name: string }[] = [
  { code: 'tr', name: 'Türkçe' },
  { code: 'en', name: 'English' },
  { code: 'de', name: 'Deutsch' },
  { code: 'fr', name: 'Français' },
  { code: 'es', name: 'Español' },
  { code: 'it', name: 'Italiano' },
  { code: 'pt', name: 'Português' },
  { code: 'ru', name: 'Русский' },
  { code: 'ar', name: 'العربية' },
  { code: 'ja', name: '日本語' },
  { code: 'ko', name: '한국어' },
  { code: 'zh-CN', name: '中文' },
];
