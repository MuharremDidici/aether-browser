import { useEffect, useRef, useState } from 'react';
import type { ByocProvider, SyncTier } from '@shared/types';
import type { SyncStatus } from '@shared/security-types';
import { useApi, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { scorePasswordStrength } from '../../vault/vaultUtils';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import {
  DEFAULT_SYNC_STATUS,
  MIN_SYNC_PASSPHRASE_LENGTH,
  type RelaySendTabItem,
} from './syncConstants';
import { applySyncStatusFields } from './syncStatusHelpers';
import { useSyncKeyActions } from './useSyncKeyActions';
import { useSyncTierActions } from './useSyncTierActions';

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

  const statusSetters = {
    setStatus,
    setSelectedTier,
    setByocProvider,
    setByocPath,
    setRelayUrl,
    setRelayAllowLoopback,
    setPairingRoomId,
    setPairingMode,
    setWebdavUrl,
    setWebdavUsername,
    setHasWebdavPassword,
    setHasWebdavToken,
  };

  const applySyncStatus = (next: SyncStatus, seq?: number): boolean => {
    if (!mountedRef.current) return false;
    if (seq !== undefined && seq < statusSeqRef.current) return false;
    if (seq === undefined) {
      statusSeqRef.current += 1;
    } else {
      statusSeqRef.current = seq;
    }
    applySyncStatusFields(next, statusSetters);
    return true;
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

  const baseCtx = {
    mountedRef,
    statusSeqRef,
    busyRef,
    setBusy,
    applySyncStatus,
    showToast,
    t,
    onSettingSaved,
  };

  const keyActions = useSyncKeyActions({
    ...baseCtx,
    api,
    passphrase,
    passphraseLongEnough,
    recoveryInput,
    generatedSecret,
    bundlePassphrase,
    endpointUrl,
    bearerToken,
    copiedTimerRef,
    disconnectSetters: {
      ...statusSetters,
      setGeneratedSecret,
      setRevealSecret,
      setCopiedSecret,
      setPassphrase,
      setRecoveryInput,
      setBundlePassphrase,
      setEndpointUrl,
      setBearerToken,
      setEndpointError,
      setPairingCode,
      setPairingRoomToken,
      setPairingExpiresAt,
      setJoinCodeInput,
      setJoinRoomIdInput,
      setJoinRoomTokenInput,
      setSendTabUrl,
      setSendTabTitle,
      setSentTabs,
      setWebdavPassword,
      setWebdavToken,
      setConfirmDisconnect,
      setAdvancedOpen,
    },
  });

  const tierActions = useSyncTierActions({
    ...baseCtx,
    api,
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
  });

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
    ...keyActions,
    ...tierActions,
  };
}
