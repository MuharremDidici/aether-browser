import { useEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type {
  VaultAutofillStatePayload,
  VaultPasswordPromptPayload,
  VaultProtectionMode,
} from '@shared/security-types';
import { clipboardAutoClear } from '../../utils/clipboard';
import { logIgnoredError } from '../../utils/logIgnoredError';
import {
  MIN_MASTER_PASSWORD_LENGTH,
  NEVER_SAVE_CHANGED_EVENT,
  addNeverSaveOrigin,
  loadNeverSaveOrigins,
  scorePasswordStrength,
} from '../vault/vaultUtils';
import {
  type ExtendedVaultHelloStatus,
  getClipboardTimeoutSecs,
} from './PasswordPopoverAuthViews';

interface UsePasswordPopoverActionsArgs {
  api: AetherAPI;
  isOpen: boolean;
  activeTabId: string | null;
  passwordPrompt: VaultPasswordPromptPayload | null;
  setPasswordPrompt: (prompt: VaultPasswordPromptPayload | null) => void;
  autofillState: VaultAutofillStatePayload | null;
  setAutofillState: (state: VaultAutofillStatePayload | null) => void;
  setActivePopover: (popover: 'none' | 'password') => void;
  showToast: (message: string, variant?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export function usePasswordPopoverActions({
  api,
  isOpen,
  activeTabId,
  passwordPrompt,
  setPasswordPrompt,
  autofillState,
  setAutofillState,
  setActivePopover,
  showToast,
  t,
}: UsePasswordPopoverActionsArgs) {
  const [username, setUsername] = useState(() => passwordPrompt?.username ?? '');
  const [masterPass, setMasterPass] = useState('');
  const [confirmPass, setConfirmPass] = useState('');
  const [showMaster, setShowMaster] = useState(false);
  const [busy, setBusy] = useState(false);
  const [generating, setGenerating] = useState(false);
  const [fillingGenerated, setFillingGenerated] = useState(false);
  const [generatedPreview, setGeneratedPreview] = useState('');
  const [copiedTotpId, setCopiedTotpId] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState('');
  const [helloStatus, setHelloStatus] = useState<ExtendedVaultHelloStatus | null>(null);
  const [helloBusy, setHelloBusy] = useState(false);
  const [liveProtectionMode, setLiveProtectionMode] = useState<VaultProtectionMode | undefined>(
    undefined
  );
  const [showMasterSetup, setShowMasterSetup] = useState(false);
  const [showRecoveryInput, setShowRecoveryInput] = useState(false);
  const [recoveryKeyInput, setRecoveryKeyInput] = useState('');
  const [neverSaveOrigins, setNeverSaveOrigins] = useState<string[]>(() => loadNeverSaveOrigins());
  const [showNeverSaveList, setShowNeverSaveList] = useState(false);

  const masterInputRef = useRef<HTMLInputElement>(null);
  const recoveryInputRef = useRef<HTMLInputElement>(null);
  const totpTimerRef = useRef<number | null>(null);
  const masterStrength = useMemo(() => scorePasswordStrength(masterPass), [masterPass]);

  useEffect(() => {
    if (passwordPrompt) {
      setUsername(passwordPrompt.username || '');
    }
    setMasterPass('');
    setConfirmPass('');
    setShowMaster(false);
    setErrorMsg('');
    setShowMasterSetup(false);
    setShowRecoveryInput(false);
    setRecoveryKeyInput('');
    if (!isOpen) {
      setGeneratedPreview('');
      setCopiedTotpId(null);
      setShowNeverSaveList(false);
      setLiveProtectionMode(undefined);
    } else {
      setNeverSaveOrigins(loadNeverSaveOrigins());
    }
  }, [passwordPrompt, isOpen]);

  useEffect(() => {
    const sync = () => setNeverSaveOrigins(loadNeverSaveOrigins());
    window.addEventListener(NEVER_SAVE_CHANGED_EVENT, sync);
    window.addEventListener('storage', sync);
    return () => {
      window.removeEventListener(NEVER_SAVE_CHANGED_EVENT, sync);
      window.removeEventListener('storage', sync);
      if (totpTimerRef.current !== null) {
        window.clearTimeout(totpTimerRef.current);
      }
    };
  }, []);

  // Auto-dismiss save prompts for sites the user explicitly marked "Never"
  useEffect(() => {
    if (!isOpen || !passwordPrompt?.origin) return;
    if (loadNeverSaveOrigins().includes(passwordPrompt.origin)) {
      api.vault.dismissPrompt().catch((err) => {
        logIgnoredError('PasswordPopover.dismissNeverSave', err);
      });
      setPasswordPrompt(null);
      setActivePopover('none');
    }
  }, [isOpen, passwordPrompt, api, setPasswordPrompt, setActivePopover]);

  // Sync live vault status & protection mode if the prompt or autofill state is locked.
  useEffect(() => {
    const needsPromptStatus = Boolean(isOpen && passwordPrompt && !passwordPrompt.vaultUnlocked);
    const needsAutofillStatus = Boolean(
      isOpen &&
        !passwordPrompt &&
        autofillState?.initialized &&
        autofillState?.locked &&
        !autofillState?.protectionMode
    );
    if (!needsPromptStatus && !needsAutofillStatus) {
      return;
    }
    let cancelled = false;
    api.vault
      .getStatus()
      .then((st) => {
        if (cancelled) return;
        if (
          st.protectionMode === 'device-seamless' ||
          st.protectionMode === 'device-hello' ||
          st.protectionMode === 'master-password'
        ) {
          setLiveProtectionMode(st.protectionMode);
        }
        if (
          needsPromptStatus &&
          passwordPrompt &&
          (st.unlocked !== passwordPrompt.vaultUnlocked ||
            st.initialized !== passwordPrompt.vaultInitialized ||
            (st.protectionMode && st.protectionMode !== passwordPrompt.protectionMode))
        ) {
          setPasswordPrompt({
            ...passwordPrompt,
            vaultUnlocked: st.unlocked,
            vaultInitialized: st.initialized,
            ...(st.protectionMode ? { protectionMode: st.protectionMode } : {}),
          });
        }
      })
      .catch((err) => {
        logIgnoredError('PasswordPopover.getStatus', err);
      });
    return () => {
      cancelled = true;
    };
  }, [isOpen, api, passwordPrompt, autofillState, setPasswordPrompt]);

  const effectiveProtectionMode: VaultProtectionMode | undefined = passwordPrompt
    ? (passwordPrompt.protectionMode ?? liveProtectionMode ?? autofillState?.protectionMode)
    : (autofillState?.protectionMode ?? liveProtectionMode);
  const canUseSetupMode = typeof api.vault.setupMode === 'function';
  const isPromptUninitialized = Boolean(passwordPrompt && !passwordPrompt.vaultInitialized);
  const isSeamlessSaveDefault = isPromptUninitialized && canUseSetupMode && !showMasterSetup;
  const isPromptLocked = Boolean(
    passwordPrompt && passwordPrompt.vaultInitialized && !passwordPrompt.vaultUnlocked
  );
  const isAutofillLocked = Boolean(
    !passwordPrompt && autofillState?.initialized && autofillState?.locked
  );
  const isSeamlessLocked = Boolean(
    (isPromptLocked || isAutofillLocked) && effectiveProtectionMode === 'device-seamless'
  );
  const isHelloOnlyLocked = Boolean(
    (isPromptLocked || isAutofillLocked) && effectiveProtectionMode === 'device-hello'
  );
  const needsHelloQuery = isOpen && (isPromptLocked || isAutofillLocked) && !isSeamlessLocked;

  useEffect(() => {
    if (!needsHelloQuery) {
      if (!isOpen) {
        setHelloStatus(null);
        setHelloBusy(false);
      }
      return;
    }
    let cancelled = false;
    if (typeof api.vault.helloStatus === 'function') {
      api.vault
        .helloStatus()
        .then((hs) => {
          if (!cancelled) setHelloStatus(hs as ExtendedVaultHelloStatus);
        })
        .catch((err) => {
          logIgnoredError('PasswordPopover.helloStatus', err);
          if (!cancelled) setHelloStatus(null);
        });
    }
    return () => {
      cancelled = true;
    };
  }, [needsHelloQuery, isOpen, api]);

  const ensureVaultUnlocked = async (initialized: boolean): Promise<boolean> => {
    if (!initialized) {
      if (masterPass.length < MIN_MASTER_PASSWORD_LENGTH) {
        setErrorMsg(t('vault.minLengthError'));
        return false;
      }
      if (masterPass !== confirmPass) {
        setErrorMsg(t('vault.mismatch'));
        return false;
      }
      try {
        const ok = await api.vault.setup(masterPass);
        if (!ok) {
          setErrorMsg(t('vault.wrongMaster'));
          return false;
        }
        return true;
      } catch (err) {
        setErrorMsg(err instanceof Error ? err.message : t('vault.wrongMaster'));
        return false;
      }
    }

    if (!masterPass) {
      setErrorMsg(t('vault.wrongMaster'));
      return false;
    }
    try {
      const ok = await api.vault.unlock(masterPass);
      if (!ok) {
        setErrorMsg(t('vault.wrongMaster'));
        return false;
      }
      return true;
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : t('vault.wrongMaster'));
      return false;
    }
  };

  const commitActivePrompt = async () => {
    if (!passwordPrompt) return;
    const res = await api.vault.commitPrompt(
      passwordPrompt.id,
      username.trim(),
      passwordPrompt.title
    );
    setPasswordPrompt(null);
    setActivePopover('none');
    if (res.action === 'updated') {
      showToast(t('vault.updatedToast'), 'success');
    } else if (res.action === 'saved') {
      showToast(t('vault.savedToast'), 'success');
    } else if (res.action === 'unchanged') {
      showToast(t('vault.savedToast'), 'info');
    } else if (!res.ok) {
      showToast(t('common.actionFailed'), 'error');
    }
    if (activeTabId) {
      const st = await api.vault.getAutofillState(activeTabId).catch((err) => {
        logIgnoredError('PasswordPopover.getAutofillState', err);
        return null;
      });
      if (st) setAutofillState(st);
    }
  };

  const handleInstantSave = async () => {
    if (!passwordPrompt || busy || typeof api.vault.setupMode !== 'function') return;
    setErrorMsg('');
    setBusy(true);
    try {
      const setupRes = await api.vault.setupMode({ mode: 'device-seamless' });
      if (!setupRes.ok) {
        setErrorMsg(setupRes.error || t('common.actionFailed'));
        return;
      }
      setLiveProtectionMode('device-seamless');
      setPasswordPrompt({
        ...passwordPrompt,
        vaultUnlocked: true,
        vaultInitialized: true,
        protectionMode: 'device-seamless',
      });
      await commitActivePrompt();
    } catch (err) {
      setErrorMsg(err instanceof Error && err.message ? err.message : t('common.actionFailed'));
    } finally {
      setBusy(false);
    }
  };

  const handleCommitPrompt = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!passwordPrompt || busy) return;
    if (isSeamlessSaveDefault) {
      await handleInstantSave();
      return;
    }
    setErrorMsg('');
    setBusy(true);
    try {
      if (!passwordPrompt.vaultUnlocked) {
        const ok = await ensureVaultUnlocked(passwordPrompt.vaultInitialized);
        if (!ok) return;
        setPasswordPrompt({
          ...passwordPrompt,
          vaultUnlocked: true,
          vaultInitialized: true,
        });
      }
      await commitActivePrompt();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : t('vault.wrongMaster'));
    } finally {
      setBusy(false);
    }
  };

  const completeAutofillAfterUnlock = async () => {
    if (passwordPrompt) {
      setPasswordPrompt({
        ...passwordPrompt,
        vaultUnlocked: true,
        vaultInitialized: true,
      });
      return;
    }
    const st = await api.vault.getAutofillState(activeTabId ?? undefined);
    setAutofillState(st);
    const firstEntry = st.entries[0];
    if (st.entries.length === 1 && firstEntry && activeTabId) {
      const res = await api.vault.fillTab(activeTabId, firstEntry.id);
      if (res.ok) {
        showToast(t('vault.autofilledToast'), 'shield');
        setActivePopover('none');
      } else {
        showToast(t('common.actionFailed'), 'error');
      }
    } else if (st.entries.length === 0) {
      showToast(t('vault.noSiteLogins'), 'info');
    }
  };

  const handleUnlockDevice = async (recoveryKey?: string) => {
    if (busy || helloBusy || typeof api.vault.unlockDevice !== 'function') return;
    setErrorMsg('');
    setBusy(true);
    try {
      const ok =
        recoveryKey !== undefined
          ? await api.vault.unlockDevice(recoveryKey)
          : await api.vault.unlockDevice();
      if (!ok) {
        setErrorMsg(
          recoveryKey !== undefined ? t('vault.recoveryKeyInvalid') : t('common.actionFailed')
        );
        if (recoveryKey !== undefined) {
          recoveryInputRef.current?.focus();
        }
        return;
      }
      setRecoveryKeyInput('');
      setShowRecoveryInput(false);
      setMasterPass('');
      setConfirmPass('');
      await completeAutofillAfterUnlock();
    } catch {
      setErrorMsg(
        recoveryKey !== undefined ? t('vault.recoveryKeyInvalid') : t('common.actionFailed')
      );
    } finally {
      setBusy(false);
    }
  };

  const handleUnlockWithHello = async () => {
    if (helloBusy || busy || typeof api.vault.unlockHello !== 'function') return;
    setErrorMsg('');
    setHelloBusy(true);
    try {
      const ok = await api.vault.unlockHello();
      if (!ok) {
        setErrorMsg(t('vault.helloFailedFallback'));
        masterInputRef.current?.focus();
        return;
      }
      setMasterPass('');
      setConfirmPass('');
      await completeAutofillAfterUnlock();
    } catch (err) {
      setErrorMsg(
        err instanceof Error && err.message ? err.message : t('vault.helloFailedFallback')
      );
      masterInputRef.current?.focus();
    } finally {
      setHelloBusy(false);
    }
  };

  const handleDismissPrompt = async (neverForSite = false) => {
    if (neverForSite && passwordPrompt?.origin) {
      addNeverSaveOrigin(passwordPrompt.origin);
    }
    try {
      await api.vault.dismissPrompt();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
    setPasswordPrompt(null);
    setActivePopover('none');
  };

  const handleUnlockAndFill = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!autofillState || busy) return;
    setErrorMsg('');
    setBusy(true);
    try {
      const ok = await ensureVaultUnlocked(autofillState.initialized);
      if (!ok) return;
      setMasterPass('');
      setConfirmPass('');
      const st = await api.vault.getAutofillState(activeTabId ?? undefined);
      setAutofillState(st);
      const firstEntry = st.entries[0];
      if (st.entries.length === 1 && firstEntry && activeTabId) {
        const res = await api.vault.fillTab(activeTabId, firstEntry.id);
        if (res.ok) {
          showToast(t('vault.autofilledToast'), 'shield');
          setActivePopover('none');
        } else {
          showToast(t('common.actionFailed'), 'error');
        }
      } else if (st.entries.length === 0) {
        showToast(t('vault.noSiteLogins'), 'info');
      }
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : t('vault.wrongMaster'));
    } finally {
      setBusy(false);
    }
  };

  const handleFillEntry = async (entryId: string) => {
    if (!activeTabId) return;
    try {
      const res = await api.vault.fillTab(activeTabId, entryId);
      if (res.ok) {
        showToast(t('vault.autofilledToast'), 'shield');
        setActivePopover('none');
      } else {
        showToast(t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleCopyTotp = async (entryId: string) => {
    try {
      const code = await api.vault.getTotp(entryId);
      if (!code) {
        showToast(t('common.actionFailed'), 'error');
        return;
      }
      const copied = await clipboardAutoClear(code.code, getClipboardTimeoutSecs() * 1000);
      if (!copied) {
        showToast(t('common.actionFailed'), 'error');
        return;
      }
      setCopiedTotpId(entryId);
      if (totpTimerRef.current !== null) window.clearTimeout(totpTimerRef.current);
      totpTimerRef.current = window.setTimeout(() => {
        totpTimerRef.current = null;
        setCopiedTotpId(null);
      }, 1800);
      showToast(t('vault.totpCopy'), 'shield');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleQuickGenerate = async () => {
    if (generating) return;
    setGenerating(true);
    try {
      const generated = await api.vault.generatePassword(20, {
        length: 20,
        uppercase: true,
        lowercase: true,
        numbers: true,
        symbols: true,
        excludeAmbiguous: true,
      });
      setGeneratedPreview(generated);
      const copied = await clipboardAutoClear(generated, getClipboardTimeoutSecs() * 1000);
      if (copied) {
        showToast(`${t('vault.generate')} · ${t('common.copied')}`, 'shield');
      } else {
        showToast(t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setGenerating(false);
    }
  };

  const handleGenerateAndFill = async () => {
    if (fillingGenerated) return;
    setFillingGenerated(true);
    const timeoutMs = getClipboardTimeoutSecs() * 1000;
    try {
      if (typeof api.vault.fillGeneratedPassword === 'function') {
        const res = await api.vault.fillGeneratedPassword({
          tabId: activeTabId ?? undefined,
        });
        if (res.ok) {
          if (res.password) {
            setGeneratedPreview(res.password);
            await clipboardAutoClear(res.password, timeoutMs);
          }
          showToast(t('vault.inlineFilledGeneratedToast'), 'shield');
        } else {
          showToast(t('common.actionFailed'), 'error');
        }
        return;
      }
      const generated = await api.vault.generatePassword(20, {
        length: 20,
        uppercase: true,
        lowercase: true,
        numbers: true,
        symbols: true,
        excludeAmbiguous: true,
      });
      setGeneratedPreview(generated);
      const copied = await clipboardAutoClear(generated, timeoutMs);
      if (copied) {
        showToast(t('vault.inlineFilledGeneratedToast'), 'shield');
      } else {
        showToast(t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setFillingGenerated(false);
    }
  };

  return {
    username,
    setUsername,
    masterPass,
    setMasterPass,
    confirmPass,
    setConfirmPass,
    showMaster,
    setShowMaster,
    busy,
    generating,
    fillingGenerated,
    generatedPreview,
    copiedTotpId,
    errorMsg,
    setErrorMsg,
    helloStatus,
    helloBusy,
    showMasterSetup,
    setShowMasterSetup,
    showRecoveryInput,
    setShowRecoveryInput,
    recoveryKeyInput,
    setRecoveryKeyInput,
    neverSaveOrigins,
    showNeverSaveList,
    setShowNeverSaveList,
    masterInputRef,
    recoveryInputRef,
    masterStrength,
    canUseSetupMode,
    isPromptUninitialized,
    isSeamlessSaveDefault,
    isSeamlessLocked,
    isHelloOnlyLocked,
    handleCommitPrompt,
    handleUnlockDevice,
    handleUnlockWithHello,
    handleDismissPrompt,
    handleUnlockAndFill,
    handleFillEntry,
    handleCopyTotp,
    handleQuickGenerate,
    handleGenerateAndFill,
  };
}
