import {
  FEATURE_CAPABILITIES_BY_PRESET,
  type BangDefinition,
  type BrowserSettings,
  type EcoMode,
  type EcoPolicy,
  type FeatureCapabilities,
  type KeyboardShortcut,
  type NtpWidgetConfig,
  type PersonaPreset,
  type ResourceLimiterConfig,
  type SearchEngine,
  type SidebarApp,
  type SpaceRouteBehavior,
  type SpaceRouteMatchType,
  type SpaceRoutingRule,
  type StudioPaletteConfig,
  type SupportedLocale,
  type TabGroupColor,
  type Workspace,
  type WorkspaceRouteMode,
} from './types';
import type { ShieldConfig, TunnelConfig } from './security-types';

export { FEATURE_CAPABILITIES_BY_PRESET };

/**
 * Detects the initial UI locale from `navigator.language`, mapping supported
 * prefixes (`tr`, `de`, `fr`, `es`, `ar`, `he`/`iw`, `fa`) and defaulting to `'en'` for all others.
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
  if (raw.startsWith('ar')) return 'ar';
  if (raw.startsWith('he') || raw.startsWith('iw')) return 'he';
  if (raw.startsWith('fa')) return 'fa';
  return 'en';
}

export const APP_NAME = 'Aether Browser';
export const APP_VERSION = '4.7.0';
export const INTERNAL_NEW_TAB_URL = 'aether://newtab';
export const INTERNAL_EXTENSIONS_URL = 'aether://extensions';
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

export const DEFAULT_TUNNEL_CONFIG: TunnelConfig = {
  mode: 'off',
  autoConnectOnStart: false,
  dpiSplitSni: true,
  dpiChunkSize: 2,
  blockLanInTor: true,
  torExitCountry: '',
  customProxyUrl: '',
  torBridges: [],
  torEphemeralPrivate: true,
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
    hardwareAcceleration: true,
    aggressiveGc: true,
    suspendAudiolessBackgroundMedia: true,
    trySuspendDelaySecs: 5,
    memoryTrimEnabled: true,
    memoryUsageTargetLow: true,
    reduceMotion: true,
  },
};

export const DEFAULT_STUDIO_PALETTE: StudioPaletteConfig = {
  customOklch: false,
  hue: 260,
  chroma: 0.14,
  luminance: 0.58,
  microGrain: false,
  grainIntensity: 35,
  wcagLevel: 'AA',
};

export const DEFAULT_FEATURE_CAPABILITIES: FeatureCapabilities = {
  ...FEATURE_CAPABILITIES_BY_PRESET.minimal,
};

export interface PersonaPresetMeta {
  id: PersonaPreset;
  labelKey: string;
  descKey: string;
  capabilities: FeatureCapabilities;
}

export const PERSONA_PRESETS: ReadonlyArray<PersonaPresetMeta> = [
  {
    id: 'minimal',
    labelKey: 'persona.minimal',
    descKey: 'persona.minimalDesc',
    capabilities: FEATURE_CAPABILITIES_BY_PRESET.minimal,
  },
  {
    id: 'spatial',
    labelKey: 'persona.spatial',
    descKey: 'persona.spatialDesc',
    capabilities: FEATURE_CAPABILITIES_BY_PRESET.spatial,
  },
  {
    id: 'privacy',
    labelKey: 'persona.privacy',
    descKey: 'persona.privacyDesc',
    capabilities: FEATURE_CAPABILITIES_BY_PRESET.privacy,
  },
  {
    id: 'gamer',
    labelKey: 'persona.gamer',
    descKey: 'persona.gamerDesc',
    capabilities: FEATURE_CAPABILITIES_BY_PRESET.gamer,
  },
  {
    id: 'ai-studio',
    labelKey: 'persona.aiStudio',
    descKey: 'persona.aiStudioDesc',
    capabilities: FEATURE_CAPABILITIES_BY_PRESET['ai-studio'],
  },
];

export function normalizePersonaPreset(raw?: string | null): PersonaPreset {
  switch ((raw ?? '').trim().toLowerCase()) {
    case 'spatial':
    case 'productivity':
      return 'spatial';
    case 'privacy':
    case 'freedom':
      return 'privacy';
    case 'gamer':
    case 'gaming':
    case 'performance':
      return 'gamer';
    case 'ai-studio':
    case 'research':
    case 'studio':
    case 'ai':
      return 'ai-studio';
    case 'custom':
      return 'custom';
    case 'minimal':
    default:
      return 'minimal';
  }
}

export function normalizeWorkspaceRouteMode(raw?: string | null): WorkspaceRouteMode {
  switch ((raw ?? '').trim().toLowerCase()) {
    case 'doh3-only':
    case 'doh3':
    case 'doh':
      return 'doh3-only';
    case 'dpi-ech-bypass':
    case 'fast-dpi':
    case 'dpi':
      return 'dpi-ech-bypass';
    case 'tor':
      return 'tor';
    case 'wireguard':
    case 'wire-guard':
    case 'wg':
      return 'wire-guard';
    case 'custom-proxy':
    case 'proxy':
      return 'custom-proxy';
    case 'direct':
    case 'off':
    default:
      return 'direct';
  }
}

export function isDefaultOAuthBypassUrl(rawUrl: string): boolean {
  try {
    const u = new URL(rawUrl.trim());
    const host = u.hostname.toLowerCase();
    if (
      host === 'accounts.google.com' ||
      host === 'login.microsoftonline.com' ||
      host === 'okta.com' ||
      host.endsWith('.okta.com') ||
      host === 'auth0.com' ||
      host.endsWith('.auth0.com') ||
      (host === 'github.com' && u.pathname.toLowerCase().startsWith('/login/oauth'))
    ) {
      return true;
    }
    const q = u.search.toLowerCase();
    const f = u.hash.toLowerCase();
    return (
      q.includes('redirect_uri=') ||
      q.includes('samlrequest=') ||
      f.includes('redirect_uri=') ||
      f.includes('samlrequest=')
    );
  } catch {
    return false;
  }
}

export function createDefaultSpaceRoutingRule(
  targetWorkspaceId: string,
  pattern: string,
  matchType: SpaceRouteMatchType = 'domain',
  behavior: SpaceRouteBehavior = 'switch-and-open'
): SpaceRoutingRule {
  return {
    id: `rule-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
    targetWorkspaceId,
    matchType,
    pattern: pattern.trim(),
    behavior,
    enabled: true,
    priority: 0,
  };
}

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
  micaBackdrop: true,
  extensionsEnabled: true,
  personaPreset: 'minimal',
  aiPosture: 'pure',
  studioPalette: { ...DEFAULT_STUDIO_PALETTE },
  tabStripScope: 'workspace',
  sidebarAutoHide: false,
  todayAutoArchiveHours: 24,
  globalLauncherEnabled: true,
  gestureBindings: {},
  gestureTrailEnabled: true,
  aetherMods: [],
  safeMode: false,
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

export interface TabGroupColorEntry {
  hex: string;
  lightHex: string;
  darkHex: string;
  cssVar: string;
  label: string;
  labelKey: string;
}

export const TAB_GROUP_COLORS: Record<TabGroupColor, TabGroupColorEntry> = {
  indigo: {
    hex: '#818cf8',
    lightHex: '#3b5bdb',
    darkHex: '#818cf8',
    cssVar: 'var(--aether-group-blue)',
    label: 'Indigo',
    labelKey: 'groups.colorIndigo',
  },
  emerald: {
    hex: '#34d399',
    lightHex: '#047857',
    darkHex: '#34d399',
    cssVar: 'var(--aether-group-emerald)',
    label: 'Emerald',
    labelKey: 'groups.colorEmerald',
  },
  amber: {
    hex: '#fbbf24',
    lightHex: '#a16207',
    darkHex: '#fbbf24',
    cssVar: 'var(--aether-group-amber)',
    label: 'Amber',
    labelKey: 'groups.colorAmber',
  },
  rose: {
    hex: '#fb7185',
    lightHex: '#be123c',
    darkHex: '#fb7185',
    cssVar: 'var(--aether-group-rose)',
    label: 'Rose',
    labelKey: 'groups.colorRose',
  },
  cyan: {
    hex: '#22d3ee',
    lightHex: '#0e7490',
    darkHex: '#22d3ee',
    cssVar: 'var(--aether-group-cyan)',
    label: 'Cyan',
    labelKey: 'groups.colorCyan',
  },
  violet: {
    hex: '#c084fc',
    lightHex: '#7048e8',
    darkHex: '#c084fc',
    cssVar: 'var(--aether-group-purple)',
    label: 'Violet',
    labelKey: 'groups.colorViolet',
  },
  orange: {
    hex: '#fb923c',
    lightHex: '#c2410c',
    darkHex: '#fb923c',
    cssVar: 'var(--aether-group-orange)',
    label: 'Orange',
    labelKey: 'groups.colorOrange',
  },
  slate: {
    hex: '#94a3b8',
    lightHex: '#475569',
    darkHex: '#94a3b8',
    cssVar: 'var(--aether-group-slate)',
    label: 'Slate',
    labelKey: 'groups.colorSlate',
  },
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
  { id: 'tab.pinEssential', label: 'Pin Tab as Essential', accelerator: 'Alt+Shift+P', category: 'tabs' },
  { id: 'tab.select-1', label: 'Select Tab 1', accelerator: 'Ctrl+1', category: 'tabs' },
  { id: 'tab.select-2', label: 'Select Tab 2', accelerator: 'Ctrl+2', category: 'tabs' },
  { id: 'tab.select-3', label: 'Select Tab 3', accelerator: 'Ctrl+3', category: 'tabs' },
  { id: 'tab.select-4', label: 'Select Tab 4', accelerator: 'Ctrl+4', category: 'tabs' },
  { id: 'tab.select-5', label: 'Select Tab 5', accelerator: 'Ctrl+5', category: 'tabs' },
  { id: 'tab.select-6', label: 'Select Tab 6', accelerator: 'Ctrl+6', category: 'tabs' },
  { id: 'tab.select-7', label: 'Select Tab 7', accelerator: 'Ctrl+7', category: 'tabs' },
  { id: 'tab.select-8', label: 'Select Tab 8', accelerator: 'Ctrl+8', category: 'tabs' },
  { id: 'tab.select-9', label: 'Select Tab 9', accelerator: 'Ctrl+9', category: 'tabs' },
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
  { id: 'view.splitCycleLayout', label: 'Cycle Split View Layout', accelerator: 'Ctrl+Alt+\\', category: 'view' },
  { id: 'view.sidebar', label: 'Toggle Sidebar', accelerator: 'Ctrl+B', category: 'view' },
  { id: 'view.compactSidebar', label: 'Toggle Auto-Hide Compact Sidebar', accelerator: 'Alt+S', category: 'view' },
  { id: 'view.glance', label: 'Open Link in Glance', accelerator: 'Alt+G', category: 'view' },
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
  { id: 'tools.globalLauncher', label: 'Open Global Launcher', accelerator: 'Ctrl+Shift+Space', category: 'tools' },
  { id: 'privacy.privateTab', label: 'New Private Tab', accelerator: 'Ctrl+Shift+N', category: 'privacy' },
  { id: 'privacy.shieldPanel', label: 'Open Security Shield', accelerator: 'Ctrl+Shift+U', category: 'privacy' },
  { id: 'privacy.clear-data', label: 'Clear Browsing Data', accelerator: 'Ctrl+Shift+Delete', category: 'privacy' },
  { id: 'workspace.select-1', label: 'Switch to Workspace 1', accelerator: 'Alt+1', category: 'workspaces' },
  { id: 'workspace.select-2', label: 'Switch to Workspace 2', accelerator: 'Alt+2', category: 'workspaces' },
  { id: 'workspace.select-3', label: 'Switch to Workspace 3', accelerator: 'Alt+3', category: 'workspaces' },
  { id: 'workspace.select-4', label: 'Switch to Workspace 4', accelerator: 'Alt+4', category: 'workspaces' },
  { id: 'workspace.select-5', label: 'Switch to Workspace 5', accelerator: 'Alt+5', category: 'workspaces' },
  { id: 'workspace.select-6', label: 'Switch to Workspace 6', accelerator: 'Alt+6', category: 'workspaces' },
  { id: 'workspace.select-7', label: 'Switch to Workspace 7', accelerator: 'Alt+7', category: 'workspaces' },
  { id: 'workspace.select-8', label: 'Switch to Workspace 8', accelerator: 'Alt+8', category: 'workspaces' },
  { id: 'workspace.select-9', label: 'Switch to Workspace 9', accelerator: 'Alt+9', category: 'workspaces' },
  { id: 'workspace.next', label: 'Next Workspace', accelerator: 'Alt+Down', category: 'workspaces' },
  { id: 'workspace.prev', label: 'Previous Workspace', accelerator: 'Alt+Up', category: 'workspaces' },
  { id: 'workspace.lock', label: 'Lock Active Workspace', accelerator: 'Alt+L', category: 'workspaces' },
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
