import type { MutableRefObject } from 'react';
import type { ByocProvider, SyncTier } from '@shared/types';
import type { SyncStatus } from '@shared/security-types';
import type { ToastTone } from '../../../store/types';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import type { RelaySendTabItem } from './syncConstants';

export type TranslateFn = (key: string, params?: Record<string, string | number>) => string;
export type ShowToastFn = (message: string, tone?: ToastTone) => void;

export interface SyncStatusSetters {
  setStatus: (next: SyncStatus) => void;
  setSelectedTier: (tier: SyncTier) => void;
  setByocProvider: (provider: ByocProvider) => void;
  setByocPath: (path: string) => void;
  setRelayUrl: (url: string) => void;
  setRelayAllowLoopback: (allow: boolean) => void;
  setPairingRoomId: (roomId: string | null) => void;
  setPairingMode: (mode: string | null) => void;
  setWebdavUrl: (url: string) => void;
  setWebdavUsername: (username: string) => void;
  setHasWebdavPassword: (has: boolean) => void;
  setHasWebdavToken: (has: boolean) => void;
}

export interface SyncDisconnectSetters extends SyncStatusSetters {
  setGeneratedSecret: (secret: string | null) => void;
  setRevealSecret: (reveal: boolean) => void;
  setCopiedSecret: (copied: boolean) => void;
  setPassphrase: (val: string) => void;
  setRecoveryInput: (val: string) => void;
  setBundlePassphrase: (val: string) => void;
  setEndpointUrl: (val: string) => void;
  setBearerToken: (val: string) => void;
  setEndpointError: (val: string | null) => void;
  setPairingCode: (val: string | null) => void;
  setPairingRoomToken: (val: string | null) => void;
  setPairingExpiresAt: (val: number | null) => void;
  setJoinCodeInput: (val: string) => void;
  setJoinRoomIdInput: (val: string) => void;
  setJoinRoomTokenInput: (val: string) => void;
  setSendTabUrl: (val: string) => void;
  setSendTabTitle: (val: string) => void;
  setSentTabs: (tabs: RelaySendTabItem[]) => void;
  setWebdavPassword: (val: string) => void;
  setWebdavToken: (val: string) => void;
  setConfirmDisconnect: (confirm: boolean) => void;
  setAdvancedOpen: (open: boolean) => void;
}

export interface SyncActionBaseContext {
  mountedRef: MutableRefObject<boolean>;
  statusSeqRef: MutableRefObject<number>;
  busyRef: MutableRefObject<string | null>;
  setBusy: (action: string | null) => void;
  applySyncStatus: (next: SyncStatus, seq?: number) => boolean;
  showToast: ShowToastFn;
  t: TranslateFn;
  onSettingSaved?: () => void;
}

export function applySyncStatusFields(next: SyncStatus, setters: SyncStatusSetters): void {
  setters.setStatus(next);
  if (next.tier) {
    setters.setSelectedTier(next.tier);
  } else if (next.endpointUrl && !next.relayUrl && !next.byocPath && !next.webdavUrl) {
    setters.setSelectedTier('tier3-byos');
  }
  if (next.byocProvider) setters.setByocProvider(next.byocProvider);
  if (typeof next.byocPath === 'string') setters.setByocPath(next.byocPath);
  if (typeof next.relayUrl === 'string') setters.setRelayUrl(next.relayUrl);
  if (typeof next.relayAllowLoopbackHttp === 'boolean') {
    setters.setRelayAllowLoopback(next.relayAllowLoopbackHttp);
  }
  if (typeof next.pairingRoomId === 'string') {
    setters.setPairingRoomId(next.pairingRoomId);
  } else if (next.pairingRoomId === null) {
    setters.setPairingRoomId(null);
  }
  if (typeof next.pairingMode === 'string') {
    setters.setPairingMode(next.pairingMode);
  } else if (next.pairingMode === null) {
    setters.setPairingMode(null);
  }
  if (typeof next.webdavUrl === 'string') setters.setWebdavUrl(next.webdavUrl);
  if (typeof next.webdavUsername === 'string') setters.setWebdavUsername(next.webdavUsername);
  if (typeof next.hasWebdavPassword === 'boolean') {
    setters.setHasWebdavPassword(next.hasWebdavPassword);
  }
  if (typeof next.hasWebdavToken === 'boolean') setters.setHasWebdavToken(next.hasWebdavToken);
}

export function resetDisconnectedSyncFields(setters: SyncDisconnectSetters): void {
  setters.setGeneratedSecret(null);
  setters.setRevealSecret(false);
  setters.setCopiedSecret(false);
  setters.setPassphrase('');
  setters.setRecoveryInput('');
  setters.setBundlePassphrase('');
  setters.setEndpointUrl('');
  setters.setBearerToken('');
  setters.setEndpointError(null);
  setters.setSelectedTier('tier1-spake2');
  setters.setPairingCode(null);
  setters.setPairingRoomId(null);
  setters.setPairingRoomToken(null);
  setters.setPairingMode(null);
  setters.setPairingExpiresAt(null);
  setters.setJoinCodeInput('');
  setters.setJoinRoomIdInput('');
  setters.setJoinRoomTokenInput('');
  setters.setRelayUrl('');
  setters.setRelayAllowLoopback(false);
  setters.setSendTabUrl('');
  setters.setSendTabTitle('');
  setters.setSentTabs([]);
  setters.setByocProvider('onedrive');
  setters.setByocPath('');
  setters.setWebdavUrl('');
  setters.setWebdavUsername('');
  setters.setWebdavPassword('');
  setters.setWebdavToken('');
  setters.setHasWebdavPassword(false);
  setters.setHasWebdavToken(false);
  setters.setConfirmDisconnect(false);
  setters.setAdvancedOpen(false);
}

export function reportSyncError(
  ctx: Pick<SyncActionBaseContext, 'mountedRef' | 'showToast' | 't'>,
  label: string,
  err: unknown,
  useErrorMessage = false
): void {
  logIgnoredError(label, err);
  if (!ctx.mountedRef.current) return;
  const msg =
    useErrorMessage && err instanceof Error ? err.message : ctx.t('common.actionFailed');
  ctx.showToast(msg, 'error');
}
