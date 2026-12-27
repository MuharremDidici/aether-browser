import type { ThemeMode } from './settings';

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
  liveItems?: LiveFolderItem[];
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

export interface GlanceState {
  open: boolean;
  url: string | null;
  title?: string | null;
  sourceTabId: string | null;
  workspaceId?: string | null;
  faviconUrl?: string | null;
  loading?: boolean;
}

export interface SpaceRouteTestResult {
  action: 'no-match' | 'already-in-target' | 'bypassed-oauth' | 'route';
  ruleId?: string;
  targetWorkspaceId?: string;
  behavior?: SpaceRouteBehavior;
  matchType?: SpaceRouteMatchType;
  reason?: string;
}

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
  glanceStageRect?: { x: number; y: number; width: number; height: number } | null;
  devicePixelRatio?: number;
  viewportWidth?: number;
  viewportHeight?: number;
}

export interface OverlayCutoutViewportMeta {
  devicePixelRatio?: number;
  viewportWidth?: number;
  viewportHeight?: number;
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

export interface TabMetricDelta {
  memoryKb?: number;
  memoryKB?: number;
  cpuPercent?: number;
}

export type TabMetricsDeltaMap = Record<string, TabMetricDelta>;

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

export interface SpaceRouteEventPayload {
  tabId: string;
  url: string;
  ruleId: string;
  sourceWorkspaceId?: string;
  targetWorkspaceId: string;
  targetWorkspaceName?: string;
}
