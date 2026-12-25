import { type FormEvent, useEffect, useRef, useState } from 'react';
import type { ByocProvider, SyncTier } from '@shared/types';
import type { SyncCollectionsConfig, SyncStatus } from '@shared/security-types';
import { useApi, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { scorePasswordStrength } from '../../vault/vaultUtils';
import { clipboardAutoClear } from '../../../utils/clipboard';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import {
  DEFAULT_SYNC_STATUS,
  MIN_SYNC_PASSPHRASE_LENGTH,
  isValidHttpsEndpointClient,
  type RelaySendTabItem,
} from './syncConstants';

export function useSyncController(onSettingSaved?: () => void) {
  const api = useApi();
  const { showToast } = useToast();
  const { t, lang } = useI18n();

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

  // Unified Tier 1 Relay v2 / Tier 2 BYOC & WebDAV / Tier 3 BYOS state
  const [selectedTier, setSelectedTier] = useState<SyncTier>('tier1-spake2');
  const [pairingCode, setPairingCode] = useState<string | null>(null);
  const [pairingRoomId, setPairingRoomId] = useState<string | null>(null);
  const [pairingRoomToken, setPairingRoomToken] = useState<string | null>(null);
  const [pairingMode, setPairingMode] = useState<string | null>(null);
  const [pairingExpiresAt, setPairingExpiresAt] = useState<number | null>(null);
  const [joinCodeInput, setJoinCodeInput] = useState('');
  const [joinRoomIdInput, setJoinRoomIdInput] = useState('');
  const [joinRoomTokenInput, setJoinRoomTokenInput] = useState('');
  const [relayUrl, setRelayUrl] = useState('');
  const [relayAllowLoopback, setRelayAllowLoopback] = useState(false);
  const [sendTabUrl, setSendTabUrl] = useState('');
  const [sendTabTitle, setSendTabTitle] = useState('');
  const [sentTabs, setSentTabs] = useState<RelaySendTabItem[]>([]);
  const [byocProvider, setByocProvider] = useState<ByocProvider>('onedrive');
  const [byocPath, setByocPath] = useState('');
  const [webdavUrl, setWebdavUrl] = useState('');
  const [webdavUsername, setWebdavUsername] = useState('');
  const [webdavPassword, setWebdavPassword] = useState('');
  const [webdavToken, setWebdavToken] = useState('');
  const [hasWebdavPassword, setHasWebdavPassword] = useState(false);
  const [hasWebdavToken, setHasWebdavToken] = useState(false);

  const didInitAdvancedRef = useRef(false);
  const mountedRef = useRef(true);
  const statusSeqRef = useRef(0);
  const busyRef = useRef<string | null>(null);
  const copiedTimerRef = useRef<number | null>(null);

  const setBusy = (action: string | null) => {
    busyRef.current = action;
    if (mountedRef.current) {
      setBusyAction(action);
    }
  };

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (copiedTimerRef.current !== null) {
        window.clearTimeout(copiedTimerRef.current);
        copiedTimerRef.current = null;
      }
    };
  }, []);

  const applySyncStatus = (next: SyncStatus, seq?: number) => {
    if (!mountedRef.current) return;
    if (seq !== undefined && seq < statusSeqRef.current) return;
    if (seq === undefined) {
      statusSeqRef.current += 1;
    } else {
      statusSeqRef.current = seq;
    }
    setStatus(next);
    if (next.tier) {
      setSelectedTier(next.tier);
    } else if (next.endpointUrl && !next.relayUrl && !next.byocPath && !next.webdavUrl) {
      setSelectedTier('tier3-byos');
    }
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
    if (typeof next.pairingMode === 'string') {
      setPairingMode(next.pairingMode);
    } else if (next.pairingMode === null) {
      setPairingMode(null);
    }
    if (typeof next.webdavUrl === 'string') setWebdavUrl(next.webdavUrl);
    if (typeof next.webdavUsername === 'string') setWebdavUsername(next.webdavUsername);
    if (typeof next.hasWebdavPassword === 'boolean') setHasWebdavPassword(next.hasWebdavPassword);
    if (typeof next.hasWebdavToken === 'boolean') setHasWebdavToken(next.hasWebdavToken);
  };

  useEffect(() => {
    let active = true;
    const initSeq = statusSeqRef.current;
    void api.sync
      .getStatus()
      .then((next) => {
        if (!active || !mountedRef.current) return;
        // Drop initial snapshot if a push event or mutation already advanced statusSeqRef.
        if (statusSeqRef.current !== initSeq) return;
        applySyncStatus(next, statusSeqRef.current + 1);
        setEndpointUrl(next.endpointUrl ?? '');
        if (!didInitAdvancedRef.current) {
          didInitAdvancedRef.current = true;
          if (next.configured) {
            setAdvancedOpen(true);
          }
        }
      })
      .catch((err) => logIgnoredError('useSyncController.getStatus', err));

    const unsub = api.on.syncStatusUpdated((next) => {
      if (!active || !mountedRef.current) return;
      applySyncStatus(next);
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
      logIgnoredError('useSyncController.setupPassphrase', err);
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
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
      logIgnoredError('useSyncController.generateRecoverySecret', err);
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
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
      logIgnoredError('useSyncController.useRecoverySecret', err);
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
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
      logIgnoredError('useSyncController.copySecret', err);
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleToggleCollection = async (
    key: keyof SyncCollectionsConfig,
    enabled: boolean
  ) => {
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
      logIgnoredError('useSyncController.toggleCollection', err);
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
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
      logIgnoredError('useSyncController.toggleAutoSync', err);
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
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
      logIgnoredError('useSyncController.exportBundle', err);
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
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
      logIgnoredError('useSyncController.importBundle', err);
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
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
      logIgnoredError('useSyncController.saveEndpoint', err);
      if (!mountedRef.current) return;
      const msg = err instanceof Error ? err.message : t('common.actionFailed');
      setEndpointError(msg);
      showToast(msg, 'error');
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
      logIgnoredError('useSyncController.runSyncNow', err);
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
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
      statusSeqRef.current = Math.max(statusSeqRef.current, reqSeq);
      setStatus(next);
      setGeneratedSecret(null);
      setRevealSecret(false);
      setCopiedSecret(false);
      setPassphrase('');
      setRecoveryInput('');
      setBundlePassphrase('');
      setEndpointUrl('');
      setBearerToken('');
      setEndpointError(null);
      setSelectedTier('tier1-spake2');
      setPairingCode(null);
      setPairingRoomId(null);
      setPairingRoomToken(null);
      setPairingMode(null);
      setPairingExpiresAt(null);
      setJoinCodeInput('');
      setJoinRoomIdInput('');
      setJoinRoomTokenInput('');
      setRelayUrl('');
      setRelayAllowLoopback(false);
      setSendTabUrl('');
      setSendTabTitle('');
      setSentTabs([]);
      setByocProvider('onedrive');
      setByocPath('');
      setWebdavUrl('');
      setWebdavUsername('');
      setWebdavPassword('');
      setWebdavToken('');
      setHasWebdavPassword(false);
      setHasWebdavToken(false);
      setConfirmDisconnect(false);
      setAdvancedOpen(false);
      showToast(t('sync.disconnectedToast'), 'info');
    } catch (err) {
      logIgnoredError('useSyncController.disconnect', err);
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusy(null);
    }
  };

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
      logIgnoredError('useSyncController.selectTier', err);
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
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
      logIgnoredError('useSyncController.saveRelay', err);
      if (mountedRef.current) {
        showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
      }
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
      logIgnoredError('useSyncController.createPairing', err);
      if (mountedRef.current) {
        showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
      }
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
      logIgnoredError('useSyncController.joinPairing', err);
      if (mountedRef.current) {
        showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
      }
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
      logIgnoredError('useSyncController.sendTab', err);
      if (mountedRef.current) {
        showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
      }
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
      logIgnoredError('useSyncController.pollSentTabs', err);
      if (mountedRef.current) {
        showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
      }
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
      logIgnoredError('useSyncController.applyByoc', err);
      if (mountedRef.current) {
        showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
      }
    } finally {
      setBusy(null);
    }
  };

  const handlePickByocFolder = async () => {
    if (busyRef.current || typeof api.sync.byocPickFolder !== 'function') return;
    setBusy('byoc-pick');
    const reqSeq = ++statusSeqRef.current;
    try {
      const res = await api.sync.byocPickFolder(byocPath.trim() || undefined);
      if (!mountedRef.current) return;
      if (!res.canceled && res.path) {
        setByocPath(res.path);
        if (typeof api.sync.setTier === 'function') {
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
      logIgnoredError('useSyncController.pickByocFolder', err);
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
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
      logIgnoredError('useSyncController.byocSyncNow', err);
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusy(null);
    }
  };

  const formattedLastSync = status.lastSyncAt
    ? t('sync.lastSyncLabel', {
        time: new Intl.DateTimeFormat(lang, {
          dateStyle: 'medium',
          timeStyle: 'short',
        }).format(new Date(status.lastSyncAt)),
      })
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
    pairingRoomToken,
    pairingMode,
    pairingExpiresAt,
    joinCodeInput,
    setJoinCodeInput,
    joinRoomIdInput,
    setJoinRoomIdInput,
    joinRoomTokenInput,
    setJoinRoomTokenInput,
    relayUrl,
    setRelayUrl,
    relayAllowLoopback,
    setRelayAllowLoopback,
    sendTabUrl,
    setSendTabUrl,
    sendTabTitle,
    setSendTabTitle,
    sentTabs,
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
    hasWebdavPassword,
    hasWebdavToken,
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
