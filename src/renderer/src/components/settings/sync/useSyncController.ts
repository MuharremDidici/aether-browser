import { type FormEvent, useEffect, useRef, useState } from 'react';
import type { ByocProvider, SyncTier } from '@shared/types';
import type { SyncCollectionsConfig, SyncStatus } from '@shared/security-types';
import { useApi, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { scorePasswordStrength } from '../../vault/vaultUtils';
import { clipboardAutoClear } from '../../../utils/clipboard';
import {
  DEFAULT_SYNC_STATUS,
  MIN_SYNC_PASSPHRASE_LENGTH,
  isValidHttpsEndpointClient,
  type ExtendedSyncCollectionsConfig,
} from './syncConstants';

export function useSyncController(onSettingSaved?: () => void) {
  const api = useApi();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [status, setStatus] = useState<SyncStatus>(DEFAULT_SYNC_STATUS);
  const [passphrase, setPassphrase] = useState('');
  const [recoveryInput, setRecoveryInput] = useState('');
  const [generatedSecret, setGeneratedSecret] = useState<string | null>(null);
  const [revealSecret, setRevealSecret] = useState(false);
  const [copiedSecret, setCopiedSecret] = useState(false);

  const [bundlePassphrase, setBundlePassphrase] = useState('');
  const [endpointUrl, setEndpointUrl] = useState('');
  const [bearerToken, setBearerToken] = useState('');
  const [endpointError, setEndpointError] = useState<string | null>(null);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [confirmDisconnect, setConfirmDisconnect] = useState(false);
  const [advancedOpen, setAdvancedOpen] = useState(false);
  const [selectedTier, setSelectedTier] = useState<SyncTier>('tier1-spake2');
  const [pairingCode, setPairingCode] = useState<string | null>(null);
  const [pairingExpiresAt, setPairingExpiresAt] = useState<number | null>(null);
  const [joinCodeInput, setJoinCodeInput] = useState('');
  const [byocProvider, setByocProvider] = useState<ByocProvider>('onedrive');
  const [byocPath, setByocPath] = useState('');
  const didInitAdvancedRef = useRef(false);

  useEffect(() => {
    let active = true;
    void api.sync
      .getStatus()
      .then((next) => {
        if (!active) return;
        setStatus(next);
        setEndpointUrl(next.endpointUrl ?? '');
        if (next.tier) setSelectedTier(next.tier);
        if (next.byocProvider) setByocProvider(next.byocProvider);
        const maybeByocPath = (next as SyncStatus & { byocPath?: string | null }).byocPath;
        if (typeof maybeByocPath === 'string') setByocPath(maybeByocPath);
        if (!didInitAdvancedRef.current) {
          didInitAdvancedRef.current = true;
          if (next.configured) {
            setAdvancedOpen(true);
          }
        }
      })
      .catch(() => {});

    const unsub = api.on.syncStatusUpdated((next) => {
      if (!active) return;
      setStatus(next);
      if (next.tier) setSelectedTier(next.tier);
      if (next.byocProvider) setByocProvider(next.byocProvider);
      const maybeByocPath = (next as SyncStatus & { byocPath?: string | null }).byocPath;
      if (typeof maybeByocPath === 'string') setByocPath(maybeByocPath);
      setEndpointUrl((prev) => (prev === '' && next.endpointUrl ? next.endpointUrl : prev));
    });
    return () => {
      active = false;
      unsub();
    };
  }, [api]);

  const strength = scorePasswordStrength(passphrase);
  const passphraseLongEnough = Array.from(passphrase).length >= MIN_SYNC_PASSPHRASE_LENGTH;

  const handleSetupPassphrase = async (e: FormEvent) => {
    e.preventDefault();
    if (!passphraseLongEnough || busyAction) return;
    setBusyAction('setup');
    try {
      const res = await api.sync.setupKey(passphrase, false);
      setStatus(res.status);
      if (res.ok) {
        setPassphrase('');
        setGeneratedSecret(res.recoverySecret ?? null);
        onSettingSaved?.();
        showToast(t('sync.setupSuccessToast'), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleGenerateRecoverySecret = async () => {
    if (busyAction) return;
    setBusyAction('generate');
    try {
      const res = await api.sync.setupKey('', true);
      setStatus(res.status);
      if (res.ok) {
        setGeneratedSecret(res.recoverySecret ?? null);
        setRevealSecret(true);
        onSettingSaved?.();
        showToast(t('sync.setupSuccessToast'), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleUseRecoverySecret = async (e: FormEvent) => {
    e.preventDefault();
    const trimmed = recoveryInput.trim();
    if (!trimmed || busyAction) return;
    setBusyAction('recovery');
    try {
      const res = await api.sync.setupKey(trimmed, true);
      setStatus(res.status);
      if (res.ok) {
        setRecoveryInput('');
        setGeneratedSecret(null);
        onSettingSaved?.();
        showToast(t('sync.setupSuccessToast'), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleCopySecret = async () => {
    if (!generatedSecret) return;
    const ok = await clipboardAutoClear(generatedSecret);
    if (ok) {
      setCopiedSecret(true);
      showToast(t('sync.copiedSecret'), 'success');
      window.setTimeout(() => setCopiedSecret(false), 1800);
    }
  };

  const handleToggleCollection = async (
    key: keyof ExtendedSyncCollectionsConfig,
    enabled: boolean
  ) => {
    try {
      const next = await api.sync.configure({
        collections: { [key]: enabled } as Partial<SyncCollectionsConfig>,
      });
      setStatus(next);
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleToggleAutoSync = async (enabled: boolean) => {
    try {
      const next = await api.sync.configure({ autoSyncEnabled: enabled });
      setStatus(next);
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleExportBundle = async () => {
    if (busyAction) return;
    setBusyAction('export');
    try {
      const res = await api.sync.exportBundle(
        '',
        bundlePassphrase.trim() ? bundlePassphrase : undefined
      );
      setStatus(res.status);
      if (res.canceled) return;
      if (res.ok) {
        setBundlePassphrase('');
        showToast(t('sync.bundleExportedToast', { rev: res.revision }), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleImportBundle = async () => {
    if (busyAction) return;
    setBusyAction('import');
    try {
      const res = await api.sync.importBundle(
        '',
        bundlePassphrase.trim() ? bundlePassphrase : undefined
      );
      setStatus(res.status);
      if (res.canceled) return;
      if (res.ok) {
        setBundlePassphrase('');
        showToast(t('sync.bundleImportedToast', { rev: res.revision }), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleSaveEndpoint = async (e: FormEvent) => {
    e.preventDefault();
    const trimmedUrl = endpointUrl.trim();
    if (!isValidHttpsEndpointClient(trimmedUrl)) {
      setEndpointError(t('sync.endpointHttpsError'));
      return;
    }
    setEndpointError(null);
    setBusyAction('endpoint');
    try {
      const next = await api.sync.configure({
        endpointUrl: trimmedUrl || null,
        ...(bearerToken.trim() ? { bearerToken: bearerToken.trim() } : {}),
      });
      setStatus(next);
      setBearerToken('');
      onSettingSaved?.();
    } catch (err) {
      const msg = err instanceof Error ? err.message : t('common.actionFailed');
      setEndpointError(msg);
      showToast(msg, 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleRunSyncNow = async () => {
    if (busyAction) return;
    setBusyAction('run');
    try {
      const res = await api.sync.runNow();
      setStatus(res.status);
      if (res.ok) {
        showToast(t('sync.syncSuccessToast', { rev: res.revision }), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleDisconnect = async () => {
    if (busyAction) return;
    setBusyAction('disconnect');
    try {
      const next = await api.sync.disconnect(true);
      setStatus(next);
      setGeneratedSecret(null);
      setPassphrase('');
      setRecoveryInput('');
      setEndpointUrl('');
      setBearerToken('');
      setPairingCode(null);
      setPairingExpiresAt(null);
      setJoinCodeInput('');
      setConfirmDisconnect(false);
      setAdvancedOpen(false);
      showToast(t('sync.disconnectedToast'), 'info');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleSelectTier = async (tier: SyncTier) => {
    setSelectedTier(tier);
    if (typeof api.sync.setTier !== 'function') return;
    try {
      const next = await api.sync.setTier(
        tier,
        tier === 'tier2-byoc'
          ? { byocProvider, byocPath: byocPath.trim() || undefined }
          : tier === 'tier3-byos'
            ? { endpointUrl: endpointUrl.trim() || undefined }
            : undefined
      );
      setStatus(next);
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleCreatePairing = async () => {
    if (busyAction || typeof api.sync.createPairing !== 'function') return;
    setBusyAction('create-pairing');
    try {
      const res = await api.sync.createPairing();
      if (res.ok && res.code) {
        setPairingCode(res.code);
        setPairingExpiresAt(res.expiresAt ?? null);
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleJoinPairing = async (e: FormEvent) => {
    e.preventDefault();
    const clean = joinCodeInput.trim().toUpperCase();
    if (!clean || busyAction || typeof api.sync.joinPairing !== 'function') return;
    setBusyAction('join-pairing');
    try {
      const res = await api.sync.joinPairing(clean);
      setStatus(res.status);
      if (res.ok) {
        setJoinCodeInput('');
        setPairingCode(null);
        showToast(t('sync.pairSuccessToast'), 'success');
        onSettingSaved?.();
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleApplyByoc = async () => {
    if (busyAction || typeof api.sync.setTier !== 'function') return;
    setBusyAction('byoc');
    try {
      const next = await api.sync.setTier('tier2-byoc', {
        byocProvider,
        byocPath: byocPath.trim() || undefined,
      });
      setStatus(next);
      onSettingSaved?.();
      showToast(t('settings.savedToast'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handlePickByocFolder = async () => {
    if (busyAction || typeof api.sync.byocPickFolder !== 'function') return;
    setBusyAction('byoc-pick');
    try {
      const res = await api.sync.byocPickFolder(byocPath.trim() || undefined);
      if (!res.canceled && res.path) {
        setByocPath(res.path);
        if (typeof api.sync.setTier === 'function') {
          const next = await api.sync.setTier('tier2-byoc', {
            byocProvider,
            byocPath: res.path,
          });
          setStatus(next);
        }
        onSettingSaved?.();
        showToast(t('settings.savedToast'), 'success');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleByocSyncNow = async () => {
    if (busyAction) return;
    setBusyAction('byoc-sync');
    try {
      const res =
        typeof api.sync.byocSyncNow === 'function'
          ? await api.sync.byocSyncNow(byocPath.trim() || undefined)
          : await api.sync.runNow();
      setStatus(res.status);
      if (res.ok) {
        showToast(t('sync.syncSuccessToast', { rev: res.revision }), 'success');
        onSettingSaved?.();
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const formattedLastSync = status.lastSyncAt
    ? t('sync.lastSyncLabel', { time: new Date(status.lastSyncAt).toLocaleString() })
    : t('sync.neverSynced');
  const hasSavedEndpoint = Boolean(status.endpointUrl && status.endpointUrl.trim().length > 0);
  const showUnauthenticatedWarning =
    Boolean(status.unauthenticatedEndpoint) || (hasSavedEndpoint && !status.hasBearerToken);

  return {
    status,
    passphrase,
    setPassphrase,
    recoveryInput,
    setRecoveryInput,
    generatedSecret,
    revealSecret,
    setRevealSecret,
    copiedSecret,
    bundlePassphrase,
    setBundlePassphrase,
    endpointUrl,
    setEndpointUrl,
    bearerToken,
    setBearerToken,
    endpointError,
    setEndpointError,
    busyAction,
    confirmDisconnect,
    setConfirmDisconnect,
    advancedOpen,
    setAdvancedOpen,
    selectedTier,
    pairingCode,
    pairingExpiresAt,
    joinCodeInput,
    setJoinCodeInput,
    byocProvider,
    setByocProvider,
    byocPath,
    setByocPath,
    strength,
    passphraseLongEnough,
    formattedLastSync,
    hasSavedEndpoint,
    showUnauthenticatedWarning,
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
    handleSelectTier,
    handleCreatePairing,
    handleJoinPairing,
    handleApplyByoc,
    handlePickByocFolder,
    handleByocSyncNow,
  };
}
