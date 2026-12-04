import React, { useEffect, useRef, useState } from 'react';
import { Check, Copy, ExternalLink, KeyRound, Lock, ShieldCheck, User, X } from 'lucide-react';
import { useOverlay, useSettings, useTabsCore, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { useFocusTrap } from '../../hooks/useFocusTrap';

export const PasswordPopover: React.FC = () => {
  const { api } = useSettings();
  const { activeTabId, openInternalPage } = useTabsCore();
  const {
    activePopover,
    setActivePopover,
    passwordPrompt,
    setPasswordPrompt,
    autofillState,
    setAutofillState,
  } = useOverlay();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [username, setUsername] = useState(() => passwordPrompt?.username ?? '');
  const [masterPass, setMasterPass] = useState('');
  const [confirmPass, setConfirmPass] = useState('');
  const [busy, setBusy] = useState(false);
  const [errorMsg, setErrorMsg] = useState('');
  const dialogRef = useRef<HTMLDivElement>(null);
  const masterInputRef = useRef<HTMLInputElement>(null);

  useFocusTrap(activePopover === 'password', dialogRef, {
    initialFocusRef:
      (passwordPrompt && !passwordPrompt.vaultUnlocked) || (!passwordPrompt && autofillState?.locked)
        ? masterInputRef
        : undefined,
    onEscape: () => setActivePopover('none'),
  });

  useEffect(() => {
    if (passwordPrompt) {
      setUsername(passwordPrompt.username || '');
    }
    setMasterPass('');
    setConfirmPass('');
    setErrorMsg('');
  }, [passwordPrompt, activePopover]);

  // Sync live vault status if the prompt arrived while locked and the vault was unlocked elsewhere.
  useEffect(() => {
    if (activePopover !== 'password' || !passwordPrompt || passwordPrompt.vaultUnlocked) {
      return;
    }
    let cancelled = false;
    api.vault
      .getStatus()
      .then((st) => {
        if (cancelled) return;
        if (
          st.unlocked !== passwordPrompt.vaultUnlocked ||
          st.initialized !== passwordPrompt.vaultInitialized
        ) {
          setPasswordPrompt({
            ...passwordPrompt,
            vaultUnlocked: st.unlocked,
            vaultInitialized: st.initialized,
          });
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [activePopover, api, passwordPrompt, setPasswordPrompt]);

  if (activePopover !== 'password') return null;

  const ensureVaultUnlocked = async (initialized: boolean): Promise<boolean> => {
    if (!initialized) {
      if (masterPass.length < 10) {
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

  const handleCommitPrompt = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!passwordPrompt || busy) return;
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
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : t('vault.wrongMaster'));
    } finally {
      setBusy(false);
    }
  };

  const handleDismissPrompt = async () => {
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
      if (st.entries.length === 1 && activeTabId) {
        const res = await api.vault.fillTab(activeTabId, st.entries[0].id);
        if (res.ok) {
          showToast(t('vault.autofilledToast'), 'shield');
          setActivePopover('none');
        } else {
          showToast(t('common.actionFailed'), 'error');
        }
      } else if (st.entries.length === 0) {
        setActivePopover('none');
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
      await navigator.clipboard.writeText(code.code);
      showToast(`2FA: ${code.code}`, 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const maskLength = Math.min(Math.max(passwordPrompt?.passwordLength ?? 10, 6), 16);
  const maskedDots = '•'.repeat(maskLength);

  return (
    <div className="fixed inset-0 z-50" onClick={() => setActivePopover('none')}>
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('vault.keyButtonTitle')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover fixed top-[calc(var(--aether-chrome-top)+2px)] right-2 sm:right-28 w-[348px] max-w-[calc(100vw-16px)] max-h-[calc(100vh-100px)] overflow-y-auto rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3"
        onClick={(e) => e.stopPropagation()}
      >
        {passwordPrompt ? (
          <form onSubmit={handleCommitPrompt} className="space-y-3">
            <div className="flex items-start justify-between gap-2">
              <div className="flex items-center gap-2 min-w-0">
                <span className="flex items-center justify-center w-8 h-8 rounded-xl bg-accent-soft text-accent shrink-0">
                  <KeyRound className="w-4 h-4" />
                </span>
                <div className="min-w-0">
                  <h3 className="text-[13px] font-semibold text-chrome truncate">
                    {passwordPrompt.mode === 'update'
                      ? t('vault.updatePromptTitle')
                      : t('vault.savePromptTitle')}
                  </h3>
                  <div className="text-[11px] text-chrome-muted truncate">
                    {passwordPrompt.origin}
                  </div>
                </div>
              </div>
              <button
                type="button"
                aria-label={t('common.close')}
                onClick={handleDismissPrompt}
                className="p-1 rounded-lg text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>

            <div className="space-y-2">
              <div>
                <label className="block text-[10px] font-semibold uppercase tracking-wider text-chrome-muted mb-1">
                  {t('vault.username')}
                </label>
                <div className="flex items-center gap-2 h-8 px-2.5 rounded-xl bg-chrome-bg border border-chrome focus-within:border-accent">
                  <User className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
                  <input
                    value={username}
                    onChange={(e) => setUsername(e.target.value)}
                    placeholder={t('vault.username')}
                    className="flex-1 bg-transparent text-[12px] outline-none text-chrome placeholder:text-chrome-muted"
                  />
                </div>
              </div>

              <div>
                <label className="block text-[10px] font-semibold uppercase tracking-wider text-chrome-muted mb-1">
                  {t('vault.password')}
                </label>
                <div className="flex items-center justify-between h-8 px-2.5 rounded-xl bg-chrome-bg border border-chrome text-[12px] font-mono text-chrome-muted">
                  <span className="tracking-widest">{maskedDots}</span>
                  <ShieldCheck className="w-3.5 h-3.5 text-[var(--aether-success-fg)] shrink-0" />
                </div>
              </div>

              {!passwordPrompt.vaultUnlocked && (
                <div className="p-2.5 rounded-xl bg-[var(--aether-warning-bg)] border border-amber-500/35 space-y-2">
                  <div className="flex items-center gap-1.5 text-[11px] font-medium text-[var(--aether-warning-fg)]">
                    <Lock className="w-3.5 h-3.5 shrink-0" />
                    <span>
                      {passwordPrompt.vaultInitialized
                        ? t('vault.unlockToSave')
                        : t('vault.setupToSave')}
                    </span>
                  </div>
                  <input
                    ref={masterInputRef}
                    type="password"
                    autoFocus
                    value={masterPass}
                    onChange={(e) => setMasterPass(e.target.value)}
                    placeholder={t('vault.masterPassPlaceholder')}
                    className="w-full h-8 px-2.5 rounded-lg bg-chrome-surface border border-chrome text-[12px] outline-none focus:border-accent"
                  />
                  {!passwordPrompt.vaultInitialized && (
                    <input
                      type="password"
                      value={confirmPass}
                      onChange={(e) => setConfirmPass(e.target.value)}
                      placeholder={t('vault.confirmPlaceholder')}
                      className="w-full h-8 px-2.5 rounded-lg bg-chrome-surface border border-chrome text-[12px] outline-none focus:border-accent"
                    />
                  )}
                </div>
              )}

              {errorMsg && <div className="text-[11px] text-[var(--aether-danger-fg)]">{errorMsg}</div>}
            </div>

            <div className="flex items-center gap-2 pt-1">
              <button
                type="submit"
                disabled={busy}
                className="flex-1 flex items-center justify-center gap-1.5 h-8 px-3 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90 disabled:opacity-50"
              >
                <Check className="w-3.5 h-3.5" />
                {passwordPrompt.mode === 'update' ? t('vault.updateBtn') : t('vault.saveBtn')}
              </button>
              <button
                type="button"
                onClick={handleDismissPrompt}
                className="h-8 px-3 rounded-xl bg-chrome-bg border border-chrome hover:bg-chrome-hover text-[12px] text-chrome-muted hover:text-chrome"
              >
                {t('vault.notNow')}
              </button>
            </div>
          </form>
        ) : (
          <div className="space-y-3">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 min-w-0">
                <span className="flex items-center justify-center w-7 h-7 rounded-lg bg-accent-soft text-accent shrink-0">
                  <KeyRound className="w-3.5 h-3.5" />
                </span>
                <div className="min-w-0">
                  <div className="text-[13px] font-semibold truncate">{t('vault.siteLogins')}</div>
                  {autofillState?.origin && (
                    <div className="text-[11px] text-chrome-muted truncate">
                      {autofillState.origin}
                    </div>
                  )}
                </div>
              </div>
              <button
                type="button"
                aria-label={t('common.close')}
                onClick={() => setActivePopover('none')}
                className="p-1 rounded-lg text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>

            {autofillState?.locked ? (
              <form onSubmit={handleUnlockAndFill} className="space-y-2">
                <p className="text-[11px] text-chrome-muted">{t('vault.lockedSiteHint')}</p>
                <input
                  ref={masterInputRef}
                  type="password"
                  autoFocus
                  value={masterPass}
                  onChange={(e) => setMasterPass(e.target.value)}
                  placeholder={t('vault.masterPassPlaceholder')}
                  className="w-full h-8 px-2.5 rounded-xl bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                />
                {!autofillState.initialized && (
                  <input
                    type="password"
                    value={confirmPass}
                    onChange={(e) => setConfirmPass(e.target.value)}
                    placeholder={t('vault.confirmPlaceholder')}
                    className="w-full h-8 px-2.5 rounded-xl bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                  />
                )}
                {errorMsg && <div className="text-[11px] text-[var(--aether-danger-fg)]">{errorMsg}</div>}
                <button
                  type="submit"
                  disabled={busy}
                  className="w-full flex items-center justify-center gap-1.5 h-8 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90 disabled:opacity-50"
                >
                  <Lock className="w-3.5 h-3.5" />
                  {t('vault.unlockAndFill')}
                </button>
              </form>
            ) : autofillState && autofillState.entries.length > 0 ? (
              <div className="space-y-1.5 max-h-56 overflow-y-auto">
                {autofillState.entries.map((entry) => (
                  <div
                    key={entry.id}
                    className="flex items-center justify-between gap-2 px-2.5 py-2 rounded-xl bg-chrome-bg border border-chrome hover:border-accent/60"
                  >
                    <button
                      type="button"
                      onClick={() => handleFillEntry(entry.id)}
                      className="flex-1 min-w-0 text-left flex items-center gap-2"
                    >
                      <User className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
                      <div className="min-w-0">
                        <div className="text-[12px] font-medium truncate text-chrome">
                          {entry.username || entry.title || entry.origin}
                        </div>
                        <div className="text-[10px] text-chrome-muted truncate">
                          {entry.title && entry.title !== entry.username
                            ? entry.title
                            : entry.origin}
                        </div>
                      </div>
                    </button>
                    <div className="flex items-center gap-1 shrink-0">
                      {entry.hasTotp && (
                        <button
                          type="button"
                          title={t('vault.copy2fa')}
                          onClick={() => handleCopyTotp(entry.id)}
                          className="flex items-center gap-1 px-2 py-1 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[10px] font-semibold text-accent"
                        >
                          <Copy className="w-3 h-3" />
                          2FA
                        </button>
                      )}
                      <button
                        type="button"
                        onClick={() => handleFillEntry(entry.id)}
                        className="px-2.5 py-1 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[11px] font-semibold hover:opacity-90"
                      >
                        {t('vault.fillBtn')}
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            ) : (
              <div className="text-[12px] text-chrome-muted py-2 text-center">
                {t('vault.noSiteLogins')}
              </div>
            )}

            <button
              type="button"
              onClick={() => openInternalPage('aether://vault')}
              className="w-full flex items-center justify-center gap-1.5 pt-2 border-t border-chrome text-[11px] font-medium text-chrome-muted hover:text-accent"
            >
              <ExternalLink className="w-3 h-3" />
              {t('vault.managePasswords')}
            </button>
          </div>
        )}
      </div>
    </div>
  );
};
