import type { FormEvent } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { ByocProvider, SyncTier } from '@shared/types';
import type { RelaySendTabItem } from './syncConstants';
import { reportSyncError, type SyncActionBaseContext } from './syncStatusHelpers';

interface UseSyncTierActionsParams extends SyncActionBaseContext {
  api: AetherAPI;
  endpointUrl: string;
  relayUrl: string;
  relayAllowLoopback: boolean;
  joinCodeInput: string;
  joinRoomIdInput: string;
  joinRoomTokenInput: string;
  sendTabUrl: string;
  sendTabTitle: string;
  byocProvider: ByocProvider;
  byocPath: string;
  webdavUrl: string;
  webdavUsername: string;
  webdavPassword: string;
  webdavToken: string;
  setSelectedTier: (tier: SyncTier) => void;
  setPairingCode: (val: string | null) => void;
  setPairingRoomId: (val: string | null) => void;
  setPairingRoomToken: (val: string | null) => void;
  setPairingMode: (val: string | null) => void;
  setPairingExpiresAt: (val: number | null) => void;
  setJoinCodeInput: (val: string) => void;
  setJoinRoomIdInput: (val: string) => void;
  setJoinRoomTokenInput: (val: string) => void;
  setSendTabUrl: (val: string) => void;
  setSendTabTitle: (val: string) => void;
  setSentTabs: (tabs: RelaySendTabItem[]) => void;
  setByocPath: (val: string) => void;
  setWebdavPassword: (val: string) => void;
  setWebdavToken: (val: string) => void;
}

export function useSyncTierActions(params: UseSyncTierActionsParams) {
  const {
    api,
    mountedRef,
    statusSeqRef,
    busyRef,
    setBusy,
    applySyncStatus,
    showToast,
    t,
    onSettingSaved,
    endpointUrl,
    relayUrl,
    relayAllowLoopback,
    joinCodeInput,
    joinRoomIdInput,
    joinRoomTokenInput,
    sendTabUrl,
    sendTabTitle,
    byocProvider,
    byocPath,
    webdavUrl,
    webdavUsername,
    webdavPassword,
    webdavToken,
    setSelectedTier,
    setPairingCode,
    setPairingRoomId,
    setPairingRoomToken,
    setPairingMode,
    setPairingExpiresAt,
    setJoinCodeInput,
    setJoinRoomIdInput,
    setJoinRoomTokenInput,
    setSendTabUrl,
    setSendTabTitle,
    setSentTabs,
    setByocPath,
    setWebdavPassword,
    setWebdavToken,
  } = params;

  const handleSelectTier = async (tier: SyncTier) => {
    if (busyRef.current) return;
    setSelectedTier(tier);
    if (typeof api.sync.setTier !== 'function') return;
    setBusy('select-tier');
    const reqSeq = ++statusSeqRef.current;
    try {
      const next = await api.sync.setTier(
        tier,
        tier === 'tier2-byoc'
          ? {
              byocProvider,
              ...(byocProvider === 'webdav'
                ? {
                    webdavUrl: webdavUrl.trim() || null,
                    webdavUsername: webdavUsername.trim() || null,
                  }
                : { byocPath: byocPath.trim() || undefined }),
            }
          : tier === 'tier3-byos'
            ? { endpointUrl: endpointUrl.trim() || undefined }
            : {
                relayUrl: relayUrl.trim() || null,
                relayAllowLoopbackHttp: relayAllowLoopback,
              }
      );
      applySyncStatus(next, reqSeq);
      if (mountedRef.current) onSettingSaved?.();
    } catch (err) {
      reportSyncError(params, 'useSyncController.selectTier', err);
    } finally {
      setBusy(null);
    }
  };

  const handleSaveRelay = async () => {
    if (busyRef.current || typeof api.sync.setTier !== 'function') return;
    setBusy('relay-save');
    const reqSeq = ++statusSeqRef.current;
    try {
      const next = await api.sync.setTier('tier1-spake2', {
        relayUrl: relayUrl.trim() || null,
        relayAllowLoopbackHttp: relayAllowLoopback,
      });
      applySyncStatus(next, reqSeq);
      if (!mountedRef.current) return;
      onSettingSaved?.();
      showToast(t('settings.savedToast'), 'success');
    } catch (err) {
      reportSyncError(params, 'useSyncController.saveRelay', err, true);
    } finally {
      setBusy(null);
    }
  };

  const handleCreatePairing = async () => {
    if (busyRef.current || typeof api.sync.createPairing !== 'function') return;
    setBusy('create-pairing');
    const reqSeq = ++statusSeqRef.current;
    try {
      const res = await api.sync.createPairing(
        relayUrl.trim()
          ? { relayUrl: relayUrl.trim(), allowLoopbackHttp: relayAllowLoopback }
          : undefined
      );
      if (!mountedRef.current) return;
      const code = res.pairingSecret ?? res.recoverySecret ?? res.code ?? res.pairingCode;
      if (res.ok && code) {
        setPairingCode(code);
        setPairingRoomId(res.roomId ?? null);
        setPairingRoomToken(res.roomToken ?? null);
        setPairingMode(res.mode ?? null);
        setPairingExpiresAt(res.expiresAt ?? res.expiresAtMs ?? null);
        if (res.status) applySyncStatus(res.status, reqSeq);
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch (err) {
      reportSyncError(params, 'useSyncController.createPairing', err, true);
    } finally {
      setBusy(null);
    }
  };

  const handleJoinPairing = async (e: FormEvent) => {
    e.preventDefault();
    const clean = joinCodeInput.trim();
    if (!clean || busyRef.current || typeof api.sync.joinPairing !== 'function') return;
    setBusy('join-pairing');
    const reqSeq = ++statusSeqRef.current;
    try {
      const payload =
        relayUrl.trim() || joinRoomIdInput.trim() || joinRoomTokenInput.trim()
          ? {
              code: clean,
              pairingSecret: clean,
              ...(joinRoomIdInput.trim() ? { roomId: joinRoomIdInput.trim() } : {}),
              ...(joinRoomTokenInput.trim() ? { roomToken: joinRoomTokenInput.trim() } : {}),
              ...(relayUrl.trim()
                ? { relayUrl: relayUrl.trim(), allowLoopbackHttp: relayAllowLoopback }
                : {}),
            }
          : clean;
      const res = await api.sync.joinPairing(payload);
      if (res.status) applySyncStatus(res.status, reqSeq);
      if (!mountedRef.current) return;
      if (res.ok) {
        setJoinCodeInput('');
        setJoinRoomIdInput('');
        setJoinRoomTokenInput('');
        setPairingCode(null);
        setPairingRoomToken(null);
        setPairingRoomId(res.roomId ?? null);
        setPairingMode(res.mode ?? null);
        showToast(t('sync.pairSuccessToast'), 'success');
        onSettingSaved?.();
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch (err) {
      reportSyncError(params, 'useSyncController.joinPairing', err, true);
    } finally {
      setBusy(null);
    }
  };

  const handleSendTab = async (e: FormEvent) => {
    e.preventDefault();
    if (busyRef.current || !sendTabUrl.trim()) return;
    if (typeof api.sync.sendTab !== 'function') {
      showToast(t('sync.sendTabUnavailable'), 'error');
      return;
    }
    setBusy('send-tab');
    try {
      const res = await api.sync.sendTab({
        url: sendTabUrl.trim(),
        title: sendTabTitle.trim() || undefined,
      });
      if (!mountedRef.current) return;
      if (res.ok) {
        setSendTabUrl('');
        setSendTabTitle('');
        showToast(t('sync.sendTabSuccess'), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch (err) {
      reportSyncError(params, 'useSyncController.sendTab', err, true);
    } finally {
      setBusy(null);
    }
  };

  const handlePollSentTabs = async () => {
    if (busyRef.current) return;
    if (typeof api.sync.pollSentTabs !== 'function') {
      showToast(t('sync.sendTabUnavailable'), 'error');
      return;
    }
    setBusy('poll-tabs');
    try {
      const res = await api.sync.pollSentTabs({ consume: false, openInTabs: false });
      if (!mountedRef.current) return;
      if (res.ok) {
        setSentTabs(res.items ?? []);
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch (err) {
      reportSyncError(params, 'useSyncController.pollSentTabs', err, true);
    } finally {
      setBusy(null);
    }
  };

  const handleApplyByoc = async () => {
    if (busyRef.current || typeof api.sync.setTier !== 'function') return;
    setBusy('byoc');
    const reqSeq = ++statusSeqRef.current;
    try {
      const cfg =
        byocProvider === 'webdav'
          ? {
              byocProvider,
              webdavUrl: webdavUrl.trim() || null,
              webdavUsername: webdavUsername.trim() || null,
              ...(webdavPassword.trim() ? { webdavPassword: webdavPassword.trim() } : {}),
              ...(webdavToken.trim() ? { webdavToken: webdavToken.trim() } : {}),
            }
          : {
              byocProvider,
              byocPath: byocPath.trim() || undefined,
            };
      const next = await api.sync.setTier('tier2-byoc', cfg);
      applySyncStatus(next, reqSeq);
      if (!mountedRef.current) return;
      setWebdavPassword('');
      setWebdavToken('');
      onSettingSaved?.();
      showToast(t('settings.savedToast'), 'success');
    } catch (err) {
      reportSyncError(params, 'useSyncController.applyByoc', err, true);
    } finally {
      setBusy(null);
    }
  };

  const handlePickByocFolder = async () => {
    if (busyRef.current || typeof api.sync.byocPickFolder !== 'function') return;
    setBusy('byoc-pick');
    try {
      const res = await api.sync.byocPickFolder(byocPath.trim() || undefined);
      if (!mountedRef.current) return;
      if (!res.canceled && res.path) {
        setByocPath(res.path);
        if (typeof api.sync.setTier === 'function') {
          // Allocate sequence only after the OS dialog resolves so push updates arriving
          // while the dialog is open neither get dropped nor invalidate the post-dialog save.
          const reqSeq = ++statusSeqRef.current;
          const next = await api.sync.setTier('tier2-byoc', {
            byocProvider,
            byocPath: res.path,
          });
          applySyncStatus(next, reqSeq);
        }
        if (!mountedRef.current) return;
        onSettingSaved?.();
        showToast(t('settings.savedToast'), 'success');
      }
    } catch (err) {
      reportSyncError(params, 'useSyncController.pickByocFolder', err);
    } finally {
      setBusy(null);
    }
  };

  const handleByocSyncNow = async () => {
    if (busyRef.current) return;
    setBusy('byoc-sync');
    const reqSeq = ++statusSeqRef.current;
    try {
      const res =
        typeof api.sync.byocSyncNow === 'function'
          ? await api.sync.byocSyncNow(
              byocProvider === 'webdav'
                ? webdavUrl.trim() || undefined
                : byocPath.trim() || undefined
            )
          : await api.sync.runNow();
      applySyncStatus(res.status, reqSeq);
      if (!mountedRef.current) return;
      if (res.ok) {
        showToast(t('sync.syncSuccessToast', { rev: res.revision }), 'success');
        onSettingSaved?.();
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch (err) {
      reportSyncError(params, 'useSyncController.byocSyncNow', err);
    } finally {
      setBusy(null);
    }
  };

  return {
    handleSelectTier,
    handleSaveRelay,
    handleCreatePairing,
    handleJoinPairing,
    handleSendTab,
    handlePollSentTabs,
    handleApplyByoc,
    handlePickByocFolder,
    handleByocSyncNow,
  };
}
