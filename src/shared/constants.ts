import type {
  BangDefinition,
  BrowserSettings,
  EcoMode,
  EcoPolicy,
  KeyboardShortcut,
  SearchEngine,
  TabGroupColor,
  Workspace,
} from './types';
import type { ShieldConfig } from './security-types';

export const APP_NAME = 'Aether Browser';
export const APP_VERSION = '1.0.0';
export const INTERNAL_NEW_TAB_URL = 'aether://newtab';
export const INTERNAL_PROTOCOL = 'aether:';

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
  customWhitelist: [],
  customBlocklist: [],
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
  },
};

export const DEFAULT_SETTINGS: BrowserSettings = {
  theme: 'dark',
  tabLayout: 'horizontal',
  defaultSearchEngineId: 'duckduckgo',
  homepageUrl: INTERNAL_NEW_TAB_URL,
  newTabPage: 'aether',
  restoreSessionOnStartup: true,
  showBookmarksBar: false,
  compactMode: false,
  defaultZoomFactor: 1.0,
  downloadDirectory: '',
  askWhereToSave: false,
  eco: { ...ECO_MODE_PRESETS.eco },
  shield: { ...DEFAULT_SHIELD_CONFIG },
};

export const DEFAULT_WORKSPACES: Workspace[] = [
  {
    id: 'ws-default',
    name: 'Personal',
    icon: 'globe',
    color: 'indigo',
    partition: 'persist:ws-default',
    isPrivate: false,
  },
  {
    id: 'ws-work',
    name: 'Work',
    icon: 'briefcase',
    color: 'emerald',
    partition: 'persist:ws-work',
    isPrivate: false,
  },
  {
    id: 'ws-private',
    name: 'Private',
    icon: 'shield',
    color: 'violet',
    partition: 'aether-private',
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

export const TAB_GROUP_COLORS: Record<TabGroupColor, { hex: string; label: string }> = {
  indigo: { hex: '#6366f1', label: 'Indigo' },
  emerald: { hex: '#10b981', label: 'Emerald' },
  amber: { hex: '#f59e0b', label: 'Amber' },
  rose: { hex: '#f43f5e', label: 'Rose' },
  cyan: { hex: '#06b6d4', label: 'Cyan' },
  violet: { hex: '#8b5cf6', label: 'Violet' },
  orange: { hex: '#f97316', label: 'Orange' },
  slate: { hex: '#64748b', label: 'Slate' },
};

export const KEYBOARD_SHORTCUTS: KeyboardShortcut[] = [
  { id: 'tab.new', label: 'New Tab', accelerator: 'Ctrl+T', category: 'tabs' },
  { id: 'tab.close', label: 'Close Tab', accelerator: 'Ctrl+W', category: 'tabs' },
  { id: 'tab.reopen', label: 'Reopen Closed Tab', accelerator: 'Ctrl+Shift+T', category: 'tabs' },
  { id: 'tab.next', label: 'Next Tab', accelerator: 'Ctrl+Tab', category: 'tabs' },
  { id: 'tab.prev', label: 'Previous Tab', accelerator: 'Ctrl+Shift+Tab', category: 'tabs' },
  { id: 'tab.hibernateAll', label: 'Hibernate Inactive Tabs', accelerator: 'Ctrl+Shift+E', category: 'tabs' },
  { id: 'nav.focusOmnibox', label: 'Focus Address Bar', accelerator: 'Ctrl+L', category: 'navigation' },
  { id: 'nav.reload', label: 'Reload Page', accelerator: 'Ctrl+R', category: 'navigation' },
  { id: 'nav.hardReload', label: 'Hard Reload (Bypass Cache)', accelerator: 'Ctrl+Shift+R', category: 'navigation' },
  { id: 'nav.back', label: 'Go Back', accelerator: 'Alt+Left', category: 'navigation' },
  { id: 'nav.forward', label: 'Go Forward', accelerator: 'Alt+Right', category: 'navigation' },
  { id: 'view.commandPalette', label: 'Open Command Palette', accelerator: 'Ctrl+K', category: 'view' },
  { id: 'view.splitView', label: 'Toggle Split View', accelerator: 'Ctrl+\\', category: 'view' },
  { id: 'view.sidebar', label: 'Toggle Sidebar', accelerator: 'Ctrl+B', category: 'view' },
  { id: 'view.verticalTabs', label: 'Toggle Vertical Tabs', accelerator: 'Ctrl+Shift+V', category: 'view' },
  { id: 'view.readerMode', label: 'Toggle Reader Mode', accelerator: 'Ctrl+Alt+R', category: 'view' },
  { id: 'view.zoomIn', label: 'Zoom In', accelerator: 'Ctrl+=', category: 'view' },
  { id: 'view.zoomOut', label: 'Zoom Out', accelerator: 'Ctrl+-', category: 'view' },
  { id: 'view.zoomReset', label: 'Reset Zoom', accelerator: 'Ctrl+0', category: 'view' },
  { id: 'tools.findInPage', label: 'Find in Page', accelerator: 'Ctrl+F', category: 'tools' },
  { id: 'tools.devTools', label: 'Toggle DevTools', accelerator: 'F12', category: 'tools' },
  { id: 'tools.downloads', label: 'Open Downloads', accelerator: 'Ctrl+J', category: 'tools' },
  { id: 'tools.history', label: 'Open History', accelerator: 'Ctrl+H', category: 'tools' },
  { id: 'tools.bookmark', label: 'Bookmark Current Page', accelerator: 'Ctrl+D', category: 'tools' },
  { id: 'tools.print', label: 'Print Page', accelerator: 'Ctrl+P', category: 'tools' },
  { id: 'tools.screenshot', label: 'Capture Screenshot', accelerator: 'Ctrl+Shift+S', category: 'tools' },
  { id: 'privacy.privateTab', label: 'New Private Tab', accelerator: 'Ctrl+Shift+N', category: 'privacy' },
  { id: 'privacy.shieldPanel', label: 'Open Security Shield', accelerator: 'Ctrl+Shift+U', category: 'privacy' },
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
export const MAX_CLOSED_TABS = 30;
export const MAX_HISTORY_ENTRIES = 5000;
