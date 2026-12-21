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

export interface TranslateLanguageOption {
  code: string;
  name: string;
  nativeName: string;
  englishName: string;
  rtl?: boolean;
}

export const TRANSLATE_TARGET_LANGUAGES: TranslateLanguageOption[] = [
  { code: 'en', name: 'English', nativeName: 'English', englishName: 'English' },
  { code: 'tr', name: 'Türkçe', nativeName: 'Türkçe', englishName: 'Turkish' },
  { code: 'de', name: 'Deutsch', nativeName: 'Deutsch', englishName: 'German' },
  { code: 'fr', name: 'Français', nativeName: 'Français', englishName: 'French' },
  { code: 'es', name: 'Español', nativeName: 'Español', englishName: 'Spanish' },
  { code: 'ar', name: 'العربية', nativeName: 'العربية', englishName: 'Arabic', rtl: true },
  { code: 'he', name: 'עברית', nativeName: 'עברית', englishName: 'Hebrew', rtl: true },
  { code: 'fa', name: 'فارسی', nativeName: 'فارسی', englishName: 'Persian', rtl: true },
  { code: 'it', name: 'Italiano', nativeName: 'Italiano', englishName: 'Italian' },
  { code: 'pt', name: 'Português', nativeName: 'Português', englishName: 'Portuguese' },
  { code: 'ru', name: 'Русский', nativeName: 'Русский', englishName: 'Russian' },
  { code: 'uk', name: 'Українська', nativeName: 'Українська', englishName: 'Ukrainian' },
  { code: 'pl', name: 'Polski', nativeName: 'Polski', englishName: 'Polish' },
  { code: 'nl', name: 'Nederlands', nativeName: 'Nederlands', englishName: 'Dutch' },
  { code: 'ja', name: '日本語', nativeName: '日本語', englishName: 'Japanese' },
  { code: 'ko', name: '한국어', nativeName: '한국어', englishName: 'Korean' },
  { code: 'zh-CN', name: '中文 (简体)', nativeName: '中文 (简体)', englishName: 'Chinese Simplified' },
  { code: 'zh-TW', name: '中文 (繁體)', nativeName: '中文 (繁體)', englishName: 'Chinese Traditional' },
  { code: 'hi', name: 'हिन्दी', nativeName: 'हिन्दी', englishName: 'Hindi' },
  { code: 'bn', name: 'বাংলা', nativeName: 'বাংলা', englishName: 'Bengali' },
  { code: 'ur', name: 'اردو', nativeName: 'اردو', englishName: 'Urdu', rtl: true },
  { code: 'id', name: 'Bahasa Indonesia', nativeName: 'Bahasa Indonesia', englishName: 'Indonesian' },
  { code: 'ms', name: 'Bahasa Melayu', nativeName: 'Bahasa Melayu', englishName: 'Malay' },
  { code: 'vi', name: 'Tiếng Việt', nativeName: 'Tiếng Việt', englishName: 'Vietnamese' },
  { code: 'th', name: 'ไทย', nativeName: 'ไทย', englishName: 'Thai' },
  { code: 'sv', name: 'Svenska', nativeName: 'Svenska', englishName: 'Swedish' },
  { code: 'da', name: 'Dansk', nativeName: 'Dansk', englishName: 'Danish' },
  { code: 'no', name: 'Norsk', nativeName: 'Norsk', englishName: 'Norwegian' },
  { code: 'fi', name: 'Suomi', nativeName: 'Suomi', englishName: 'Finnish' },
  { code: 'cs', name: 'Čeština', nativeName: 'Čeština', englishName: 'Czech' },
  { code: 'sk', name: 'Slovenčina', nativeName: 'Slovenčina', englishName: 'Slovak' },
  { code: 'hu', name: 'Magyar', nativeName: 'Magyar', englishName: 'Hungarian' },
  { code: 'ro', name: 'Română', nativeName: 'Română', englishName: 'Romanian' },
  { code: 'bg', name: 'Български', nativeName: 'Български', englishName: 'Bulgarian' },
  { code: 'el', name: 'Ελληνικά', nativeName: 'Ελληνικά', englishName: 'Greek' },
  { code: 'hr', name: 'Hrvatski', nativeName: 'Hrvatski', englishName: 'Croatian' },
  { code: 'sr', name: 'Српски', nativeName: 'Српски', englishName: 'Serbian' },
  { code: 'sl', name: 'Slovenščina', nativeName: 'Slovenščina', englishName: 'Slovenian' },
  { code: 'ca', name: 'Català', nativeName: 'Català', englishName: 'Catalan' },
  { code: 'az', name: 'Azərbaycanca', nativeName: 'Azərbaycanca', englishName: 'Azerbaijani' },
  { code: 'ka', name: 'ქართული', nativeName: 'ქართული', englishName: 'Georgian' },
  { code: 'sw', name: 'Kiswahili', nativeName: 'Kiswahili', englishName: 'Swahili' },
];
