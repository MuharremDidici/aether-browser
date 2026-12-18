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

export type SpaceRouteMatchType = 'domain' | 'glob' | 'regex';
export type SpaceRouteBehavior = 'switch-and-open' | 'open-in-background' | 'ask';

export interface SpaceRoutingRule {
  id: string;
  targetWorkspaceId: string;
  matchType: SpaceRouteMatchType;
  pattern: string;
  behavior: SpaceRouteBehavior;
  enabled: boolean;
  priority: number;
  label?: string;
}

export type WorkspaceRouteMode =
  | 'direct'
  | 'doh3-only'
  | 'dpi-ech-bypass'
  | 'tor'
  | 'wireguard'
  | 'wire-guard'
  | 'custom-proxy'
  | (string & {});

export type ExternalAgentPolicy =
  | 'blocked'
  | 'read-only'
  | 'interactive-with-checkpoints'
  | 'autonomous-localhost';

export type TabPinTier = 'none' | 'workspace' | 'essential';

export interface LiveFolderConfig {
  sourceType: 'rss' | 'atom' | 'github-prs' | 'github-issues' | 'linear' | 'webhook' | (string & {});
  feedUrl: string;
  pollIntervalSecs: number;
  etag?: string;
  lastModified?: string;
  lastPolledAt: number;
  maxItems: number;
  enabled: boolean;
}

export interface LiveFolderItem {
  id: string;
  folderId: string;
  title: string;
  url: string;
  summary?: string;
  publishedAt: number;
  unread: boolean;
}

export interface TabFolder {
  id: string;
  name: string;
  workspaceId: string;
  parentFolderId?: string | null;
  color?: TabGroupColor | string | null;
  collapsed: boolean;
  order: number;
  liveConfig?: LiveFolderConfig | null;
}

export type SplitLayoutPreset =
  | 'cols-2'
  | 'rows-2'
  | 'cols-3'
  | 'rows-3'
  | 'main-left-3'
  | 'main-top-3'
  | 'grid-4';

export interface SplitPaneSlot {
  tabId?: string | null;
  workspaceId?: string | null;
}

export interface StudioPaletteConfig {
  customOklch: boolean;
  hue: number;
  chroma: number;
  luminance: number;
  microGrain: boolean;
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

export interface GlanceState {
  open: boolean;
  url: string | null;
  title?: string | null;
  sourceTabId: string | null;
  workspaceId?: string | null;
  loading?: boolean;
}

export type PilotRiskTier = 0 | 1 | 2 | 3;

export type PilotActionKind =
  | 'ReadDom'
  | 'Scroll'
  | 'NavigateSameOrigin'
  | 'NavigateCrossOrigin'
  | 'ClickSafe'
  | 'FormInput'
  | 'FormSubmit'
  | 'PaymentCheckout'
  | 'LoginOAuth'
  | 'DeleteResource'
  | 'FileUpload'
  | 'FileDownload'
  | 'VaultAccess'
  | 'ExternalNetworkPost';

export interface CheckpointChallenge {
  id: string;
  tabId: string;
  origin: string;
  actionKind: PilotActionKind | string;
  riskTier: PilotRiskTier;
  summary: string;
  targetLabel?: string;
  domNodeHash?: string;
  createdAt: number;
  expiresAt: number;
}

export interface MemoryFact {
  id: string;
  key: string;
  value: string;
  sourceOrigin?: string | null;
  tags: string[];
  userVerified: boolean;
  createdAtUnix: number;
  updatedAtUnix: number;
}

export interface PilotStatus {
  posture: AiPosture;
  dormant: boolean;
  activeSubprocessCount: number;
  activeExpeditions: number;
  pendingCheckpoint: CheckpointChallenge | null;
}

export interface PilotTidyGroup {
  name: string;
  color: TabGroupColor;
  tabIds: string[];
}

export interface PilotTidyResult {
  ok: boolean;
  groups: PilotTidyGroup[];
  error?: string;
}

export interface PilotBoostResult {
  ok: boolean;
  css: string;
  origin?: string;
  error?: string;
}

export interface PwaManifestSummary {
  appId: string;
  manifestUrl: string;
  startUrl: string;
  scope: string;
  name: string;
  shortName?: string;
  display: string;
  windowControlsOverlay: boolean;
  themeColor?: string;
  backgroundColor?: string;
  iconUrl?: string;
  workspaceId: string;
  installedAt?: number;
}

export interface SpaceRouteTestResult {
  action: 'no-match' | 'already-in-target' | 'bypassed-oauth' | 'route';
  ruleId?: string;
  targetWorkspaceId?: string;
  behavior?: SpaceRouteBehavior;
  matchType?: SpaceRouteMatchType;
  reason?: string;
}

export type SyncTier = 'tier1-spake2' | 'tier2-byoc' | 'tier3-byos';
export type ByocProvider = 'onedrive' | 'icloud' | 'gdrive' | 'dropbox' | 's3' | 'webdav';

export interface SyncPairingResult {
  ok: boolean;
  code?: string;
  expiresAt?: number;
  error?: string;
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
  pinTier?: TabPinTier;
  essentialContainerId?: string | null;
  folderId?: string | null;
  lastTouchedAt?: number;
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
  routeMode?: WorkspaceRouteMode;
  lockedByBiometric?: boolean;
  biometricAutoLockMinutes?: number;
  biometricLockOnBlur?: boolean;
  externalAgentPolicy?: ExternalAgentPolicy;
  routingRules?: SpaceRoutingRule[];
}

export interface WorkspaceUpdate {
  id: string;
  name?: string;
  icon?: string;
  color?: TabGroupColor;
  strictIsolation?: boolean;
  themeOverride?: ThemeMode | '';
  accentOverride?: string;
  routeMode?: WorkspaceRouteMode;
  lockedByBiometric?: boolean;
  biometricAutoLockMinutes?: number;
  biometricLockOnBlur?: boolean;
  externalAgentPolicy?: ExternalAgentPolicy;
  routingRules?: SpaceRoutingRule[];
}

export interface SplitViewState {
  enabled: boolean;
  leftTabId: string | null;
  rightTabId: string | null;
  activePane: 'left' | 'right';
  ratio: number; // 0.2 to 0.8
  layout?: SplitLayoutPreset;
  panes?: SplitPaneSlot[];
  activePaneIndex?: number;
  secondaryRatio?: number;
  crossRatio?: number;
}

export interface ChromeLayoutInsets {
  top: number;
  left: number;
  right: number;
  bottom: number;
  cornerRadius?: number;
  maxButtonRect?: { x: number; y: number; width: number; height: number } | null;
  sidebarStageRect?: { x: number; y: number; width: number; height: number } | null;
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
  chromiumId?: string | null;
  chromiumIdsByProfile?: Record<string, string>;
  updateUrl?: string | null;
  pinnedToToolbar?: boolean;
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
  hiddenSelectors?: string[];
  fontFamily?: string | null;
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
  personaPreset?: PersonaPreset;
  aiPosture?: AiPosture;
  featureCapabilitiesOverride?: Partial<FeatureCapabilities>;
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
  tabFolders?: TabFolder[];
  glance?: GlanceState;
  lockedWorkspaceIds?: string[];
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

export type PasskeyAlgorithm = 'ES256' | 'EdDSA';

export interface VaultPasskeySummary {
  id: string;
  credentialId: string;
  rpId: string;
  userName: string;
  userHandle: string;
  algorithm: PasskeyAlgorithm;
  signCount: number;
  createdAt: number;
  lastUsedAt?: number;
  publicKeyB64: string;
}

export type SshKeyAlgorithm = 'ssh-ed25519' | 'ecdsa-sha2-nistp256';

export interface VaultSshKeySummary {
  id: string;
  label: string;
  algorithm: SshKeyAlgorithm;
  publicKeyOpenssh: string;
  fingerprintSha256: string;
  comment: string;
  workspaceScope?: string;
  createdAt: number;
  updatedAt: number;
  lastUsedAt?: number;
}

export interface SpaceRouteEventPayload {
  tabId: string;
  url: string;
  ruleId: string;
  targetWorkspaceId: string;
}
