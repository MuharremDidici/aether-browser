import type { FormEvent, MutableRefObject } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { SyncCollectionsConfig } from '@shared/security-types';
import { clipboardAutoClear } from '../../../utils/clipboard';
import { isValidHttpsEndpointClient } from './syncConstants';
import {
  reportSyncError,
  resetDisconnectedSyncFields,
  type SyncActionBaseContext,
  type SyncDisconnectSetters,
} from './syncStatusHelpers';

interface UseSyncKeyActionsParams extends SyncActionBaseContext {
  api: AetherAPI;
  passphrase: string;
  passphraseLongEnough: boolean;
  recoveryInput: string;
  generatedSecret: string | null;
  bundlePassphrase: string;
  endpointUrl: string;
  bearerToken: string;
  copiedTimerRef: MutableRefObject<number | null>;
  disconnectSetters: SyncDisconnectSetters;
}

export function useSyncKeyActions(params: UseSyncKeyActionsParams) {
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
    passphrase,
    passphraseLongEnough,
    recoveryInput,
    generatedSecret,
    bundlePassphrase,
    endpointUrl,
    bearerToken,
    copiedTimerRef,
    disconnectSetters,
  } = params;

  const {
    setPassphrase,
    setRecoveryInput,
    setGeneratedSecret,
    setRevealSecret,
    setCopiedSecret,
    setBundlePassphrase,
    setBearerToken,
    setEndpointError,
  } = disconnectSetters;

  const handleSetupPassphrase = async (e: FormEvent) => {
    e.preventDefault();
    if (!passphraseLongEnough || busyRef.current) return;
    setBusy('setup');
    const reqSeq = ++statusSeqRef.current;
    try {
      const res = await api.sync.setupKey(passphrase, false);
      applySyncStatus(res.status, reqSeq);
      if (!mountedRef.current) return;
      if (res.ok) {
        setPassphrase('');
        setGeneratedSecret(res.recoverySecret ?? null);
        onSettingSaved?.();
        showToast(t('sync.setupSuccessToast'), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch (err) {
      reportSyncError(params, 'useSyncController.setupPassphrase', err);
    } finally {
      setBusy(null);
    }
  };

  const handleGenerateRecoverySecret = async () => {
    if (busyRef.current) return;
    setBusy('generate');
    const reqSeq = ++statusSeqRef.current;
    try {
      const res = await api.sync.setupKey('', true);
      applySyncStatus(res.status, reqSeq);
      if (!mountedRef.current) return;
      if (res.ok) {
        setGeneratedSecret(res.recoverySecret ?? null);
        setRevealSecret(true);
        onSettingSaved?.();
        showToast(t('sync.setupSuccessToast'), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch (err) {
      reportSyncError(params, 'useSyncController.generateRecoverySecret', err);
    } finally {
      setBusy(null);
    }
  };

  const handleUseRecoverySecret = async (e: FormEvent) => {
    e.preventDefault();
    const trimmed = recoveryInput.trim();
    if (!trimmed || busyRef.current) return;
    setBusy('recovery');
    const reqSeq = ++statusSeqRef.current;
    try {
      const res = await api.sync.setupKey(trimmed, true);
      applySyncStatus(res.status, reqSeq);
      if (!mountedRef.current) return;
      if (res.ok) {
        setRecoveryInput('');
        setGeneratedSecret(null);
        onSettingSaved?.();
        showToast(t('sync.setupSuccessToast'), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch (err) {
      reportSyncError(params, 'useSyncController.useRecoverySecret', err);
    } finally {
      setBusy(null);
    }
  };

  const handleCopySecret = async () => {
    if (!generatedSecret) return;
    try {
      const ok = await clipboardAutoClear(generatedSecret);
      if (!mountedRef.current) return;
      if (ok) {
        setCopiedSecret(true);
        showToast(t('sync.copiedSecret'), 'success');
        if (copiedTimerRef.current !== null) {
          window.clearTimeout(copiedTimerRef.current);
        }
        copiedTimerRef.current = window.setTimeout(() => {
          copiedTimerRef.current = null;
          if (mountedRef.current) setCopiedSecret(false);
        }, 1800);
      }
    } catch (err) {
      reportSyncError(params, 'useSyncController.copySecret', err);
    }
  };

  const handleToggleCollection = async (key: keyof SyncCollectionsConfig, enabled: boolean) => {
    if (busyRef.current) return;
    setBusy(`collection:${key}`);
    const reqSeq = ++statusSeqRef.current;
    try {
      const next = await api.sync.configure({
        collections: { [key]: enabled },
      });
      applySyncStatus(next, reqSeq);
      if (mountedRef.current) onSettingSaved?.();
    } catch (err) {
      reportSyncError(params, 'useSyncController.toggleCollection', err);
    } finally {
      setBusy(null);
    }
  };

  const handleToggleAutoSync = async (enabled: boolean) => {
    if (busyRef.current) return;
    setBusy('auto-sync');
    const reqSeq = ++statusSeqRef.current;
    try {
      const next = await api.sync.configure({ autoSyncEnabled: enabled });
      applySyncStatus(next, reqSeq);
      if (mountedRef.current) onSettingSaved?.();
    } catch (err) {
      reportSyncError(params, 'useSyncController.toggleAutoSync', err);
    } finally {
      setBusy(null);
    }
  };

  const handleExportBundle = async () => {
    if (busyRef.current) return;
    setBusy('export');
    const reqSeq = ++statusSeqRef.current;
    try {
      const res = await api.sync.exportBundle(
        '',
        bundlePassphrase.trim() ? bundlePassphrase : undefined
      );
      applySyncStatus(res.status, reqSeq);
      if (!mountedRef.current || res.canceled) return;
      if (res.ok) {
        setBundlePassphrase('');
        showToast(t('sync.bundleExportedToast', { rev: res.revision }), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch (err) {
      reportSyncError(params, 'useSyncController.exportBundle', err);
    } finally {
      setBusy(null);
    }
  };

  const handleImportBundle = async () => {
    if (busyRef.current) return;
    setBusy('import');
    const reqSeq = ++statusSeqRef.current;
    try {
      const res = await api.sync.importBundle(
        '',
        bundlePassphrase.trim() ? bundlePassphrase : undefined
      );
      applySyncStatus(res.status, reqSeq);
      if (!mountedRef.current || res.canceled) return;
      if (res.ok) {
        setBundlePassphrase('');
        showToast(t('sync.bundleImportedToast', { rev: res.revision }), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch (err) {
      reportSyncError(params, 'useSyncController.importBundle', err);
    } finally {
      setBusy(null);
    }
  };

  const handleSaveEndpoint = async (e: FormEvent) => {
    e.preventDefault();
    if (busyRef.current) return;
    const trimmedUrl = endpointUrl.trim();
    if (!isValidHttpsEndpointClient(trimmedUrl)) {
      setEndpointError(t('sync.endpointHttpsError'));
      return;
    }
    setEndpointError(null);
    setBusy('endpoint');
    const reqSeq = ++statusSeqRef.current;
    try {
      const next = await api.sync.configure({
        endpointUrl: trimmedUrl || null,
        ...(bearerToken.trim() ? { bearerToken: bearerToken.trim() } : {}),
      });
      applySyncStatus(next, reqSeq);
      if (!mountedRef.current) return;
      setBearerToken('');
      onSettingSaved?.();
    } catch (err) {
      reportSyncError(params, 'useSyncController.saveEndpoint', err, true);
      if (mountedRef.current) {
        setEndpointError(err instanceof Error ? err.message : t('common.actionFailed'));
      }
    } finally {
      setBusy(null);
    }
  };

  const handleRunSyncNow = async () => {
    if (busyRef.current) return;
    setBusy('run');
    const reqSeq = ++statusSeqRef.current;
    try {
      const res = await api.sync.runNow();
      applySyncStatus(res.status, reqSeq);
      if (!mountedRef.current) return;
      if (res.ok) {
        showToast(t('sync.syncSuccessToast', { rev: res.revision }), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch (err) {
      reportSyncError(params, 'useSyncController.runSyncNow', err);
    } finally {
      setBusy(null);
    }
  };

  const handleDisconnect = async () => {
    if (busyRef.current) return;
    setBusy('disconnect');
    const reqSeq = ++statusSeqRef.current;
    try {
      const next = await api.sync.disconnect(true);
      if (!mountedRef.current) return;
      // Route through applySyncStatus so a newer pushed status cannot be overwritten by a stale response.
      applySyncStatus(next, reqSeq);
      resetDisconnectedSyncFields(disconnectSetters);
      showToast(t('sync.disconnectedToast'), 'info');
    } catch (err) {
      reportSyncError(params, 'useSyncController.disconnect', err);
    } finally {
      setBusy(null);
    }
  };

  return {
    handleSetupPassphrase,
    handleGenerateRecoverySecret,
    handleUseRecoverySecret,
    handleCopySecret,
    handleToggleCollection,
    handleToggleAutoSync,
    handleExportBundle,
    handleImportBundle,
    handleSaveEndpoint,
    handleRunSyncNow,
    handleDisconnect,
  };
}
