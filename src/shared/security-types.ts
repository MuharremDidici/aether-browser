/**
 * Security, Privacy, Shield & Encrypted Password Vault types
 * shared between the React renderer and the native Rust WebView2 backend.
 */

export type PermissionType =
  | 'camera'
  | 'microphone'
  | 'geolocation'
  | 'notifications'
  | 'clipboard-read'
  | 'clipboard-sanitized-write'
  | 'midi'
  | 'usb'
  | 'serial'
  | 'hid'
  | 'pointerLock'
  | 'fullscreen'
  | 'media'
  | 'openExternal';

export type PermissionDecision = 'allow' | 'deny' | 'ask';

export interface SitePermissionRecord {
  origin: string;
  permission: PermissionType;
  decision: PermissionDecision;
  updatedAt: number;
}

export interface SiteShieldOverride {
  host: string;
  enabled: boolean;
  blockAds: boolean;
  blockTrackers: boolean;
  blockScripts: boolean;
  antiFingerprint: boolean;
  blockThirdPartyCookies: boolean;
  httpsOnly: boolean;
}

export interface ShieldConfig {
  enabled: boolean;
  blockAds: boolean;
  blockTrackers: boolean;
  blockCryptominers: boolean;
  blockMalware: boolean;
  httpsOnly: boolean;
  antiFingerprint: boolean;
  blockThirdPartyCookies: boolean;
  stripTrackingParams: boolean;
  blockAnnoyances: boolean;
  blockCookieBanners: boolean;
  safeBrowsing: boolean;
  blockPopups: boolean;
  dohEnabled: boolean;
  dohProvider: string;
  dohCustomUrl: string;
  customWhitelist: string[];
  customBlocklist: string[];
  forgetfulDomains?: string[];
  disabledFilterLists?: string[];
  customFilterUrls?: string[];
  siteOverrides: Record<string, SiteShieldOverride>;
  smartscreenEnabled?: boolean;
  strictOriginIsolation?: boolean;
  strictTrackingPrevention?: boolean;
}

export interface PermissionPromptPayload {
  requestId: string;
  tabId: string;
  origin: string;
  permission: PermissionType;
  protocolScheme?: string;
  targetAppName?: string;
}

export interface PermissionPromptResponsePayload {
  requestId: string;
  origin: string;
  permission: PermissionType;
  decision: PermissionDecision;
  remember: boolean;
}

export interface ForgetfulDomainToggleResult {
  domain: string;
  enabled: boolean;
  forgetfulDomains: string[];
}

export interface FolderPickResult {
  canceled: boolean;
  path?: string;
}

export interface ShieldStats {
  totalBlocked: number;
  adBlockCount: number;
  trackerBlockCount: number;
  cryptominerBlockCount: number;
  malwareBlockCount: number;
  httpsUpgrades: number;
  trackingParamsStripped: number;
  popupsBlocked: number;
  cookieBannersBlocked: number;
  estimatedBytesSaved: number;
  estimatedTimeSavedMs: number;
  perTabBlocked: Record<string, number>;
}

export type SecurityState = 'secure' | 'insecure' | 'warning' | 'internal' | 'local';

export interface CertificateSummary {
  subjectName: string;
  issuerName: string;
  validStart: number;
  validExpiry: number;
  fingerprint: string;
  protocol?: string;
  isVerified?: boolean;
  certError?: string;
}

export interface SiteSecurityInfo {
  url: string;
  origin: string;
  state: SecurityState;
  isHttps: boolean;
  isWhitelisted: boolean;
  blockedOnPage: number;
  certificate?: CertificateSummary;
  permissions: SitePermissionRecord[];
  mixedContent: boolean;
}

export interface ClearBrowsingDataOptions {
  history?: boolean;
  cookies?: boolean;
  cache?: boolean;
  downloads?: boolean;
  localStorage?: boolean;
  storage?: boolean;
  closedTabs?: boolean;
  rangeMs?: number | null;
  range?: 'hour' | 'day' | 'week' | 'all';
  partition?: string;
}

export type VaultProtectionMode = 'none' | 'device-seamless' | 'device-hello' | 'master-password';

export type VaultEntryCategory = 'login' | 'note';

export interface VaultEntry {
  id: string;
  title: string;
  origin: string;
  username: string;
  password: string;
  notes?: string;
  totpSecret?: string;
  favorite?: boolean;
  tags?: string[];
  category?: VaultEntryCategory;
  createdAt: number;
  updatedAt: number;
  passwordUpdatedAt?: number;
  lastUsedAt?: number;
}

export type VaultCardInput = Omit<VaultCard, 'id' | 'createdAt' | 'updatedAt' | 'brand' | 'last4'> & {
  id?: string;
  brand?: string;
  last4?: string;
};

export interface VaultCard {
  id: string;
  label: string;
  cardholderName: string;
  brand: string;
  last4: string;
  cardNumber: string;
  expMonth: number;
  expYear: number;
  cvc: string;
  createdAt: number;
  updatedAt: number;
}

export type VaultCardSummary = Omit<VaultCard, 'cardNumber' | 'cvc'>;

export interface VaultAddress {
  id: string;
  label: string;
  fullName: string;
  email: string;
  phone: string;
  line1: string;
  line2: string;
  city: string;
  state: string;
  postalCode: string;
  country: string;
  createdAt: number;
  updatedAt: number;
}

export type VaultAddressInput = Omit<VaultAddress, 'id' | 'createdAt' | 'updatedAt'> & {
  id?: string;
};

export type InlineAutofillKind = 'password' | 'card' | 'address';

export interface InlineAutofillAnchorRect {
  x: number;
  top: number;
  y: number;
  width: number;
  height: number;
}

export interface InlineAutofillRequest {
  tabId: string;
  origin: string;
  kind: InlineAutofillKind;
  locked: boolean;
  initialized?: boolean;
  protectionMode?: VaultProtectionMode;
  anchorRect?: InlineAutofillAnchorRect;
  entries?: VaultEntrySummary[];
  cards?: VaultCardSummary[];
  addresses?: VaultAddress[];
}

export interface InlineAutofillResult {
  ok: boolean;
  kind?: InlineAutofillKind;
  reason?: string;
}

export type VaultEntrySummary = Omit<VaultEntry, 'password' | 'totpSecret'> & {
  hasTotp?: boolean;
};

export type VaultHelloUnavailableReason =
  | 'unsupported-os'
  | 'not-configured'
  | 'vault-uninitialized'
  | 'vault-v1-migration-required'
  | 'locked-out';

export interface VaultHelloStatus {
  available: boolean;
  enabled: boolean;
  biometricType?: 'windows-hello' | 'pin-or-credential' | 'none';
  unavailableReason?: VaultHelloUnavailableReason;
  clearOnLock?: boolean;
  hardwareBacked?: boolean;
}

export interface VaultStatus {
  initialized: boolean;
  unlocked: boolean;
  entryCount: number;
  usesSafeStorage: boolean;
  autoLockMinutes: number;
  failedAttempts?: number;
  lockedUntil?: number | null;
  helloAvailable?: boolean;
  helloEnabled?: boolean;
  protectionMode?: VaultProtectionMode;
  hasMasterPassword?: boolean;
  requireVerifyOnReveal?: boolean;
  cardsCount?: number;
  addressesCount?: number;
  passkeysCount?: number;
  notesCount?: number;
}

export interface VaultSetupModePayload {
  mode: Exclude<VaultProtectionMode, 'none'>;
  masterPassword?: string;
  enableHello?: boolean;
  requireVerifyOnReveal?: boolean;
}

export interface VaultSwitchModePayload {
  targetMode: Exclude<VaultProtectionMode, 'none'>;
  currentPassword?: string;
  newPassword?: string;
  enableHello?: boolean;
  requireVerifyOnReveal?: boolean;
}

export interface VaultModeActionResult {
  ok: boolean;
  status?: VaultStatus;
  recoveryKey?: string;
  error?: string;
}

export interface VaultImportResult {
  ok: boolean;
  imported: number;
  skipped: number;
  total: number;
  error?: string;
}

export interface VaultExportResult {
  ok: boolean;
  content?: string;
  count?: number;
  error?: string;
}

export interface VaultFillGeneratedResult {
  ok: boolean;
  password?: string;
  reason?: string;
}

export interface VaultPasswordPromptPayload {
  id: string;
  tabId: string;
  origin: string;
  title: string;
  username: string;
  passwordLength: number;
  mode: 'save' | 'update';
  existingId?: string | null;
  vaultInitialized: boolean;
  vaultUnlocked: boolean;
  protectionMode?: VaultProtectionMode;
}

export interface VaultAutofillStatePayload {
  tabId: string | null;
  origin: string | null;
  hasForm: boolean;
  locked: boolean;
  initialized: boolean;
  protectionMode?: VaultProtectionMode;
  hasAnyEntries?: boolean;
  entries: VaultEntrySummary[];
  autoFilled?: boolean;
  showPicker?: boolean;
}

export interface VaultCommitPromptResult {
  ok: boolean;
  action: 'saved' | 'updated' | 'unchanged' | 'missing' | 'mismatch';
  entry?: VaultEntrySummary;
}

export interface TotpCode {
  code: string;
  remainingSecs: number;
  period: number;
}

export interface VaultHealthIssue {
  entryId: string;
  title: string;
  origin: string;
  username: string;
  issue: 'weak' | 'reused' | 'old' | 'breached';
  detail?: string;
}

export interface VaultHealthReport {
  score: number;
  totalEntries: number;
  weakCount: number;
  shortCount: number;
  reusedCount: number;
  oldCount: number;
  missingTotpCount: number;
  weakIds: string[];
  shortIds?: string[];
  reusedIds: string[];
  oldIds: string[];
  totpEnabledCount?: number;
  issues?: VaultHealthIssue[];
}

export interface VaultBreachEntry {
  id: string;
  title: string;
  count: number;
}

export interface VaultBreachReport {
  checkedCount: number;
  breachedEntries: VaultBreachEntry[];
  checkedAt: number;
  error?: string;
}

export interface PasswordGenOptions {
  length?: number;
  symbols?: boolean;
  numbers?: boolean;
  uppercase?: boolean;
  lowercase?: boolean;
  excludeAmbiguous?: boolean;
  mode?: 'random' | 'passphrase';
  wordCount?: number;
  separator?: string;
  capitalize?: boolean;
  includeNumber?: boolean;
}

export interface BlockedRequestEvent {
  tabId?: string;
  url: string;
  resourceType: string;
  category: 'ad' | 'tracker' | 'cryptominer' | 'malware' | 'custom';
  ruleMatched: string;
  timestamp: number;
}

export interface SecurityAuditSummary {
  cspEnforced: boolean;
  sandboxEnabled: boolean;
  contextIsolation: boolean;
  nodeIntegrationDisabled: boolean;
  httpsOnly: boolean;
  antiFingerprint: boolean;
  shieldEnabled: boolean;
  vaultStatus: VaultStatus;
  smartscreenEnabled?: boolean;
  strictTrackingPrevention?: boolean;
  strictOriginIsolation?: boolean;
  ed25519KeyConfigured?: boolean;
  authenticodeSigned?: boolean;
  helloHardwareBacked?: boolean;
}

export type SecurityAudit = SecurityAuditSummary;

export type TunnelMode = 'off' | 'doh' | 'fast-dpi' | 'tor' | 'proxy';

export type TunnelConnectionState = 'off' | 'connecting' | 'connected' | 'error';

export interface TunnelConfig {
  mode: TunnelMode;
  autoConnectOnStart: boolean;
  dpiSplitSni: boolean;
  dpiChunkSize: number;
  blockLanInTor: boolean;
  torExitCountry?: string;
  customProxyUrl?: string;
  torBridges?: string[];
  torEphemeralPrivate?: boolean;
}

export interface TunnelStatus {
  mode: TunnelMode;
  state: TunnelConnectionState;
  proxyPort: number;
  torBootstrapPercent: number;
  torStatusText: string;
  activeConnections: number;
  bytesProxied: number;
  dohProvider: string;
  lastError?: string | null;
  dohEnabled?: boolean;
  dohCustomUrl?: string;
  dohQueriesTotal?: number;
  dohCacheHits?: number;
  dohLastLatencyMs?: number | null;
  blockedLeaks?: number;
  torCircuitGeneration?: number;
  torEngine?: string;
  dpiActive?: boolean;
  torExitCountry?: string;
  customProxyDisplay?: string;
  onionSupported?: boolean;
  firstPartyIsolation?: boolean;
  torBridges?: string[];
  torEphemeralPrivate?: boolean;
  quicDirect?: boolean;
}

export interface TunnelTestResult {
  ok: boolean;
  mode: TunnelMode;
  latencyMs?: number | null;
  dohOk: boolean;
  message: string;
  dohLatencyMs?: number | null;
  dohProvider?: string;
  proxyReachable?: boolean;
}

export interface SyncCollectionsConfig {
  bookmarks: boolean;
  settings: boolean;
  workspaces: boolean;
  readingList: boolean;
  history?: boolean;
  openTabs?: boolean;
  vault?: boolean;
}

export type SyncEntitySelection = SyncCollectionsConfig;

export interface SyncCounts {
  bookmarks: number;
  settings: number;
  workspaces: number;
  readingList: number;
}

export interface SyncStatus {
  configured: boolean;
  deviceId: string;
  namespaceId?: string | null;
  revision: number;
  collections: SyncCollectionsConfig;
  endpointUrl?: string | null;
  hasBearerToken: boolean;
  unauthenticatedEndpoint?: boolean;
  autoSyncEnabled?: boolean;
  lastSyncAt?: number | null;
  lastError?: string | null;
  syncing: boolean;
  tier?: 'tier1-spake2' | 'tier2-byoc' | 'tier3-byos';
  byocProvider?: 'onedrive' | 'icloud' | 'gdrive' | 'dropbox' | 's3' | 'webdav' | null;
  byocPath?: string | null;
  relayUrl?: string | null;
  relayAllowLoopbackHttp?: boolean;
  pairingRoomId?: string | null;
  pairingMode?: string | null;
  webdavUrl?: string | null;
  webdavUsername?: string | null;
  hasWebdavPassword?: boolean;
  hasWebdavToken?: boolean;
}

export interface SyncConfigPatch {
  collections?: Partial<SyncCollectionsConfig>;
  endpointUrl?: string | null;
  bearerToken?: string | null;
  autoSyncEnabled?: boolean;
}

export interface SyncSetupResult {
  ok: boolean;
  status: SyncStatus;
  recoverySecret?: string;
  error?: string;
}

export interface SyncOperationResult {
  ok: boolean;
  canceled?: boolean;
  revision: number;
  mergedCounts: SyncCounts;
  filePath?: string;
  error?: string;
  mode?: string;
  roomId?: string | null;
  status: SyncStatus;
}
