import type { ByocProvider } from '@shared/types';
import type { SyncCollectionsConfig, SyncStatus } from '@shared/security-types';

export type ExtendedSyncCollectionsConfig = SyncCollectionsConfig & {
  history?: boolean;
  openTabs?: boolean;
  vault?: boolean;
};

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
  { id: 's3', label: 'S3' },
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
