export type {
  TunnelConfig,
  TunnelConnectionState,
  TunnelMode,
  TunnelStatus,
  TunnelTestResult,
} from '../security-types';

export type SyncTier = 'tier1-spake2' | 'tier2-byoc' | 'tier3-byos';
export type ByocProvider = 'onedrive' | 'icloud' | 'gdrive' | 'dropbox' | 's3' | 'webdav';

export interface SyncPairingResult {
  ok: boolean;
  code?: string;
  expiresAt?: number;
  error?: string;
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
