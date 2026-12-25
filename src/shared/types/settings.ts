import type { ShieldConfig, TunnelConfig } from '../security-types';

export type SupportedLocale = 'tr' | 'en' | 'de' | 'fr' | 'es' | 'ar' | 'he' | 'fa';
export type EcoMode = 'performance' | 'balanced' | 'eco' | 'ultra-eco';
export type ThemeMode =
  | 'dark'
  | 'light'
  | 'midnight'
  | 'system'
  | 'nord'
  | 'rose-pine'
  | 'forest'
  | 'paper';
export type TabLayoutMode = 'horizontal' | 'vertical';
export type ChromeStyleMode = 'island' | 'spatial' | 'classic';

export type PersonaPreset = 'minimal' | 'spatial' | 'privacy' | 'gamer' | 'ai-studio' | 'custom';
export type AiPosture = 'pure' | 'assist' | 'pilot';

export interface FeatureCapabilities {
  persona?: PersonaPreset;
  chromeStyle?: ChromeStyleMode;
  spacesEnabled: boolean;
  spaceRouterEnabled: boolean;
  essentialsAndTodayEnabled: boolean;
  glanceEnabled: boolean;
  splitMaxPanes: number;
  nestedAndLiveFoldersEnabled: boolean;
  tunnelUiEnabled: boolean;
  aggressiveShieldDefault: boolean;
  ecoHudEnabled: boolean;
  gameDetectionEnabled: boolean;
  workCanvasEnabled: boolean;
  biometricSpaceLockEnabled: boolean;
  aiPosture: AiPosture;
}

export const FEATURE_CAPABILITIES_BY_PRESET: Record<PersonaPreset, FeatureCapabilities> = {
  minimal: {
    persona: 'minimal',
    chromeStyle: 'island',
    spacesEnabled: false,
    spaceRouterEnabled: false,
    essentialsAndTodayEnabled: false,
    glanceEnabled: false,
    splitMaxPanes: 2,
    nestedAndLiveFoldersEnabled: false,
    tunnelUiEnabled: false,
    aggressiveShieldDefault: false,
    ecoHudEnabled: false,
    gameDetectionEnabled: false,
    workCanvasEnabled: false,
    biometricSpaceLockEnabled: false,
    aiPosture: 'pure',
  },
  spatial: {
    persona: 'spatial',
    chromeStyle: 'spatial',
    spacesEnabled: true,
    spaceRouterEnabled: true,
    essentialsAndTodayEnabled: true,
    glanceEnabled: true,
    splitMaxPanes: 4,
    nestedAndLiveFoldersEnabled: true,
    tunnelUiEnabled: false,
    aggressiveShieldDefault: false,
    ecoHudEnabled: false,
    gameDetectionEnabled: false,
    workCanvasEnabled: false,
    biometricSpaceLockEnabled: true,
    aiPosture: 'assist',
  },
  privacy: {
    persona: 'privacy',
    chromeStyle: 'island',
    spacesEnabled: true,
    spaceRouterEnabled: false,
    essentialsAndTodayEnabled: false,
    glanceEnabled: true,
    splitMaxPanes: 2,
    nestedAndLiveFoldersEnabled: false,
    tunnelUiEnabled: true,
    aggressiveShieldDefault: true,
    ecoHudEnabled: false,
    gameDetectionEnabled: false,
    workCanvasEnabled: false,
    biometricSpaceLockEnabled: true,
    aiPosture: 'pure',
  },
  gamer: {
    persona: 'gamer',
    chromeStyle: 'island',
    spacesEnabled: true,
    spaceRouterEnabled: false,
    essentialsAndTodayEnabled: false,
    glanceEnabled: false,
    splitMaxPanes: 2,
    nestedAndLiveFoldersEnabled: false,
    tunnelUiEnabled: false,
    aggressiveShieldDefault: false,
    ecoHudEnabled: true,
    gameDetectionEnabled: true,
    workCanvasEnabled: false,
    biometricSpaceLockEnabled: false,
    aiPosture: 'pure',
  },
  'ai-studio': {
    persona: 'ai-studio',
    chromeStyle: 'spatial',
    spacesEnabled: true,
    spaceRouterEnabled: true,
    essentialsAndTodayEnabled: true,
    glanceEnabled: true,
    splitMaxPanes: 4,
    nestedAndLiveFoldersEnabled: true,
    tunnelUiEnabled: false,
    aggressiveShieldDefault: false,
    ecoHudEnabled: false,
    gameDetectionEnabled: false,
    workCanvasEnabled: true,
    biometricSpaceLockEnabled: true,
    aiPosture: 'pilot',
  },
  custom: {
    persona: 'custom',
    chromeStyle: 'spatial',
    spacesEnabled: true,
    spaceRouterEnabled: true,
    essentialsAndTodayEnabled: true,
    glanceEnabled: true,
    splitMaxPanes: 4,
    nestedAndLiveFoldersEnabled: true,
    tunnelUiEnabled: true,
    aggressiveShieldDefault: false,
    ecoHudEnabled: true,
    gameDetectionEnabled: false,
    workCanvasEnabled: true,
    biometricSpaceLockEnabled: true,
    aiPosture: 'assist',
  },
};

export interface StudioPaletteConfig {
  customOklch: boolean;
  hue: number;
  chroma: number;
  luminance: number;
  microGrain: boolean;
  grainIntensity?: number;
  wcagLevel: 'AA' | 'AAA';
}

export interface AetherModManifest {
  id: string;
  name: string;
  version: string;
  author?: string;
  description?: string;
  enabled: boolean;
  safeModeDisabled?: boolean;
  tokens: Record<string, string>;
  crashCount?: number;
}

export type SidebarPanel =
  | 'none'
  | 'bookmarks'
  | 'history'
  | 'downloads'
  | 'reading-list'
  | 'notes'
  | 'ai'
  | 'performance'
  | 'vault'
  | 'settings';

export type UserAgentPreset = 'default' | 'chrome-win' | 'chrome-mac' | 'mobile-ios';

export interface ResourceLimiterConfig {
  cpuLimitEnabled: boolean;
  cpuLimitPercent: number; // 10..=100
  ramLimitEnabled: boolean;
  ramLimitMb: number; // 256..=16384
  ramHardLimit: boolean;
  networkLimitEnabled: boolean;
  networkDownloadKbps: number; // 0 = unlimited
  networkUploadKbps: number; // 0 = unlimited
}

export interface EcoPolicy {
  mode: EcoMode;
  hibernateAfterMinutes: number; // 0 = disabled
  throttleBackgroundTabs: boolean;
  backgroundFrameRate: number; // e.g. 60, 15, 5, 1
  blockHeavyMedia: boolean;
  hardwareAcceleration: boolean;
  aggressiveGc: boolean;
  suspendAudiolessBackgroundMedia: boolean;
  trySuspendDelaySecs: number;
  memoryTrimEnabled: boolean;
  memoryUsageTargetLow: boolean;
  reduceMotion?: boolean;
}

export interface SearchEngine {
  id: string;
  name: string;
  keyword: string;
  searchUrl: string; // contains {query}
  suggestUrl?: string;
  icon?: string;
}

export interface CustomSearchEngine {
  id: string;
  name: string;
  keyword: string;
  searchUrl: string;
}

export interface BangDefinition {
  bang: string; // e.g. "!g", "!gh"
  name: string;
  urlTemplate: string; // contains {query}
}

export interface OmniboxSuggestion {
  type: 'url' | 'search' | 'history' | 'bookmark' | 'tab' | 'bang' | 'calculator' | 'ai';
  title: string;
  subtitle?: string;
  url: string;
  favicon?: string;
  tabId?: string;
  workspaceId?: string;
  score: number;
}

export interface SidebarApp {
  id: string;
  name: string;
  url: string;
  icon: string;
  enabled: boolean;
}

export interface SidebarAppState {
  open: boolean;
  appId: string | null;
  url: string | null;
  width: number;
}

export interface BrowserProfile {
  id: string;
  name: string;
  avatarColor: string;
  avatarEmoji: string;
  createdAt: number;
  lastUsedAt: number;
}

export interface ProfilesManifest {
  activeProfileId: string;
  profiles: BrowserProfile[];
}

export interface ProfileSwitchResult {
  ok: boolean;
  profileId: string;
  pid: number;
  manifest: ProfilesManifest;
}

export interface NtpWidgetConfig {
  showClock: boolean;
  showEcoStats: boolean;
  showShieldStats: boolean;
  showSpeedDial: boolean;
  showNotes: boolean;
  showRecent?: boolean;
  customWallpaperUrl: string;
}

export interface SiteBoostConfig {
  host?: string;
  enabled?: boolean;
  forceDark: boolean;
  fontScale: number; // 85..140
  sepiaTint: boolean;
  grayscale: boolean;
  hideImages: boolean;
  readerTint?: string;
  customCss: string;
  css?: string; // compiled CSS snapshot persisted for Rust auto-injection
  hiddenSelectors?: string[];
  fontFamily?: string | null;
}

export interface BrowserSettings {
  theme: ThemeMode;
  accentId: string;
  customAccentHex: string;
  highContrast: boolean;
  themeScheduleEnabled: boolean;
  themeScheduleLightStart: string;
  themeScheduleDarkStart: string;
  themeScheduleLightTheme: ThemeMode;
  themeScheduleDarkTheme: ThemeMode;
  tabLayout: TabLayoutMode;
  chromeStyle?: ChromeStyleMode;
  framedCanvas?: boolean;
  defaultSearchEngineId: string;
  homepageUrl: string;
  newTabPage: 'aether' | 'blank' | 'custom' | string;
  restoreSessionOnStartup: boolean;
  showBookmarksBar: boolean;
  compactMode: boolean;
  defaultZoomFactor: number;
  downloadDirectory: string;
  askWhereToSave: boolean;
  language: string;
  customSearchEngines: CustomSearchEngine[];
  userAgentPreset: UserAgentPreset;
  mouseGesturesEnabled: boolean;
  autoTabIslands: boolean;
  aiProvider: string;
  aiEndpoint: string;
  aiModel: string;
  aiApiKey: string;
  aiApiKeyConfigured?: boolean;
  sidebarApps: SidebarApp[];
  ntpWidgets: NtpWidgetConfig;
  resourceLimiter: ResourceLimiterConfig;
  eco: EcoPolicy;
  shield: ShieldConfig;
  tunnel?: TunnelConfig;
  autoCheckUpdates?: boolean;
  strictUpdateSignature: boolean;
  vaultAutoLockMinutes?: number;
  shortcutOverrides?: Record<string, string>;
  onboardingCompleted?: boolean;
  micaBackdrop?: boolean;
  extensionsEnabled?: boolean;
  personaPreset?: PersonaPreset;
  aiPosture?: AiPosture;
  featureCapabilitiesOverride?: Partial<FeatureCapabilities> | null;
  studioPalette?: StudioPaletteConfig;
  tabStripScope?: 'workspace' | 'unified';
  unifiedGroupBySpace?: boolean;
  sidebarAutoHide?: boolean;
  compactTopBarAutoHide?: boolean;
  todayAutoArchiveHours?: number;
  littleAetherEnabled?: boolean;
  globalLauncherEnabled?: boolean;
  toolbarSlots?: string[];
  gestureBindings?: Record<string, string>;
  aetherMods?: AetherModManifest[];
  safeMode?: boolean;
}

export type AppUpdateStatus =
  | 'idle'
  | 'checking'
  | 'available'
  | 'downloading'
  | 'ready'
  | 'up-to-date'
  | 'error';

export interface AppUpdateState {
  status: AppUpdateStatus;
  currentVersion: string;
  latestVersion?: string | null;
  releaseName?: string | null;
  releaseNotes?: string | null;
  releaseUrl?: string | null;
  publishedAt?: string | null;
  assetName?: string | null;
  downloadUrl?: string | null;
  sha256Url?: string | null;
  assetSize?: number | null;
  downloadedBytes: number;
  totalBytes: number;
  percent: number;
  sha256Verified: boolean;
  stagedPath?: string | null;
  checkedAt?: number | null;
  error?: string | null;
}

export interface WindowState {
  isMaximized: boolean;
  isFullScreen: boolean;
  isFocused: boolean;
  width: number;
  height: number;
}

export interface KeyboardShortcut {
  id: string;
  label: string;
  accelerator: string;
  category: 'tabs' | 'navigation' | 'view' | 'tools' | 'privacy' | 'workspaces';
}

export interface AppInstallStatus {
  installed: boolean;
  installPath: string;
  isRunningInstalled: boolean;
  hasStartMenuShortcut: boolean;
  hasDesktopShortcut: boolean;
  isRegisteredBrowser: boolean;
}
