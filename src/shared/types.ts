import type {
  ShieldConfig,
  ShieldStats,
  SiteSecurityInfo,
  TunnelConfig,
  TunnelConnectionState,
  TunnelMode,
  TunnelStatus,
  TunnelTestResult,
  VaultStatus,
} from './security-types';

export type {
  TunnelConfig,
  TunnelConnectionState,
  TunnelMode,
  TunnelStatus,
  TunnelTestResult,
};

export type SupportedLocale = 'tr' | 'en' | 'de' | 'fr' | 'es';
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

export type TabGroupColor =
  | 'indigo'
  | 'emerald'
  | 'amber'
  | 'rose'
  | 'cyan'
  | 'violet'
  | 'orange'
  | 'slate';

export type UserAgentPreset = 'default' | 'chrome-win' | 'chrome-mac' | 'mobile-ios';

export interface Tab {
  id: string;
  url: string;
  title: string;
  favicon: string;
  isLoading: boolean;
  canGoBack: boolean;
  canGoForward: boolean;
  isPinned: boolean;
  isMuted: boolean;
  isAudible: boolean;
  isHibernated: boolean;
  groupId: string | null;
  workspaceId: string;
  memoryKB: number;
  cpuPercent: number;
  lastActiveAt: number;
  isPrivate: boolean;
  zoomFactor: number;
  scrollY?: number;
  blockedCount?: number;
  parentTabId?: string | null;
  islandId?: string | null;
  isSuspended?: boolean;
  mediaPaused?: boolean;
  isPip?: boolean;
  thumbnailUrl?: string;
}

export interface ClosedTabEntry {
  url: string;
  title: string;
  favicon: string;
  workspaceId: string;
  groupId: string | null;
  isPinned: boolean;
  closedAt: number;
}

export interface TabGroup {
  id: string;
  name: string;
  color: TabGroupColor;
  collapsed: boolean;
  workspaceId: string;
}

export interface Workspace {
  id: string;
  name: string;
  icon: string;
  color: TabGroupColor;
  partition: string;
  isPrivate: boolean;
  strictIsolation?: boolean;
  themeOverride?: ThemeMode | '';
  accentOverride?: string;
}

export interface WorkspaceUpdate {
  id: string;
  name?: string;
  icon?: string;
  color?: TabGroupColor;
  strictIsolation?: boolean;
  themeOverride?: ThemeMode | '';
  accentOverride?: string;
}

export interface SplitViewState {
  enabled: boolean;
  leftTabId: string | null;
  rightTabId: string | null;
  activePane: 'left' | 'right';
  ratio: number; // 0.2 to 0.8
}

export interface ChromeLayoutInsets {
  top: number;
  left: number;
  right: number;
  bottom: number;
  cornerRadius?: number;
  maxButtonRect?: { x: number; y: number; width: number; height: number } | null;
}

export interface OverlayCutoutRect {
  x: number;
  y: number;
  width: number;
  height: number;
  radius?: number;
  persistent?: boolean;
  kind?: string;
}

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
}

export interface ProcessMetric {
  pid: number;
  type: string;
  name: string;
  cpuPercent: number;
  memoryKB: number;
  tabId?: string;
  tabTitle?: string;
}

export interface SystemMetrics {
  timestamp: number;
  totalCpuPercent: number;
  totalMemoryMB: number;
  gpuMemoryMB: number;
  gpuCpuPercent: number;
  gpuProcessCpuPercent?: number;
  gpuVramMB?: number;
  gpuUsagePct?: number;
  gpuAdapterName?: string;
  activeTabCount: number;
  hibernatedTabCount: number;
  estimatedMemorySavedMB: number;
  estimatedRamSavedMb?: number;
  estimatedCpuSavedPercent: number;
  ecoMode: EcoMode;
  processes: ProcessMetric[];
}

export interface Bookmark {
  id: string;
  title: string;
  url: string;
  favicon?: string;
  folder: string;
  createdAt: number;
}

export interface HistoryEntry {
  id: string;
  url: string;
  title: string;
  favicon?: string;
  visitCount: number;
  lastVisitedAt: number;
  workspaceId?: string;
}

export type DownloadState =
  | 'progressing'
  | 'paused'
  | 'completed'
  | 'cancelled'
  | 'interrupted';

export interface DownloadItem {
  id: string;
  filename: string;
  url: string;
  savePath: string;
  mimeType: string;
  totalBytes: number;
  receivedBytes: number;
  speedBytesPerSec: number;
  state: DownloadState;
  startedAt: number;
  completedAt?: number;
  sha256?: string;
  isDangerous: boolean;
  dangerReason?: string;
}

export interface FindInPageResult {
  tabId: string;
  activeMatchOrdinal: number;
  matches: number;
  finalUpdate: boolean;
}

export interface ReaderModeContent {
  tabId: string;
  url: string;
  title: string;
  byline?: string;
  siteName?: string;
  excerpt?: string;
  contentHtml: string;
  textContent: string;
  wordCount: number;
  readingTimeMinutes: number;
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
  type: 'url' | 'search' | 'history' | 'bookmark' | 'tab' | 'bang' | 'calculator';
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

export type ExtensionPermission =
  | 'tabs'
  | 'activeTab'
  | 'storage'
  | 'scripting'
  | 'webRequest'
  | 'cookies'
  | 'bookmarks'
  | 'history'
  | 'downloads'
  | 'contextMenus'
  | 'notifications'
  | 'clipboardRead'
  | 'clipboardWrite'
  | 'alarms'
  | 'declarativeNetRequest'
  | 'sidePanel'
  | 'offscreen'
  | '<all_urls>'
  | (string & {});

export interface InstalledExtension {
  id: string;
  name: string;
  version: string;
  description: string;
  enabled: boolean;
  manifestVersion: number;
  permissions: ExtensionPermission[];
  installPath: string;
  installedAt: number;
  iconUrl?: string;
}

export interface ExtensionsManifest {
  extensions: InstalledExtension[];
}

export interface ExtensionInstallResult {
  canceled?: boolean;
  extension?: InstalledExtension;
  manifest?: ExtensionsManifest;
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
}

export interface ReadingListItem {
  id: string;
  url: string;
  title: string;
  favicon?: string;
  addedAt: number;
  isRead: boolean;
}

export interface SavedTab {
  id: string;
  url: string;
  title: string;
  favicon: string;
  isPinned: boolean;
  isMuted: boolean;
  groupId: string | null;
  workspaceId: string;
  zoomFactor: number;
  scrollY?: number;
  islandId?: string | null;
}

export interface SessionSnapshot {
  id: string;
  name: string;
  createdAt: number;
  tabs: SavedTab[];
}

export interface TranslateStatePayload {
  tabId: string;
  translated: boolean;
  targetLang: string;
  count?: number;
}

export interface FilterListInfo {
  id: string;
  name: string;
  ruleCount: number;
  updatedAt?: number;
  enabled?: boolean;
}

export interface FilterListsStatus {
  totalRules: number;
  lists: FilterListInfo[];
}

export interface DetectedBrowser {
  id: string;
  name: string;
  profilePath: string;
  hasBookmarks: boolean;
  bookmarkCountEstimate: number;
  hasHistory: boolean;
  historyCountEstimate: number;
  hasPasswords: boolean;
}

export interface ImportOptions {
  bookmarks?: boolean;
  history?: boolean;
  passwords?: boolean;
  passwordsCsv?: string;
}

export interface ImportResult {
  browserId: string;
  bookmarksImported: number;
  skippedDuplicates: number;
  historyImported: number;
  passwordsImported: number;
  passwordsRequireCsv?: boolean;
  errors?: string[];
}

export interface MediaSessionInfo {
  tabId: string;
  title: string;
  url: string;
  favicon?: string;
  isAudible: boolean;
  isMuted: boolean;
  isPaused: boolean;
  isPip?: boolean;
  workspaceId?: string;
}

export type ScreenshotMode = 'visible' | 'full' | 'region';

export interface ScreenshotClip {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface ScreenshotResult {
  ok: boolean;
  mode: ScreenshotMode;
  dataUrl: string;
  width: number;
  height: number;
  savedPath?: string;
}

export interface AiChatMessage {
  role: 'system' | 'user' | 'assistant';
  content: string;
  timestamp?: number;
}

export interface AiChatResponse {
  ok: boolean;
  message: string;
  model?: string;
  provider?: string;
  error?: string;
}

export interface AiModelsResponse {
  ok: boolean;
  models: string[];
  error?: string;
}

export interface AiStreamStartResponse {
  ok: boolean;
  requestId: string;
  streaming: boolean;
  provider?: string;
  model?: string;
  error?: string;
  cancelled?: boolean;
}

export interface AiStreamChunkPayload {
  requestId: string;
  delta: string;
  fullText: string;
  seq: number;
  provider?: string;
  model?: string;
}

export interface AiStreamDonePayload {
  requestId: string;
  ok: boolean;
  fullText: string;
  cancelled?: boolean;
  provider?: string;
  model?: string;
  error?: string;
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

export interface TabMetricDelta {
  memoryKb?: number;
  memoryKB?: number;
  cpuPercent?: number;
}

export type TabMetricsDeltaMap = Record<string, TabMetricDelta>;

export interface BrowserSnapshotBootstrap {
  bookmarks?: Bookmark[];
  downloads?: DownloadItem[];
  boosts?: Record<string, SiteBoostConfig>;
  updater?: AppUpdateState;
  tunnel?: TunnelStatus;
  extensions?: ExtensionsManifest;
  profiles?: ProfilesManifest;
  sidebar?: SidebarAppState;
  vaultStatus?: VaultStatus;
}

export interface BrowserSnapshot {
  tabs: Tab[];
  activeTabId: string | null;
  tabGroups: TabGroup[];
  workspaces: Workspace[];
  activeWorkspaceId: string;
  splitView: SplitViewState;
  settings: BrowserSettings;
  windowState: WindowState;
  shieldStats: ShieldStats;
  activeSiteSecurity?: SiteSecurityInfo;
  uncleanShutdown?: boolean;
  bootstrap?: BrowserSnapshotBootstrap;
}

export interface SessionData {
  version: number;
  savedAt: number;
  activeWorkspaceId: string;
  activeTabId: string | null;
  splitView: SplitViewState;
  workspaces: Workspace[];
  tabGroups: TabGroup[];
  tabs: SavedTab[];
  closedTabs?: Tab[];
  uncleanShutdown?: boolean;
}

export interface KeyboardShortcut {
  id: string;
  label: string;
  accelerator: string;
  category: 'tabs' | 'navigation' | 'view' | 'tools' | 'privacy';
}

export interface AppInstallStatus {
  installed: boolean;
  installPath: string;
  isRunningInstalled: boolean;
  hasStartMenuShortcut: boolean;
  hasDesktopShortcut: boolean;
  isRegisteredBrowser: boolean;
}
