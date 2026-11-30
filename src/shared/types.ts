import type { ShieldConfig, ShieldStats, SiteSecurityInfo } from './security-types';

export type EcoMode = 'performance' | 'balanced' | 'eco' | 'ultra-eco';
export type ThemeMode = 'dark' | 'light' | 'midnight' | 'system';
export type TabLayoutMode = 'horizontal' | 'vertical';
export type SidebarPanel = 'none' | 'bookmarks' | 'history' | 'downloads' | 'shield' | 'performance' | 'vault' | 'settings';

export type TabGroupColor =
  | 'indigo'
  | 'emerald'
  | 'amber'
  | 'rose'
  | 'cyan'
  | 'violet'
  | 'orange'
  | 'slate';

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
  activeTabCount: number;
  hibernatedTabCount: number;
  estimatedMemorySavedMB: number;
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
  score: number;
}

export interface BrowserSettings {
  theme: ThemeMode;
  tabLayout: TabLayoutMode;
  defaultSearchEngineId: string;
  homepageUrl: string;
  newTabPage: 'aether' | 'blank' | 'custom';
  restoreSessionOnStartup: boolean;
  showBookmarksBar: boolean;
  compactMode: boolean;
  defaultZoomFactor: number;
  downloadDirectory: string;
  askWhereToSave: boolean;
  eco: EcoPolicy;
  shield: ShieldConfig;
}

export interface WindowState {
  isMaximized: boolean;
  isFullScreen: boolean;
  isFocused: boolean;
  width: number;
  height: number;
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
}

export interface SessionData {
  version: number;
  savedAt: number;
  activeWorkspaceId: string;
  activeTabId: string | null;
  splitView: SplitViewState;
  workspaces: Workspace[];
  tabGroups: TabGroup[];
  tabs: Array<{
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
  }>;
}

export interface KeyboardShortcut {
  id: string;
  label: string;
  accelerator: string;
  category: 'tabs' | 'navigation' | 'view' | 'tools' | 'privacy';
}
