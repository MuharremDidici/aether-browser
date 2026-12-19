import type { ShieldStats, SiteSecurityInfo, TunnelStatus, VaultStatus } from '../security-types';
import type { ExtensionsManifest } from './security';
import type {
  AppUpdateState,
  BrowserSettings,
  EcoMode,
  ProfilesManifest,
  SidebarAppState,
  SiteBoostConfig,
  WindowState,
} from './settings';
import type { GlanceState, SplitViewState, Tab, TabFolder, TabGroup, Workspace } from './tabs';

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

export interface ReadingListItem {
  id: string;
  url: string;
  title: string;
  favicon?: string;
  addedAt: number;
  isRead: boolean;
}

export interface TranslateStatePayload {
  tabId: string;
  translated: boolean;
  targetLang: string;
  count?: number;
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
