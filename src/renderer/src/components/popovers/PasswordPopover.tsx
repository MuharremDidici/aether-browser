import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Ban,
  Check,
  ExternalLink,
  KeyRound,
  Loader2,
  Lock,
  ShieldCheck,
  User,
} from 'lucide-react';
import type { VaultProtectionMode } from '@shared/security-types';
import {
  useApi,
  useAutofillOverlay,
  useOverlayCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { clipboardAutoClear } from '../../utils/clipboard';
import { AnchoredPopover } from '../AnchoredPopover';
import {
  MIN_MASTER_PASSWORD_LENGTH,
  NEVER_SAVE_CHANGED_EVENT,
  addNeverSaveOrigin,
  loadNeverSaveOrigins,
  removeNeverSaveOrigin,
  scorePasswordStrength,
} from '../vault/vaultUtils';
import {
  type ExtendedVaultHelloStatus,
  GeneratedPasswordPreview,
  HelloUnlockBlock,
  MasterPasswordFields,
  NeverSaveOriginsSection,
  RecoveryUnlockBlock,
  SeamlessSaveCard,
  SeamlessUnlockCard,
  getClipboardTimeoutSecs,
} from './PasswordPopoverAuthViews';
import { PasswordPopoverAutofillEntries } from './PasswordPopoverAutofillEntries';
import { PasswordPopoverLockedSection } from './PasswordPopoverLockedCard';
import { ariaLabelButtonSelector, usePopoverAnchorRect } from './usePopoverAnchor';

export const PasswordPopover: React.FC = () => {
  const api = useApi();
  const { activeTabId, openInternalPage } = useTabsCore();
  const { activePopover, setActivePopover } = useOverlayCore();
  const { passwordPrompt, setPasswordPrompt, autofillState, setAutofillState } =
    useAutofillOverlay();
  const { showToast } = useToast();
  const { t } = useI18n();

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

  const isOpen = activePopover === 'password';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    ariaLabelButtonSelector(t('vault.keyButtonTitle')),
    '.aether-omnibox',
  ]);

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
      api.vault.dismissPrompt().catch(() => {});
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
      .catch(() => {});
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
        .catch(() => {
          if (!cancelled) setHelloStatus(null);
        });
    }
    return () => {
      cancelled = true;
    };
  }, [needsHelloQuery, isOpen, api]);

  if (!isOpen) return null;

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
      const st = await api.vault.getAutofillState(activeTabId).catch(() => null);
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

  const maskLength = Math.min(Math.max(passwordPrompt?.passwordLength ?? 10, 6), 16);
  const maskedDots = '•'.repeat(maskLength);
  const needsMasterFocus =
    (passwordPrompt &&
      !passwordPrompt.vaultUnlocked &&
      !isSeamlessSaveDefault &&
      !isSeamlessLocked &&
      !isHelloOnlyLocked) ||
    (!passwordPrompt && Boolean(autofillState?.locked) && !isSeamlessLocked && !isHelloOnlyLocked);

  const canUseHello = Boolean(helloStatus?.available && helloStatus?.enabled);
  const helloBadgeText =
    typeof helloStatus?.hardwareBacked === 'boolean'
      ? helloStatus.hardwareBacked
        ? t('vault.helloHardwareBadge')
        : t('vault.helloDpapiBadge')
      : null;

  const renderHelloUnlock = () => (
    <HelloUnlockBlock
      canUseHello={canUseHello}
      helloBadgeText={helloBadgeText}
      busy={busy}
      helloBusy={helloBusy}
      onUnlockHello={() => void handleUnlockWithHello()}
      t={t}
    />
  );

  const renderRecoveryUnlock = () => (
    <RecoveryUnlockBlock
      available={typeof api.vault.unlockDevice === 'function'}
      showRecoveryInput={showRecoveryInput}
      recoveryKeyInput={recoveryKeyInput}
      recoveryInputRef={recoveryInputRef}
      busy={busy}
      helloBusy={helloBusy}
      onToggleRecovery={() => {
        setShowRecoveryInput((v) => !v);
        setErrorMsg('');
      }}
      onRecoveryKeyChange={(value) => {
        setRecoveryKeyInput(value);
        if (errorMsg) setErrorMsg('');
      }}
      onSubmitRecovery={(key) => void handleUnlockDevice(key)}
      t={t}
    />
  );

  const renderSeamlessUnlock = (isSavePrompt: boolean) => (
    <SeamlessUnlockCard
      isSavePrompt={isSavePrompt}
      busy={busy}
      helloBusy={helloBusy}
      onUnlockDevice={() => void handleUnlockDevice()}
      t={t}
    />
  );

  const titleText = passwordPrompt
    ? passwordPrompt.mode === 'update'
      ? t('vault.updatePromptTitle')
      : t('vault.savePromptTitle')
    : t('vault.siteLogins');
  const subtitleText = passwordPrompt?.origin ?? autofillState?.origin ?? undefined;

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={() => setActivePopover('none')}
      ariaLabel={t('vault.keyButtonTitle')}
      anchorRect={anchorRect}
      align="end"
      size="md"
      closeLabel={t('common.close')}
      initialFocusRef={needsMasterFocus ? masterInputRef : undefined}
      icon={
        <span className="flex items-center justify-center w-7 h-7 rounded-ae-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]">
          <KeyRound className="w-3.5 h-3.5" />
        </span>
      }
      title={titleText}
      subtitle={subtitleText ? <span className="font-mono">{subtitleText}</span> : undefined}
      footer={
        !passwordPrompt ? (
          <button
            type="button"
            onClick={() => void openInternalPage('aether://vault')}
            className="aether-btn-secondary w-full py-1.5 text-micro"
          >
            <ExternalLink className="w-3.5 h-3.5 text-chrome-muted" />
            {t('vault.managePasswords')}
          </button>
        ) : undefined
      }
    >
      <div className="p-3.5 space-y-3">
        {passwordPrompt ? (
          <form onSubmit={(e) => void handleCommitPrompt(e)} className="space-y-3">
            <div className="space-y-2.5">
              <div>
                <label htmlFor="pwd-prompt-username" className="aether-section-label block mb-1">
                  {t('vault.username')}
                </label>
                <div className="flex items-center gap-2 h-9 px-2.5 rounded-ae-xl bg-chrome-input border border-chrome focus-within:border-accent">
                  <User className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
                  <input
                    id="pwd-prompt-username"
                    aria-label={t('vault.username')}
                    value={username}
                    onChange={(e) => setUsername(e.target.value)}
                    placeholder={t('vault.username')}
                    className="flex-1 bg-transparent text-caption py-1.5 outline-none text-chrome placeholder:text-chrome-muted"
                  />
                </div>
              </div>

              <div>
                <label className="aether-section-label block mb-1">
                  {t('vault.password')}
                </label>
                <div className="flex items-center justify-between h-8 px-2.5 rounded-ae-md bg-tonal-tile shadow-ae-rest text-caption font-mono text-chrome-muted">
                  <span className="tracking-widest">{maskedDots}</span>
                  <ShieldCheck className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
                </div>
              </div>

              {!passwordPrompt.vaultUnlocked &&
                (isPromptUninitialized && canUseSetupMode ? (
                  <SeamlessSaveCard
                    showMasterSetup={showMasterSetup}
                    masterInputRef={masterInputRef}
                    showMaster={showMaster}
                    masterPass={masterPass}
                    confirmPass={confirmPass}
                    masterStrength={masterStrength}
                    onToggleMasterSetup={() => {
                      setShowMasterSetup((v) => !v);
                      setErrorMsg('');
                    }}
                    onMasterPassChange={setMasterPass}
                    onConfirmPassChange={setConfirmPass}
                    onToggleShowMaster={() => setShowMaster((v) => !v)}
                    t={t}
                  />
                ) : isSeamlessLocked ? (
                  renderSeamlessUnlock(true)
                ) : isHelloOnlyLocked ? (
                  <div className="p-2.5 rounded-ae-xl bg-tonal-tile shadow-ae-rest space-y-2">
                    <div className="flex items-center justify-between gap-2">
                      <span className="inline-flex items-center gap-1.5 text-micro font-medium text-chrome-secondary">
                        <Lock className="w-3.5 h-3.5 shrink-0" />
                        <span>{t('vault.unlockToSave')}</span>
                      </span>
                      <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-micro font-medium shrink-0">
                        {t('vault.modeHelloBadge')}
                      </span>
                    </div>
                    {renderHelloUnlock()}
                    {renderRecoveryUnlock()}
                  </div>
                ) : (
                  <div className="p-2.5 rounded-ae-xl bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] space-y-2">
                    <div className="flex items-center gap-1.5 text-micro font-semibold text-[var(--aether-warning-fg)]">
                      <Lock className="w-3.5 h-3.5 shrink-0" />
                      <span>
                        {passwordPrompt.vaultInitialized
                          ? t('vault.unlockToSave')
                          : t('vault.setupToSave')}
                      </span>
                    </div>
                    {passwordPrompt.vaultInitialized && renderHelloUnlock()}
                    <MasterPasswordFields
                      inputRef={masterInputRef}
                      showMaster={showMaster}
                      masterPass={masterPass}
                      confirmPass={confirmPass}
                      masterStrength={masterStrength}
                      showConfirm={!passwordPrompt.vaultInitialized}
                      onMasterPassChange={setMasterPass}
                      onConfirmPassChange={setConfirmPass}
                      onToggleShowMaster={() => setShowMaster((v) => !v)}
                      t={t}
                    />
                  </div>
                ))}

              {errorMsg && (
                <div
                  role="alert"
                  className="rounded-ae-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] px-2.5 py-1.5 text-micro text-[var(--aether-danger-fg)]"
                >
                  {errorMsg}
                </div>
              )}
            </div>

            <div className="space-y-1.5 pt-1">
              <div className="flex items-center gap-2">
                <button
                  type="submit"
                  disabled={busy || helloBusy || isSeamlessLocked || isHelloOnlyLocked}
                  className="inline-flex items-center justify-center gap-1.5 flex-1 py-1.5 rounded-ae-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold hover:opacity-95 disabled:opacity-45"
                >
                  {busy && isSeamlessSaveDefault ? (
                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                  ) : (
                    <Check className="w-3.5 h-3.5" />
                  )}
                  {isSeamlessSaveDefault
                    ? t('vault.saveInstantBtn')
                    : passwordPrompt.mode === 'update'
                      ? t('vault.updateBtn')
                      : t('vault.saveBtn')}
                </button>
                <button
                  type="button"
                  onClick={() => void handleDismissPrompt(false)}
                  className="aether-btn-secondary px-3 py-1.5 text-caption rounded-ae-md"
                >
                  {t('vault.notNow')}
                </button>
              </div>
              <button
                type="button"
                onClick={() => void handleDismissPrompt(true)}
                className="w-full flex items-center justify-center gap-1.5 py-1 rounded-ae-lg text-micro text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-chrome-hover transition-colors"
              >
                <Ban className="w-3 h-3 shrink-0" />
                <span className="truncate">
                  {passwordPrompt.origin
                    ? t('vault.neverForSite', { site: passwordPrompt.origin })
                    : t('common.never')}
                </span>
              </button>
            </div>
          </form>
        ) : (
          <div className="space-y-3">
            {autofillState?.locked ? (
              <PasswordPopoverLockedSection
                isSeamlessLocked={isSeamlessLocked}
                isHelloOnlyLocked={isHelloOnlyLocked}
                initialized={autofillState.initialized}
                masterInputRef={masterInputRef}
                showMaster={showMaster}
                masterPass={masterPass}
                confirmPass={confirmPass}
                masterStrength={masterStrength}
                errorMsg={errorMsg}
                busy={busy}
                helloBusy={helloBusy}
                renderSeamlessUnlock={renderSeamlessUnlock}
                renderHelloUnlock={renderHelloUnlock}
                renderRecoveryUnlock={renderRecoveryUnlock}
                onUnlockAndFill={(e) => void handleUnlockAndFill(e)}
                onMasterPassChange={setMasterPass}
                onConfirmPassChange={setConfirmPass}
                onToggleShowMaster={() => setShowMaster((v) => !v)}
                t={t}
              />
            ) : (
              <PasswordPopoverAutofillEntries
                entries={autofillState?.entries ?? []}
                copiedTotpId={copiedTotpId}
                fillingGenerated={fillingGenerated}
                generating={generating}
                onCopyTotp={(id) => void handleCopyTotp(id)}
                onFillEntry={(id) => void handleFillEntry(id)}
                onGenerateAndFill={() => void handleGenerateAndFill()}
                onQuickGenerate={() => void handleQuickGenerate()}
                onOpenNewEntry={() => void openInternalPage('aether://vault?action=new')}
                t={t}
              />
            )}

            {generatedPreview && (
              <GeneratedPasswordPreview
                value={generatedPreview}
                generating={generating}
                onRegenerate={() => void handleQuickGenerate()}
                t={t}
              />
            )}

            <NeverSaveOriginsSection
              origins={neverSaveOrigins}
              expanded={showNeverSaveList}
              onToggle={() => setShowNeverSaveList((v) => !v)}
              onRemove={removeNeverSaveOrigin}
              t={t}
            />
          </div>
        )}
      </div>
    </AnchoredPopover>
  );
};
