import React from 'react';
import {
  Bot,
  Cpu,
  HardDriveDownload,
  Info,
  Keyboard,
  Layers,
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
  | 'tabs'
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
  'tabs',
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
        t('sidebarApps.title'),
        t('sidebarApps.desc'),
        t('settings.kwAppearance'),
        'sidebar apps whatsapp telegram discord',
      ].join(' '),
    },
    {
      id: 'tabs',
      label: t('settings.tabsNavigation'),
      icon: <Layers className="w-4 h-4" />,
      keywords: [
        t('settings.tabsNavigationDesc'),
        t('islands.title'),
        t('islands.autoGroup'),
        t('islands.autoGroupDesc'),
        t('gestures.title'),
        t('gestures.enable'),
        t('gestures.hint'),
        'tabs navigation islands auto-group mouse gestures',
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
        t('perf.reduceMotion'),
        t('settings.kwPerformance'),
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
        'ollama openai anthropic claude llm chat',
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
        t('sessions.title'),
        'startup homepage session downloads directory',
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
    { id: 'appearance-language', section: 'appearance', label: t('settings.languageTitle'), description: t('settings.appearanceDesc'), keywords: `${t('settings.kwAppearance')} language locale i18n rtl` },
    { id: 'appearance-theme', section: 'appearance', label: t('settings.theme'), description: t('settings.appearanceDesc'), keywords: `${t('settings.kwAppearance')} dark light midnight nord rose pine forest paper system` },
    { id: 'appearance-accent', section: 'appearance', label: t('settings.accentColor'), description: t('settings.appearanceDesc'), keywords: `${t('settings.kwAppearance')} hex cobalt indigo emerald rose amber cyan violet teal` },
    { id: 'appearance-schedule', section: 'appearance', label: t('settings.themeSchedule'), description: t('settings.appearanceDesc'), keywords: `${t('settings.kwAppearance')} ${t('settings.themeSchedule')}` },
    { id: 'appearance-contrast', section: 'appearance', label: t('settings.highContrast'), description: t('settings.appearanceDesc'), keywords: `${t('settings.kwAppearance')} ${t('settings.highContrast')} aaa` },
    { id: 'appearance-compact', section: 'appearance', label: t('settings.compactMode'), description: t('settings.appearanceDesc'), keywords: `${t('settings.kwAppearance')} ${t('settings.compactMode')}` },
    { id: 'appearance-layout', section: 'appearance', label: t('settings.tabBarLayout'), description: t('settings.appearanceDesc'), keywords: `${t('settings.kwAppearance')} horizontal vertical island aura sidebar` },
    { id: 'appearance-bookmarks-bar', section: 'appearance', label: t('settings.showBookmarksBar'), description: t('settings.appearanceDesc'), keywords: `${t('settings.kwAppearance')} ${t('settings.showBookmarksBar')}` },
    { id: 'appearance-zoom', section: 'appearance', label: t('settings.defaultZoom'), description: t('settings.appearanceDesc'), keywords: `${t('settings.kwAppearance')} ${t('settings.defaultZoom')}` },
    { id: 'appearance-backdrop', section: 'appearance', label: t('settings.ntpBackdrop'), description: t('ntp.customWallpaper'), keywords: `${t('settings.kwAppearance')} ${t('ntp.customWallpaper')} aurora ocean emerald dusk minimal` },
    { id: 'appearance-sidebar-apps', section: 'appearance', label: t('sidebarApps.title'), description: t('sidebarApps.desc'), keywords: `${t('settings.kwAppearance')} ${t('sidebarApps.title')} whatsapp telegram discord chatgpt sidebar` },

    { id: 'tabs-islands', section: 'tabs', label: t('islands.title'), description: t('islands.autoGroupDesc'), keywords: `${t('settings.tabsNavigation')} ${t('islands.title')} ${t('islands.autoGroup')}` },
    { id: 'tabs-gestures', section: 'tabs', label: t('gestures.title'), description: t('gestures.hint'), keywords: `${t('settings.tabsNavigation')} ${t('gestures.title')} ${t('gestures.enable')}` },

    { id: 'perf-limiter', section: 'performance', label: t('limiter.title'), description: t('limiter.subtitle'), keywords: `${t('settings.kwPerformance')} ${t('limiter.title')}` },
    { id: 'perf-eco', section: 'performance', label: t('settings.activeEcoProfile'), description: t('settings.perfDesc'), keywords: `${t('settings.kwPerformance')} performance balanced ultra-eco` },
    { id: 'perf-hibernate', section: 'performance', label: t('settings.hibernateAfter'), description: t('settings.fineGovernance'), keywords: `${t('settings.kwPerformance')} ${t('settings.hibernateAfter')}` },
    { id: 'perf-throttle', section: 'performance', label: t('perf.throttleBg'), description: t('settings.fineGovernance'), keywords: `${t('settings.kwPerformance')} ${t('perf.throttleBg')}` },
    { id: 'perf-heavy-media', section: 'performance', label: t('perf.blockHeavyMedia'), description: t('settings.fineGovernance'), keywords: `${t('settings.kwPerformance')} ${t('perf.blockHeavyMedia')}` },
    { id: 'perf-gc', section: 'performance', label: t('perf.aggressiveGc'), description: t('settings.fineGovernance'), keywords: `${t('settings.kwPerformance')} ${t('perf.aggressiveGc')}` },
    { id: 'perf-hwaccel', section: 'performance', label: t('settings.hwAccel'), description: t('settings.restartRequired'), keywords: `${t('settings.kwPerformance')} ${t('settings.hwAccel')}` },
    { id: 'perf-suspend-media', section: 'performance', label: t('settings.suspendMedia'), description: t('settings.fineGovernance'), keywords: `${t('settings.kwPerformance')} ${t('settings.suspendMedia')}` },
    { id: 'perf-reduce-motion', section: 'performance', label: t('perf.reduceMotion'), description: t('perf.reduceMotionDesc'), keywords: `${t('settings.kwPerformance')} ${t('perf.reduceMotion')}` },
    { id: 'perf-suspend-delay', section: 'performance', label: t('perf.trySuspendDelay'), description: t('settings.fineGovernance'), keywords: `${t('settings.kwPerformance')} ${t('perf.trySuspendDelay')}` },
    { id: 'perf-memory-trim', section: 'performance', label: t('perf.memoryTrimEnabled'), description: t('settings.fineGovernance'), keywords: `${t('settings.kwPerformance')} ${t('perf.memoryTrimEnabled')}` },
    { id: 'perf-memory-target-low', section: 'performance', label: t('perf.memoryUsageTargetLow'), description: t('settings.fineGovernance'), keywords: `${t('settings.kwPerformance')} ${t('perf.memoryUsageTargetLow')}` },

    { id: 'privacy-tunnel', section: 'privacy', label: t('tunnel.settingsTitle'), description: t('settings.privacyDesc'), keywords: `${t('tunnel.settingsTitle')} tor dpi proxy vpn` },
    { id: 'privacy-doh', section: 'privacy', label: t('doh.title'), description: t('settings.privacyDesc'), keywords: `${t('doh.title')} dns doh cloudflare quad9` },
    { id: 'privacy-shield', section: 'privacy', label: t('settings.shieldProtections'), description: t('settings.privacyDesc'), keywords: `${t('settings.shieldProtections')} ads trackers fingerprint cookies smartscreen` },
    { id: 'privacy-filters', section: 'privacy', label: t('filters.title'), description: t('settings.customBlocklist'), keywords: `${t('filters.title')} easylist ublock` },
    { id: 'privacy-whitelist', section: 'privacy', label: t('settings.whitelistTitle'), description: t('settings.whitelistDesc'), keywords: `${t('settings.whitelistTitle')} ${t('settings.whitelistDesc')} allowlist whitelist` },
    { id: 'privacy-ua', section: 'privacy', label: t('settings.userAgent'), description: t('settings.privacyDesc'), keywords: `${t('settings.userAgent')} spoofing` },
    { id: 'privacy-forgetful', section: 'privacy', label: t('privacy.forgetfulTitle'), description: t('settings.privacyDesc'), keywords: `${t('privacy.forgetfulTitle')} cookies` },
    { id: 'privacy-clear', section: 'privacy', label: t('settings.clearDataTitle'), description: t('panic.title'), keywords: `${t('settings.clearDataTitle')} ${t('panic.title')} history cache cookies` },

    { id: 'sync-main', section: 'sync', label: t('sync.title'), description: t('sync.desc'), keywords: `${t('sync.title')} ${t('sync.desc')} e2ee zero-knowledge` },
    { id: 'sync-bundle', section: 'sync', label: t('sync.bundleCardTitle'), description: t('sync.desc'), keywords: `${t('sync.bundleCardTitle')} backup export import` },
    { id: 'sync-byos', section: 'sync', label: t('sync.byosCardTitle'), description: t('sync.desc'), keywords: `${t('sync.byosCardTitle')} byos endpoint` },

    { id: 'search-default', section: 'search', label: t('settings.defaultSearch'), description: t('settings.searchDesc'), keywords: `${t('settings.defaultSearch')} duckduckgo google brave startpage kagi wikipedia` },
    { id: 'search-custom', section: 'search', label: t('settings.customSearch'), description: t('settings.addSearchEngine'), keywords: `${t('settings.customSearch')} bang keyword` },

    { id: 'ai-provider', section: 'ai', label: t('ai.provider'), description: t('settings.aiSubtitle'), keywords: `${t('ai.title')} ${t('ai.provider')} ollama openai anthropic claude llm` },

    { id: 'import-browser', section: 'import', label: t('importer.title'), description: t('importer.desc'), keywords: `${t('importer.title')} chrome edge firefox bitwarden csv` },

    { id: 'startup-session', section: 'startup', label: t('settings.restoreSession'), description: t('settings.startupDesc'), keywords: `${t('settings.restoreSession')} ${t('settings.startup')}` },
    { id: 'startup-ntp', section: 'startup', label: t('settings.newTabPage'), description: t('settings.homepageUrl'), keywords: `${t('settings.newTabPage')} ${t('settings.homepageUrl')}` },
    { id: 'startup-downloads', section: 'startup', label: t('settings.downloadDirectory'), description: t('settings.askDownload'), keywords: `${t('settings.downloadDirectory')} ${t('settings.askDownload')}` },
    { id: 'startup-sessions', section: 'startup', label: t('sessions.title'), description: t('settings.startupDesc'), keywords: `${t('sessions.title')}` },

    { id: 'shortcuts-main', section: 'shortcuts', label: t('settings.shortcuts'), description: t('settings.shortcutsDesc'), keywords: `${t('settings.shortcuts')} ${t('settings.shortcutsDesc')} ctrl alt shift` },

    { id: 'about-updater', section: 'about', label: t('updater.cardTitle'), description: t('updater.sectionDesc'), keywords: `${t('updater.cardTitle')} ${t('updater.sectionDesc')} ed25519 sha256` },
    { id: 'about-installer', section: 'about', label: t('installer.title'), description: t('updater.sectionDesc'), keywords: `${t('installer.title')} windows` },
  ];
}
