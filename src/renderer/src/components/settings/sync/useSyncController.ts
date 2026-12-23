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
  type ExtendedSyncBridge,
  type ExtendedSyncCollectionsConfig,
  type ExtendedSyncStatus,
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
  const [pairingRoomId, setPairingRoomId] = useState<string | null>(null);
  const [pairingMode, setPairingMode] = useState<string | null>(null);
  const [pairingExpiresAt, setPairingExpiresAt] = useState<number | null>(null);
  const [joinCodeInput, setJoinCodeInput] = useState('');
  const [joinRoomIdInput, setJoinRoomIdInput] = useState('');
  const [relayUrl, setRelayUrl] = useState('');
  const [relayAllowLoopback, setRelayAllowLoopback] = useState(false);
  const [byocProvider, setByocProvider] = useState<ByocProvider>('onedrive');
  const [byocPath, setByocPath] = useState('');
  const [webdavUrl, setWebdavUrl] = useState('');
  const [webdavUsername, setWebdavUsername] = useState('');
  const [webdavPassword, setWebdavPassword] = useState('');
  const [webdavToken, setWebdavToken] = useState('');
  const didInitAdvancedRef = useRef(false);

  const applyExtendedStatus = (next: ExtendedSyncStatus) => {
    setStatus(next);
    if (next.tier) setSelectedTier(next.tier);
    if (next.byocProvider) setByocProvider(next.byocProvider);
    if (typeof next.byocPath === 'string') setByocPath(next.byocPath);
    if (typeof next.relayUrl === 'string') setRelayUrl(next.relayUrl);
    if (typeof next.relayAllowLoopbackHttp === 'boolean') {
      setRelayAllowLoopback(next.relayAllowLoopbackHttp);
    }
    if (typeof next.pairingRoomId === 'string') {
      setPairingRoomId(next.pairingRoomId);
    } else if (next.pairingRoomId === null) {
      setPairingRoomId(null);
    }
    if (typeof next.pairingMode === 'string') setPairingMode(next.pairingMode);
    if (typeof next.webdavUrl === 'string') setWebdavUrl(next.webdavUrl);
    if (typeof next.webdavUsername === 'string') setWebdavUsername(next.webdavUsername);
  };

  useEffect(() => {
    let active = true;
    void api.sync
      .getStatus()
      .then((next) => {
        if (!active) return;
        applyExtendedStatus(next as ExtendedSyncStatus);
        setEndpointUrl(next.endpointUrl ?? '');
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
      applyExtendedStatus(next as ExtendedSyncStatus);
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
      setPairingRoomId(null);
      setPairingMode(null);
      setPairingExpiresAt(null);
      setJoinCodeInput('');
      setJoinRoomIdInput('');
      setRelayUrl('');
      setRelayAllowLoopback(false);
      setWebdavUrl('');
      setWebdavUsername('');
      setWebdavPassword('');
      setWebdavToken('');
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
    const bridge = api.sync as ExtendedSyncBridge;
    if (typeof bridge.setTier !== 'function') return;
    try {
      const next = await bridge.setTier(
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
      applyExtendedStatus(next);
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleCreatePairing = async () => {
    const bridge = api.sync as ExtendedSyncBridge;
    if (busyAction || typeof bridge.createPairing !== 'function') return;
    setBusyAction('create-pairing');
    try {
      const res = await bridge.createPairing(
        relayUrl.trim()
          ? { relayUrl: relayUrl.trim(), allowLoopbackHttp: relayAllowLoopback }
          : undefined
      );
      const code = res.code ?? res.pairingCode;
      if (res.ok && code) {
        setPairingCode(code);
        setPairingRoomId(res.roomId ?? null);
        setPairingMode(res.mode ?? null);
        setPairingExpiresAt(res.expiresAt ?? res.expiresAtMs ?? null);
        if (res.status) applyExtendedStatus(res.status);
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
    const bridge = api.sync as ExtendedSyncBridge;
    if (!clean || busyAction || typeof bridge.joinPairing !== 'function') return;
    setBusyAction('join-pairing');
    try {
      const payload =
        relayUrl.trim() || joinRoomIdInput.trim()
          ? {
              code: clean,
              ...(joinRoomIdInput.trim() ? { roomId: joinRoomIdInput.trim() } : {}),
              ...(relayUrl.trim()
                ? { relayUrl: relayUrl.trim(), allowLoopbackHttp: relayAllowLoopback }
                : {}),
            }
          : clean;
      const res = await bridge.joinPairing(payload);
      applyExtendedStatus(res.status);
      if (res.ok) {
        setJoinCodeInput('');
        setJoinRoomIdInput('');
        setPairingCode(null);
        setPairingRoomId(res.roomId ?? null);
        setPairingMode(res.mode ?? null);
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
    const bridge = api.sync as ExtendedSyncBridge;
    if (busyAction || typeof bridge.setTier !== 'function') return;
    setBusyAction('byoc');
    try {
      const cfg =
        byocProvider === 'webdav'
          ? {
              byocProvider,
              webdavUrl: (webdavUrl.trim() || byocPath.trim()) || null,
              webdavUsername: webdavUsername.trim() || null,
              ...(webdavPassword.trim() ? { webdavPassword: webdavPassword.trim() } : {}),
              ...(webdavToken.trim() ? { webdavToken: webdavToken.trim() } : {}),
            }
          : {
              byocProvider,
              byocPath: byocPath.trim() || undefined,
            };
      const next = await bridge.setTier('tier2-byoc', cfg);
      applyExtendedStatus(next);
      setWebdavPassword('');
      setWebdavToken('');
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
          ? await api.sync.byocSyncNow(
              byocProvider === 'webdav'
                ? (webdavUrl.trim() || byocPath.trim() || undefined)
                : byocPath.trim() || undefined
            )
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
    pairingRoomId,
    pairingMode,
    pairingExpiresAt,
    joinCodeInput,
    setJoinCodeInput,
    joinRoomIdInput,
    setJoinRoomIdInput,
    relayUrl,
    setRelayUrl,
    relayAllowLoopback,
    setRelayAllowLoopback,
    byocProvider,
    setByocProvider,
    byocPath,
    setByocPath,
    webdavUrl,
    setWebdavUrl,
    webdavUsername,
    setWebdavUsername,
    webdavPassword,
    setWebdavPassword,
    webdavToken,
    setWebdavToken,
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
