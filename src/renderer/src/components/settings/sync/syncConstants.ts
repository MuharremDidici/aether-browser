import type { ByocProvider } from '@shared/types';
import type { SyncCollectionsConfig, SyncStatus } from '@shared/security-types';

export type ExtendedSyncCollectionsConfig = SyncCollectionsConfig & {
  history?: boolean;
  openTabs?: boolean;
  vault?: boolean;
};

export type ExtendedSyncStatus = SyncStatus & {
  byocPath?: string | null;
  relayUrl?: string | null;
  relayAllowLoopbackHttp?: boolean;
  pairingRoomId?: string | null;
  pairingMode?: string | null;
  webdavUrl?: string | null;
  webdavUsername?: string | null;
  hasWebdavPassword?: boolean;
  hasWebdavToken?: boolean;
};

export interface ExtendedSetTierConfig {
  byocProvider?: ByocProvider;
  byocPath?: string;
  endpointUrl?: string;
  relayUrl?: string | null;
  relayAllowLoopbackHttp?: boolean;
  webdavUrl?: string | null;
  webdavUsername?: string | null;
  webdavPassword?: string | null;
  webdavToken?: string | null;
}

export interface RelaySendTabItem {
  id: string;
  url: string;
  title: string;
  senderDeviceId?: string;
  targetDeviceId?: string | null;
  sentAtMs?: number;
}

export interface ExtendedSyncPairingResult {
  ok: boolean;
  code?: string;
  pairingCode?: string;
  pairingSecret?: string;
  recoverySecret?: string;
  roomId?: string | null;
  roomToken?: string | null;
  relayUrl?: string | null;
  expiresAt?: number | null;
  expiresAtMs?: number | null;
  mode?: string;
  error?: string;
  status?: ExtendedSyncStatus;
}

export interface ExtendedSyncBridge {
  createPairing?(opts?: {
    relayUrl?: string;
    allowLoopbackHttp?: boolean;
    ttlSecs?: number;
  }): Promise<ExtendedSyncPairingResult>;
  joinPairing?(
    codeOrOpts:
      | string
      | {
          code: string;
          pairingSecret?: string;
          roomId?: string;
          roomToken?: string;
          relayUrl?: string;
          allowLoopbackHttp?: boolean;
        }
  ): Promise<{
    ok: boolean;
    error?: string;
    status: ExtendedSyncStatus;
    mode?: string;
    roomId?: string | null;
  }>;
  setTier?(
    tier: 'tier1-spake2' | 'tier2-byoc' | 'tier3-byos',
    config?: ExtendedSetTierConfig
  ): Promise<ExtendedSyncStatus>;
  sendTab?(payload: {
    url: string;
    title?: string;
    targetDeviceId?: string;
    targetWorkspaceId?: string;
  }): Promise<{ ok: boolean; id?: string; seq?: number; error?: string }>;
  pollSentTabs?(opts?: {
    sinceSeq?: number;
    consume?: boolean;
    openInTabs?: boolean;
  }): Promise<{ ok: boolean; items?: RelaySendTabItem[]; error?: string }>;
}

export const DEFAULT_SYNC_STATUS: SyncStatus = {
  configured: false,
  deviceId: '',
  namespaceId: null,
  revision: 0,
  collections: {
    bookmarks: true,
    settings: true,
    workspaces: true,
    readingList: true,
  },
  endpointUrl: null,
  hasBearerToken: false,
  unauthenticatedEndpoint: false,
  autoSyncEnabled: false,
  lastSyncAt: null,
  lastError: null,
  syncing: false,
};

export const MIN_SYNC_PASSPHRASE_LENGTH = 12;

export const BYOC_PROVIDERS: ReadonlyArray<{ id: ByocProvider; label: string }> = [
  { id: 'onedrive', label: 'OneDrive' },
  { id: 'icloud', label: 'iCloud Drive' },
  { id: 'gdrive', label: 'Google Drive' },
  { id: 'dropbox', label: 'Dropbox' },
  { id: 'webdav', label: 'WebDAV' },
];

export function isValidHttpsEndpointClient(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return true;
  if (/[\s\x00-\x1f]/.test(trimmed)) return false;
  try {
    const u = new URL(trimmed);
    if (u.protocol !== 'https:') return false;
    if (u.username || u.password) return false;
    const host = u.hostname.toLowerCase();
    if (!host) return false;
    if (
      host === 'localhost' ||
      host.endsWith('.localhost') ||
      host.endsWith('.local') ||
      host.endsWith('.internal')
    ) {
      return false;
    }
    return true;
  } catch {
    return false;
  }
}
