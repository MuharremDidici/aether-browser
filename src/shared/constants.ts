import type {
  BangDefinition,
  BrowserSettings,
  EcoMode,
  EcoPolicy,
  KeyboardShortcut,
  NtpWidgetConfig,
  ResourceLimiterConfig,
  SearchEngine,
  SidebarApp,
  SupportedLocale,
  TabGroupColor,
  Workspace,
} from './types';
import type { ShieldConfig } from './security-types';

/**
 * Detects the initial UI locale from `navigator.language`, mapping supported
 * prefixes (`tr`, `de`, `fr`, `es`) and defaulting to `'en'` for all others.
 */
export function detectBrowserLanguage(): SupportedLocale {
  const raw =
    typeof navigator !== 'undefined' && typeof navigator.language === 'string'
      ? navigator.language.trim().toLowerCase()
      : '';
  if (raw.startsWith('tr')) return 'tr';
  if (raw.startsWith('de')) return 'de';
  if (raw.startsWith('fr')) return 'fr';
  if (raw.startsWith('es')) return 'es';
  return 'en';
}

export const APP_NAME = 'Aether Browser';
export const APP_VERSION = '3.0.0';
export const INTERNAL_NEW_TAB_URL = 'aether://newtab';
export const INTERNAL_EXTENSIONS_URL = 'aether://extensions';
export const INTERNAL_PROFILES_URL = 'aether://profiles';
export const INTERNAL_PROTOCOL = 'aether:';
export const BOOKMARKS_BAR_FOLDER_ID = 'Bookmarks Bar';

export const DEFAULT_SHIELD_CONFIG: ShieldConfig = {
  enabled: true,
  blockAds: true,
  blockTrackers: true,
  blockCryptominers: true,
  blockMalware: true,
  httpsOnly: true,
  antiFingerprint: true,
  blockThirdPartyCookies: true,
  stripTrackingParams: true,
  blockAnnoyances: true,
  blockCookieBanners: true,
  safeBrowsing: true,
  blockPopups: true,
  dohEnabled: true,
  dohProvider: 'cloudflare',
  dohCustomUrl: '',
  customWhitelist: [],
  customBlocklist: [],
  forgetfulDomains: [],
  disabledFilterLists: [],
  customFilterUrls: [],
  siteOverrides: {},
  smartscreenEnabled: true,
  strictOriginIsolation: false,
  strictTrackingPrevention: false,
};

export const DEFAULT_RESOURCE_LIMITER: ResourceLimiterConfig = {
  cpuLimitEnabled: false,
  cpuLimitPercent: 100,
  ramLimitEnabled: false,
  ramLimitMb: 4096,
  ramHardLimit: false,
  networkLimitEnabled: false,
  networkDownloadKbps: 0,
  networkUploadKbps: 0,
};

export const DEFAULT_SIDEBAR_APPS: SidebarApp[] = [
  { id: 'whatsapp', name: 'WhatsApp', url: 'https://web.whatsapp.com', icon: 'message-circle', enabled: false },
  { id: 'telegram', name: 'Telegram', url: 'https://web.telegram.org', icon: 'send', enabled: false },
  { id: 'discord', name: 'Discord', url: 'https://discord.com/app', icon: 'headphones', enabled: false },
  { id: 'chatgpt', name: 'ChatGPT', url: 'https://chatgpt.com', icon: 'sparkles', enabled: false },
];

export const DEFAULT_NTP_BACKDROP = 'minimal' as const;

export const DEFAULT_NTP_WIDGETS: NtpWidgetConfig = {
  showClock: true,
  showEcoStats: true,
  showShieldStats: true,
  showSpeedDial: true,
  showNotes: false,
  showRecent: false,
  customWallpaperUrl: '',
};

export const ECO_MODE_PRESETS: Record<EcoMode, EcoPolicy> = {
  performance: {
    mode: 'performance',
    hibernateAfterMinutes: 0,
    throttleBackgroundTabs: false,
    backgroundFrameRate: 60,
    blockHeavyMedia: false,
    hardwareAcceleration: true,
    aggressiveGc: false,
    suspendAudiolessBackgroundMedia: false,
    trySuspendDelaySecs: 0,
    memoryTrimEnabled: false,
    memoryUsageTargetLow: false,
  },
  balanced: {
    mode: 'balanced',
    hibernateAfterMinutes: 15,
    throttleBackgroundTabs: true,
    backgroundFrameRate: 15,
    blockHeavyMedia: false,
    hardwareAcceleration: true,
    aggressiveGc: false,
    suspendAudiolessBackgroundMedia: true,
    trySuspendDelaySecs: 30,
    memoryTrimEnabled: true,
    memoryUsageTargetLow: false,
  },
  eco: {
    mode: 'eco',
    hibernateAfterMinutes: 5,
    throttleBackgroundTabs: true,
    backgroundFrameRate: 5,
    blockHeavyMedia: false,
    hardwareAcceleration: true,
    aggressiveGc: true,
    suspendAudiolessBackgroundMedia: true,
    trySuspendDelaySecs: 10,
    memoryTrimEnabled: true,
    memoryUsageTargetLow: true,
  },
  'ultra-eco': {
    mode: 'ultra-eco',
    hibernateAfterMinutes: 2,
    throttleBackgroundTabs: true,
    backgroundFrameRate: 1,
    blockHeavyMedia: true,
    hardwareAcceleration: false,
    aggressiveGc: true,
    suspendAudiolessBackgroundMedia: true,
    trySuspendDelaySecs: 0,
    memoryTrimEnabled: true,
    memoryUsageTargetLow: true,
  },
};

export const DEFAULT_SETTINGS: BrowserSettings = {
  theme: 'dark',
  accentId: 'cobalt',
  customAccentHex: '',
  highContrast: false,
  themeScheduleEnabled: false,
  themeScheduleLightStart: '07:00',
  themeScheduleDarkStart: '20:00',
  themeScheduleLightTheme: 'light',
  themeScheduleDarkTheme: 'dark',
  tabLayout: 'horizontal',
  chromeStyle: 'island',
  framedCanvas: true,
  defaultSearchEngineId: 'duckduckgo',
  homepageUrl: INTERNAL_NEW_TAB_URL,
  newTabPage: 'aether',
  restoreSessionOnStartup: true,
  showBookmarksBar: false,
  compactMode: false,
  defaultZoomFactor: 1.0,
  downloadDirectory: '',
  askWhereToSave: false,
  language: detectBrowserLanguage(),
  customSearchEngines: [],
  userAgentPreset: 'default',
  mouseGesturesEnabled: false,
  autoTabIslands: true,
  aiProvider: 'ollama',
  aiEndpoint: 'http://127.0.0.1:11434',
  aiModel: 'llama3.2',
  aiApiKey: '',
  aiApiKeyConfigured: false,
  sidebarApps: DEFAULT_SIDEBAR_APPS.map((a) => ({ ...a })),
  ntpWidgets: { ...DEFAULT_NTP_WIDGETS },
  resourceLimiter: { ...DEFAULT_RESOURCE_LIMITER },
  eco: { ...ECO_MODE_PRESETS.eco },
  shield: {
    ...DEFAULT_SHIELD_CONFIG,
    customWhitelist: [],
    customBlocklist: [],
    forgetfulDomains: [],
    disabledFilterLists: [],
    customFilterUrls: [],
    siteOverrides: {},
  },
  autoCheckUpdates: true,
  strictUpdateSignature: true,
  vaultAutoLockMinutes: 15,
  shortcutOverrides: {},
  onboardingCompleted: false,
  micaBackdrop: false,
  extensionsEnabled: true,
};

export const DEFAULT_WORKSPACES: Workspace[] = [
  {
    id: 'ws-default',
    name: 'Personal',
    icon: 'globe',
    color: 'indigo',
    partition: 'persist:personal',
    isPrivate: false,
  },
  {
    id: 'ws-work',
    name: 'Work',
    icon: 'briefcase',
    color: 'emerald',
    partition: 'persist:work',
    isPrivate: false,
  },
  {
    id: 'ws-research',
    name: 'Research',
    icon: 'book-open',
    color: 'amber',
    partition: 'persist:research',
    isPrivate: false,
  },
  {
    id: 'ws-private',
    name: 'Private',
    icon: 'shield',
    color: 'violet',
    partition: 'private:ephemeral',
    isPrivate: true,
  },
];

export const SEARCH_ENGINES: SearchEngine[] = [
  {
    id: 'duckduckgo',
    name: 'DuckDuckGo',
    keyword: 'ddg',
    searchUrl: 'https://duckduckgo.com/?q={query}',
  },
  {
    id: 'google',
    name: 'Google',
    keyword: 'g',
    searchUrl: 'https://www.google.com/search?q={query}',
  },
  {
    id: 'brave',
    name: 'Brave Search',
    keyword: 'b',
    searchUrl: 'https://search.brave.com/search?q={query}',
  },
  {
    id: 'startpage',
    name: 'Startpage',
    keyword: 'sp',
    searchUrl: 'https://www.startpage.com/do/search?q={query}',
  },
  {
    id: 'kagi',
    name: 'Kagi',
    keyword: 'k',
    searchUrl: 'https://kagi.com/search?q={query}',
  },
  {
    id: 'wikipedia',
    name: 'Wikipedia',
    keyword: 'w',
    searchUrl: 'https://en.wikipedia.org/wiki/Special:Search?search={query}',
  },
];

export const BANG_DEFINITIONS: BangDefinition[] = [
  { bang: '!g', name: 'Google', urlTemplate: 'https://www.google.com/search?q={query}' },
  { bang: '!ddg', name: 'DuckDuckGo', urlTemplate: 'https://duckduckgo.com/?q={query}' },
  { bang: '!gh', name: 'GitHub', urlTemplate: 'https://github.com/search?q={query}' },
  { bang: '!yt', name: 'YouTube', urlTemplate: 'https://www.youtube.com/results?search_query={query}' },
  { bang: '!w', name: 'Wikipedia', urlTemplate: 'https://en.wikipedia.org/wiki/Special:Search?search={query}' },
  { bang: '!mdn', name: 'MDN Web Docs', urlTemplate: 'https://developer.mozilla.org/en-US/search?q={query}' },
  { bang: '!npm', name: 'npm', urlTemplate: 'https://www.npmjs.com/search?q={query}' },
  { bang: '!so', name: 'Stack Overflow', urlTemplate: 'https://stackoverflow.com/search?q={query}' },
  { bang: '!r', name: 'Reddit', urlTemplate: 'https://www.reddit.com/search/?q={query}' },
  { bang: '!a', name: 'Amazon', urlTemplate: 'https://www.amazon.com/s?k={query}' },
];

export const TAB_GROUP_COLORS: Record<
  TabGroupColor,
  { hex: string; label: string; labelKey: string }
> = {
  indigo: { hex: '#6366f1', label: 'Indigo', labelKey: 'groups.colorIndigo' },
  emerald: { hex: '#10b981', label: 'Emerald', labelKey: 'groups.colorEmerald' },
  amber: { hex: '#f59e0b', label: 'Amber', labelKey: 'groups.colorAmber' },
  rose: { hex: '#f43f5e', label: 'Rose', labelKey: 'groups.colorRose' },
  cyan: { hex: '#06b6d4', label: 'Cyan', labelKey: 'groups.colorCyan' },
  violet: { hex: '#8b5cf6', label: 'Violet', labelKey: 'groups.colorViolet' },
  orange: { hex: '#f97316', label: 'Orange', labelKey: 'groups.colorOrange' },
  slate: { hex: '#64748b', label: 'Slate', labelKey: 'groups.colorSlate' },
};

export const KEYBOARD_SHORTCUTS: KeyboardShortcut[] = [
  { id: 'tab.new', label: 'New Tab', accelerator: 'Ctrl+T', category: 'tabs' },
  { id: 'tab.close', label: 'Close Tab', accelerator: 'Ctrl+W', category: 'tabs' },
  { id: 'tab.reopen', label: 'Reopen Closed Tab', accelerator: 'Ctrl+Shift+T', category: 'tabs' },
  { id: 'tab.next', label: 'Next Tab', accelerator: 'Ctrl+Tab', category: 'tabs' },
  { id: 'tab.prev', label: 'Previous Tab', accelerator: 'Ctrl+Shift+Tab', category: 'tabs' },
  { id: 'tab.search', label: 'Search Open Tabs', accelerator: 'Ctrl+Shift+A', category: 'tabs' },
  { id: 'tab.hibernateAll', label: 'Hibernate Inactive Tabs', accelerator: 'Ctrl+Shift+E', category: 'tabs' },
  { id: 'tab.visual-switcher', label: 'Visual Tab Switcher', accelerator: 'Ctrl+Shift+Y', category: 'tabs' },
  { id: 'tab.mute', label: 'Mute / Unmute Tab', accelerator: 'Ctrl+M', category: 'tabs' },
  { id: 'nav.focusOmnibox', label: 'Focus Address Bar', accelerator: 'Ctrl+L', category: 'navigation' },
  { id: 'nav.focusSearch', label: 'Focus Web Search', accelerator: 'Ctrl+E', category: 'navigation' },
  { id: 'nav.reload', label: 'Reload Page', accelerator: 'Ctrl+R', category: 'navigation' },
  { id: 'nav.hardReload', label: 'Hard Reload (Bypass Cache)', accelerator: 'Ctrl+Shift+R', category: 'navigation' },
  { id: 'nav.back', label: 'Go Back', accelerator: 'Alt+Left', category: 'navigation' },
  { id: 'nav.forward', label: 'Go Forward', accelerator: 'Alt+Right', category: 'navigation' },
  { id: 'nav.home', label: 'Go Home', accelerator: 'Alt+Home', category: 'navigation' },
  { id: 'nav.copy-clean-url', label: 'Copy Clean URL', accelerator: 'Ctrl+Shift+C', category: 'navigation' },
  { id: 'view.commandPalette', label: 'Open Command Palette', accelerator: 'Ctrl+K', category: 'view' },
  { id: 'view.splitView', label: 'Toggle Split View', accelerator: 'Ctrl+\\', category: 'view' },
  { id: 'view.sidebar', label: 'Toggle Sidebar', accelerator: 'Ctrl+B', category: 'view' },
  { id: 'view.bookmarksBar', label: 'Toggle Bookmarks Bar', accelerator: 'Ctrl+Shift+B', category: 'view' },
  { id: 'view.verticalTabs', label: 'Toggle Vertical Tabs', accelerator: 'Alt+Shift+V', category: 'view' },
  { id: 'view.readerMode', label: 'Toggle Reader Mode', accelerator: 'Ctrl+Alt+R', category: 'view' },
  { id: 'ui.toggle-zen-mode', label: 'Toggle Zen Mode', accelerator: 'Alt+Z', category: 'view' },
  { id: 'view.zoomIn', label: 'Zoom In', accelerator: 'Ctrl+=', category: 'view' },
  { id: 'view.zoomOut', label: 'Zoom Out', accelerator: 'Ctrl+-', category: 'view' },
  { id: 'view.zoomReset', label: 'Reset Zoom', accelerator: 'Ctrl+0', category: 'view' },
  { id: 'window.new', label: 'New Window', accelerator: 'Ctrl+N', category: 'view' },
  { id: 'window.fullscreen', label: 'Toggle Fullscreen', accelerator: 'F11', category: 'view' },
  { id: 'app.settings', label: 'Open Settings', accelerator: 'Ctrl+,', category: 'tools' },
  { id: 'tools.findInPage', label: 'Find in Page', accelerator: 'Ctrl+F', category: 'tools' },
  { id: 'tools.findNext', label: 'Find Next Match', accelerator: 'Ctrl+G', category: 'tools' },
  { id: 'tools.findPrev', label: 'Find Previous Match', accelerator: 'Ctrl+Shift+G', category: 'tools' },
  { id: 'tools.devTools', label: 'Toggle DevTools', accelerator: 'F12', category: 'tools' },
  { id: 'tools.downloads', label: 'Open Downloads', accelerator: 'Ctrl+J', category: 'tools' },
  { id: 'tools.history', label: 'Open History', accelerator: 'Ctrl+H', category: 'tools' },
  { id: 'tools.bookmarks', label: 'Open Bookmarks', accelerator: 'Ctrl+Shift+O', category: 'tools' },
  { id: 'tools.bookmark', label: 'Bookmark Current Page', accelerator: 'Ctrl+D', category: 'tools' },
  { id: 'tools.print', label: 'Print Page', accelerator: 'Ctrl+P', category: 'tools' },
  { id: 'tools.screenshot', label: 'Capture Screenshot', accelerator: 'Ctrl+Shift+S', category: 'tools' },
  { id: 'tools.viewSource', label: 'View Page Source', accelerator: 'Ctrl+U', category: 'tools' },
  { id: 'privacy.privateTab', label: 'New Private Tab', accelerator: 'Ctrl+Shift+N', category: 'privacy' },
  { id: 'privacy.shieldPanel', label: 'Open Security Shield', accelerator: 'Ctrl+Shift+U', category: 'privacy' },
  { id: 'privacy.clear-data', label: 'Clear Browsing Data', accelerator: 'Ctrl+Shift+Delete', category: 'privacy' },
];

export const DANGEROUS_DOWNLOAD_EXTENSIONS = new Set<string>([
  '.exe',
  '.msi',
  '.bat',
  '.cmd',
  '.ps1',
  '.vbs',
  '.vbe',
  '.js',
  '.jse',
  '.wsf',
  '.wsh',
  '.scr',
  '.pif',
  '.com',
  '.cpl',
  '.hta',
  '.jar',
  '.reg',
  '.dll',
  '.sys',
  '.iso',
  '.img',
  '.lnk',
  '.sh',
  '.appimage',
  '.dmg',
]);

export const MIN_ZOOM_FACTOR = 0.25;
export const MAX_ZOOM_FACTOR = 3.0;

export const TOR_EXIT_COUNTRIES: ReadonlyArray<{ code: string; label: string }> = [
  { code: 'CA', label: 'Canada (CA)' },
  { code: 'CH', label: 'Switzerland (CH)' },
  { code: 'FI', label: 'Finland (FI)' },
  { code: 'NO', label: 'Norway (NO)' },
  { code: 'SE', label: 'Sweden (SE)' },
  { code: 'RO', label: 'Romania (RO)' },
  { code: 'DE', label: 'Germany (DE)' },
  { code: 'NL', label: 'Netherlands (NL)' },
  { code: 'GB', label: 'United Kingdom (GB)' },
  { code: 'US', label: 'United States (US)' },
  { code: 'JP', label: 'Japan (JP)' },
  { code: 'SG', label: 'Singapore (SG)' },
  { code: 'BR', label: 'Brazil (BR)' },
];
