import React from 'react';
import {
  Bot,
  Cpu,
  HardDriveDownload,
  Info,
  Keyboard,
  Palette,
  Power,
  RefreshCw,
  Search,
  Shield,
} from 'lucide-react';
import type { useI18n } from '../../../i18n';

export type TranslateFn = ReturnType<typeof useI18n>['t'];

export type SettingsSection =
  | 'appearance'
  | 'performance'
  | 'privacy'
  | 'sync'
  | 'search'
  | 'ai'
  | 'import'
  | 'startup'
  | 'shortcuts'
  | 'about';

export const VALID_SETTINGS_SECTIONS = new Set<SettingsSection>([
  'appearance',
  'performance',
  'privacy',
  'sync',
  'search',
  'ai',
  'import',
  'startup',
  'shortcuts',
  'about',
]);

export interface SettingsNavItem {
  id: SettingsSection;
  label: string;
  icon: React.ReactNode;
  keywords: string;
}

export interface SearchableSettingEntry {
  id: string;
  section: SettingsSection;
  label: string;
  description: string;
  keywords: string;
}

export function buildSettingsNavItems(t: TranslateFn): SettingsNavItem[] {
  return [
    {
      id: 'appearance',
      label: t('settings.appearance'),
      icon: <Palette className="w-4 h-4" />,
      keywords: [
        t('settings.appearanceDesc'),
        t('settings.theme'),
        t('settings.accentColor'),
        t('settings.languageTitle'),
        t('settings.compactMode'),
        t('settings.highContrast'),
        t('settings.themeSchedule'),
        t('settings.tabBarLayout'),
        t('settings.showBookmarksBar'),
        t('settings.defaultZoom'),
        t('settings.ntpBackdrop'),
        t('ntp.customWallpaper'),
        'theme accent dark light midnight nord paper font zoom',
      ].join(' '),
    },
    {
      id: 'performance',
      label: t('settings.performance'),
      icon: <Cpu className="w-4 h-4" />,
      keywords: [
        t('settings.perfDesc'),
        t('limiter.title'),
        t('settings.activeEcoProfile'),
        t('settings.hibernateAfter'),
        t('perf.throttleBg'),
        t('perf.blockHeavyMedia'),
        t('perf.aggressiveGc'),
        t('settings.hwAccel'),
        t('settings.suspendMedia'),
        'cpu ram memory hibernate eco gpu hardware acceleration',
      ].join(' '),
    },
    {
      id: 'privacy',
      label: t('settings.privacy'),
      icon: <Shield className="w-4 h-4" />,
      keywords: [
        t('settings.privacyDesc'),
        t('tunnel.settingsTitle'),
        t('doh.title'),
        t('settings.shieldProtections'),
        t('settings.userAgent'),
        t('settings.clearDataTitle'),
        t('panic.title'),
        t('filters.title'),
        t('privacy.forgetfulTitle'),
        t('settings.customBlocklist'),
        'tor dpi dns shield ads trackers cookies fingerprint easylist',
      ].join(' '),
    },
    {
      id: 'sync',
      label: t('settings.sync'),
      icon: <RefreshCw className="w-4 h-4" />,
      keywords: [
        t('sync.title'),
        t('sync.desc'),
        t('sync.bundleCardTitle'),
        t('sync.byosCardTitle'),
        'sync e2ee zero-knowledge passphrase recovery aethersync byos bookmarks workspaces',
      ].join(' '),
    },
    {
      id: 'search',
      label: t('settings.search'),
      icon: <Search className="w-4 h-4" />,
      keywords: [
        t('settings.searchDesc'),
        t('settings.defaultSearch'),
        t('settings.customSearch'),
        'duckduckgo google brave startpage kagi wikipedia bang keyword',
      ].join(' '),
    },
    {
      id: 'ai',
      label: t('ai.title'),
      icon: <Bot className="w-4 h-4" />,
      keywords: [
        t('settings.aiSubtitle'),
        t('ai.provider'),
        t('ai.endpoint'),
        t('ai.model'),
        t('ai.apiKey'),
        t('sidebarApps.title'),
        'ollama openai anthropic claude llm chat sidebar whatsapp telegram discord',
      ].join(' '),
    },
    {
      id: 'import',
      label: t('importer.title'),
      icon: <HardDriveDownload className="w-4 h-4" />,
      keywords: [
        t('importer.desc'),
        t('importer.bookmarks'),
        t('importer.history'),
        t('importer.passwordsCsv'),
        'chrome edge firefox bitwarden csv import migrate',
      ].join(' '),
    },
    {
      id: 'startup',
      label: t('settings.startup'),
      icon: <Power className="w-4 h-4" />,
      keywords: [
        t('settings.startupDesc'),
        t('settings.restoreSession'),
        t('settings.newTabPage'),
        t('settings.homepageUrl'),
        t('settings.askDownload'),
        t('settings.downloadDirectory'),
        t('islands.title'),
        t('gestures.title'),
        t('sessions.title'),
        'startup homepage session downloads directory islands gestures',
      ].join(' '),
    },
    {
      id: 'shortcuts',
      label: t('settings.shortcuts'),
      icon: <Keyboard className="w-4 h-4" />,
      keywords: [
        t('settings.shortcutsDesc'),
        t('settings.scCatTabs'),
        t('settings.scCatNav'),
        t('settings.scCatView'),
        t('settings.scCatTools'),
        'keyboard shortcut keybinding ctrl alt shift',
      ].join(' '),
    },
    {
      id: 'about',
      label: t('settings.about'),
      icon: <Info className="w-4 h-4" />,
      keywords: [
        t('updater.sectionDesc'),
        t('updater.cardTitle'),
        t('installer.title'),
        t('updater.releaseNotes') || 'release notes',
        'version update github sha256 windows default browser install',
      ].join(' '),
    },
  ];
}

export function buildSearchableSettings(t: TranslateFn): SearchableSettingEntry[] {
  return [
    { id: 'appearance-language', section: 'appearance', label: t('settings.languageTitle'), description: t('settings.appearanceDesc'), keywords: 'language locale i18n english turkish deutsch francais espanol arabic hebrew persian rtl' },
    { id: 'appearance-theme', section: 'appearance', label: t('settings.theme'), description: t('settings.appearanceDesc'), keywords: 'theme dark light midnight nord rose pine forest paper system' },
    { id: 'appearance-accent', section: 'appearance', label: t('settings.accentColor'), description: t('settings.appearanceDesc'), keywords: 'accent color cobalt indigo emerald rose amber cyan violet teal custom hex' },
    { id: 'appearance-schedule', section: 'appearance', label: t('settings.themeSchedule'), description: t('settings.appearanceDesc'), keywords: 'schedule auto day night sunrise sunset' },
    { id: 'appearance-contrast', section: 'appearance', label: t('settings.highContrast'), description: t('settings.appearanceDesc'), keywords: 'high contrast aaa accessibility' },
    { id: 'appearance-compact', section: 'appearance', label: t('settings.compactMode'), description: t('settings.appearanceDesc'), keywords: 'compact density toolbar height' },
    { id: 'appearance-layout', section: 'appearance', label: t('settings.tabBarLayout'), description: t('settings.appearanceDesc'), keywords: 'tab layout horizontal vertical island aura sidebar' },
    { id: 'appearance-bookmarks-bar', section: 'appearance', label: t('settings.showBookmarksBar'), description: t('settings.appearanceDesc'), keywords: 'bookmarks bar favorites' },
    { id: 'appearance-zoom', section: 'appearance', label: t('settings.defaultZoom'), description: t('settings.appearanceDesc'), keywords: 'zoom scale font size' },
    { id: 'appearance-backdrop', section: 'appearance', label: t('settings.ntpBackdrop'), description: t('ntp.customWallpaper'), keywords: 'new tab backdrop wallpaper aurora ocean emerald dusk minimal' },

    { id: 'perf-limiter', section: 'performance', label: t('limiter.title'), description: t('limiter.subtitle'), keywords: 'cpu ram memory limiter task manager' },
    { id: 'perf-eco', section: 'performance', label: t('settings.activeEcoProfile'), description: t('settings.perfDesc'), keywords: 'eco mode performance balanced ultra-eco gpu battery' },
    { id: 'perf-hibernate', section: 'performance', label: t('settings.hibernateAfter'), description: t('settings.fineGovernance'), keywords: 'hibernate sleep suspend tabs memory' },
    { id: 'perf-throttle', section: 'performance', label: t('perf.throttleBg'), description: t('settings.fineGovernance'), keywords: 'throttle background tabs cpu' },
    { id: 'perf-heavy-media', section: 'performance', label: t('perf.blockHeavyMedia'), description: t('settings.fineGovernance'), keywords: 'block heavy media autoplay video' },
    { id: 'perf-gc', section: 'performance', label: t('perf.aggressiveGc'), description: t('settings.fineGovernance'), keywords: 'garbage collection gc ram cleanup' },
    { id: 'perf-hwaccel', section: 'performance', label: t('settings.hwAccel'), description: t('settings.restartRequired'), keywords: 'hardware acceleration gpu restart' },
    { id: 'perf-suspend-media', section: 'performance', label: t('settings.suspendMedia'), description: t('settings.fineGovernance'), keywords: 'suspend background media' },

    { id: 'privacy-tunnel', section: 'privacy', label: t('tunnel.settingsTitle'), description: t('settings.privacyDesc'), keywords: 'tunnel tor dpi proxy vpn censorship' },
    { id: 'privacy-doh', section: 'privacy', label: t('doh.title'), description: t('settings.privacyDesc'), keywords: 'dns doh cloudflare quad9 encrypted' },
    { id: 'privacy-shield', section: 'privacy', label: t('settings.shieldProtections'), description: t('settings.privacyDesc'), keywords: 'shield ads trackers fingerprint cookies smartscreen strict isolation' },
    { id: 'privacy-filters', section: 'privacy', label: t('filters.title'), description: t('settings.customBlocklist'), keywords: 'easylist ublock filter lists blocklist' },
    { id: 'privacy-ua', section: 'privacy', label: t('settings.userAgent'), description: t('settings.privacyDesc'), keywords: 'user agent spoofing' },
    { id: 'privacy-forgetful', section: 'privacy', label: t('privacy.forgetfulTitle'), description: t('settings.privacyDesc'), keywords: 'forgetful domains auto clear cookies' },
    { id: 'privacy-clear', section: 'privacy', label: t('settings.clearDataTitle'), description: t('panic.title'), keywords: 'clear browsing data history cache cookies panic burn' },

    { id: 'sync-main', section: 'sync', label: t('sync.title'), description: t('sync.desc'), keywords: 'sync e2ee zero-knowledge passphrase recovery' },
    { id: 'sync-bundle', section: 'sync', label: t('sync.bundleCardTitle'), description: t('sync.desc'), keywords: 'export import encrypted bundle backup' },
    { id: 'sync-byos', section: 'sync', label: t('sync.byosCardTitle'), description: t('sync.desc'), keywords: 'byos custom sync server endpoint' },

    { id: 'search-default', section: 'search', label: t('settings.defaultSearch'), description: t('settings.searchDesc'), keywords: 'duckduckgo google brave startpage kagi wikipedia search engine' },
    { id: 'search-custom', section: 'search', label: t('settings.customSearch'), description: t('settings.addSearchEngine'), keywords: 'custom search engine keyword bang shortcut' },

    { id: 'ai-provider', section: 'ai', label: t('ai.provider'), description: t('settings.aiSubtitle'), keywords: 'ai assistant ollama openai anthropic claude llm api key model endpoint' },
    { id: 'ai-sidebar-apps', section: 'ai', label: t('sidebarApps.title'), description: t('settings.aiSubtitle'), keywords: 'sidebar apps whatsapp telegram discord chatgpt docked' },

    { id: 'import-browser', section: 'import', label: t('importer.title'), description: t('importer.desc'), keywords: 'import chrome edge firefox bookmarks history passwords csv bitwarden' },

    { id: 'startup-session', section: 'startup', label: t('settings.restoreSession'), description: t('settings.startupDesc'), keywords: 'restore previous session startup tabs' },
    { id: 'startup-ntp', section: 'startup', label: t('settings.newTabPage'), description: t('settings.homepageUrl'), keywords: 'new tab homepage startup url' },
    { id: 'startup-downloads', section: 'startup', label: t('settings.downloadDirectory'), description: t('settings.askDownload'), keywords: 'downloads folder ask save location' },
    { id: 'startup-islands', section: 'startup', label: t('islands.title'), description: t('settings.startupDesc'), keywords: 'tab islands auto group domains' },
    { id: 'startup-gestures', section: 'startup', label: t('gestures.title'), description: t('settings.startupDesc'), keywords: 'mouse gestures right drag' },
    { id: 'startup-sessions', section: 'startup', label: t('sessions.title'), description: t('settings.startupDesc'), keywords: 'saved sessions snapshots' },

    { id: 'shortcuts-main', section: 'shortcuts', label: t('settings.shortcuts'), description: t('settings.shortcutsDesc'), keywords: 'keyboard shortcuts keybinding ctrl alt shift tabs navigation' },

    { id: 'about-updater', section: 'about', label: t('updater.cardTitle'), description: t('updater.sectionDesc'), keywords: 'version update release notes ed25519 sha256' },
    { id: 'about-installer', section: 'about', label: t('installer.title'), description: t('updater.sectionDesc'), keywords: 'windows default browser install protocol handler' },
  ];
}
