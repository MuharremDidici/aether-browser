import type { Session, WebContents } from 'electron';

/**
 * Security & Privacy types and the ISecurityManager interface
 * shared between core-engine (src/main/) and security-shield (src/main/security/).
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
  customWhitelist: string[];
  customBlocklist: string[];
}

export interface ShieldStats {
  totalBlocked: number;
  adBlockCount: number;
  trackerBlockCount: number;
  cryptominerBlockCount: number;
  malwareBlockCount: number;
  httpsUpgrades: number;
  trackingParamsStripped: number;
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

export interface VaultEntry {
  id: string;
  title: string;
  origin: string;
  username: string;
  password: string;
  notes?: string;
  createdAt: number;
  updatedAt: number;
  lastUsedAt?: number;
}

export type VaultEntrySummary = Omit<VaultEntry, 'password'>;

export interface VaultStatus {
  initialized: boolean;
  unlocked: boolean;
  entryCount: number;
  usesSafeStorage: boolean;
  autoLockMinutes: number;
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
}

/**
 * Contract implemented by `src/main/security/index.ts` (owned by security-shield)
 * and consumed by `src/main/index.ts` and `src/main/ipc-handlers.ts`.
 */
export interface ISecurityManager {
  initialize(): Promise<void>;
  attachToSession(ses: Session, partition?: string): void;
  attachToWebContents(contents: WebContents, tabId: string): void;
  detachTab(tabId: string): void;

  // Shield configuration & stats
  getShieldConfig(): ShieldConfig;
  updateShieldConfig(partial: Partial<ShieldConfig>): ShieldConfig;
  toggleSiteWhitelist(origin: string): boolean;
  getShieldStats(): ShieldStats;
  resetShieldStats(): void;

  // Site security & permissions
  getSiteSecurityInfo(url: string, tabId?: string): SiteSecurityInfo;
  getPermissions(origin?: string): SitePermissionRecord[];
  setPermission(origin: string, permission: PermissionType, decision: PermissionDecision): void;
  clearPermissions(origin?: string): void;

  // Encrypted Password Vault
  getVaultStatus(): VaultStatus;
  setupVault(masterPassword: string): Promise<boolean>;
  unlockVault(masterPassword: string): Promise<boolean>;
  lockVault(): void;
  listVaultEntries(origin?: string): VaultEntrySummary[];
  getVaultEntry(id: string): VaultEntry | null;
  saveVaultEntry(entry: Omit<VaultEntry, 'id' | 'createdAt' | 'updatedAt'> & { id?: string }): Promise<VaultEntrySummary>;
  deleteVaultEntry(id: string): Promise<boolean>;
  generatePassword(length?: number, options?: { symbols?: boolean; numbers?: boolean; uppercase?: boolean }): string;

  // Privacy & Cleanup
  clearBrowsingData(options: {
    cookies?: boolean;
    cache?: boolean;
    storage?: boolean;
    partition?: string;
  }): Promise<void>;

  // URL sanitization & protocol validation
  isUrlAllowed(url: string): boolean;
  sanitizeUrl(rawUrl: string): string;

  // Optional callback for blocked events
  onBlockedRequest?(listener: (event: BlockedRequestEvent) => void): () => void;

  // Audit & shutdown
  getAuditSummary(): SecurityAuditSummary;
  dispose(): Promise<void>;
}
