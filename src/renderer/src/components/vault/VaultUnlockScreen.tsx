import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  ChevronDown,
  ChevronUp,
  Eye,
  EyeOff,
  Fingerprint,
  KeyRound,
  Lock,
  ShieldAlert,
  ShieldCheck,
  Zap,
  Unlock,
} from 'lucide-react';
import type {
  VaultHelloStatus,
  VaultModeActionResult,
  VaultProtectionMode,
  VaultSetupModePayload,
} from '@shared/security-types';
import { useI18n } from '../../i18n';
import { Checkbox } from '../Checkbox';
import { PasswordStrengthMeter } from './PasswordStrengthMeter';
import { MIN_MASTER_PASSWORD_LENGTH, scorePasswordStrength } from './vaultUtils';

export interface VaultUnlockScreenProps {
  isSetup: boolean;
  busy: boolean;
  lockoutSecs: number;
  error: string;
  onSetError: (err: string) => void;
  onSetup: (masterPassword: string) => Promise<boolean>;
  onUnlock: (masterPassword: string) => Promise<boolean>;
  helloStatus?: VaultHelloStatus;
  onUnlockHello?: () => Promise<boolean>;
  protectionMode?: VaultProtectionMode;
  onSetupMode?: (payload: VaultSetupModePayload) => Promise<VaultModeActionResult>;
  onUnlockDevice?: (recoveryKey?: string) => Promise<boolean>;
}

export const VaultUnlockScreen: React.FC<VaultUnlockScreenProps> = ({
  isSetup,
  busy,
  lockoutSecs,
  error,
  onSetError,
  onSetup,
  onUnlock,
  helloStatus,
  onUnlockHello,
  protectionMode,
  onSetupMode,
  onUnlockDevice,
}) => {
  const { t } = useI18n();
  const [masterPassword, setMasterPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [showMaster, setShowMaster] = useState(false);
  const [enableHelloDuringSetup, setEnableHelloDuringSetup] = useState(false);
  const [masterExpanded, setMasterExpanded] = useState(false);

  const [showRecoveryInput, setShowRecoveryInput] = useState(false);
  const [recoveryKeyInput, setRecoveryKeyInput] = useState('');

  const masterInputRef = useRef<HTMLInputElement>(null);
  const recoveryInputRef = useRef<HTMLInputElement>(null);

  const helloAvailable = Boolean(helloStatus?.available);
  const showHelloUnlock = Boolean(
    !isSetup && helloStatus?.available && helloStatus?.enabled && onUnlockHello
  );

  const masterStrength = useMemo(() => scorePasswordStrength(masterPassword), [masterPassword]);

  useEffect(() => {
    if (lockoutSecs > 0) {
      setMasterPassword('');
      setConfirmPassword('');
      setRecoveryKeyInput('');
      setShowMaster(false);
    }
  }, [lockoutSecs > 0]);

  const handleHelloUnlock = async () => {
    if (!onUnlockHello || busy || lockoutSecs > 0) return;
    const ok = await onUnlockHello();
    if (!ok) {
      masterInputRef.current?.focus();
    }
  };

  const handleMasterSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (isSetup) {
      onSetError('');
      if (masterPassword.length < MIN_MASTER_PASSWORD_LENGTH) {
        onSetError(t('vault.minLengthError'));
        return;
      }
      if (masterPassword !== confirmPassword) {
        onSetError(t('vault.mismatch'));
        return;
      }
      if (onSetupMode) {
        const res = await onSetupMode({
          mode: 'master-password',
          masterPassword,
          enableHello: helloAvailable ? enableHelloDuringSetup : false,
        });
        if (res.ok) {
          setMasterPassword('');
          setConfirmPassword('');
        }
        return;
      }
      const ok = await onSetup(masterPassword);
      if (ok) {
        setMasterPassword('');
        setConfirmPassword('');
      }
      return;
    }

    if (lockoutSecs > 0) return;
    const ok = await onUnlock(masterPassword);
    if (ok) {
      setMasterPassword('');
    }
  };

  const handleRecoverySubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!onUnlockDevice || busy || lockoutSecs > 0) return;
    const cleaned = recoveryKeyInput.trim();
    if (!cleaned) {
      onSetError(t('vault.recoveryKeyInvalid'));
      return;
    }
    const ok = await onUnlockDevice(cleaned);
    if (ok) {
      setRecoveryKeyInput('');
    } else {
      recoveryInputRef.current?.focus();
    }
  };

  // First-run 3-mode onboarding when onSetupMode is provided
  if (isSetup && onSetupMode) {
    return (
      <div className="h-full flex items-center justify-center bg-[var(--aether-tonal-surface-lowest)] text-chrome p-6 overflow-y-auto">
        <div className="w-full max-w-[820px] rounded-r-2xl bg-[var(--aether-tonal-surface-low)] border border-[var(--aether-border)] shadow-[var(--aether-shadow-modal)] p-7 space-y-6">
          <div className="flex flex-col items-center text-center space-y-2.5">
            <div className="w-14 h-14 rounded-r-xl bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
              <ShieldCheck className="w-7 h-7" />
            </div>
            <div className="space-y-1">
              <h1 className="text-[20px] font-bold tracking-tight text-chrome">
                {t('vault.createTitle')}
              </h1>
              <p className="text-[12.5px] text-chrome-secondary leading-relaxed max-w-lg">
                {t('vault.onboardingSubtitle')}
              </p>
            </div>
            <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-[11px] font-mono text-chrome-muted">
              <Lock className="w-3 h-3 text-[var(--aether-tonal-teal)]" />
              AES-256-GCM · scrypt
            </span>
          </div>

          {error && (
            <div className="flex items-center gap-2 px-3.5 py-2.5 rounded-r-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[12px] text-[var(--aether-danger-fg)]">
              <ShieldAlert className="w-4 h-4 shrink-0" />
              <span>{error}</span>
            </div>
          )}

          <div className={`grid gap-3.5 ${helloAvailable ? 'grid-cols-1 md:grid-cols-3' : 'grid-cols-1 md:grid-cols-2'}`}>
            {/* 1. Seamless Passwordless (Recommended) */}
            <div className="rounded-r-2xl bg-tonal-tile ring-2 ring-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)] p-5 flex flex-col gap-3">
              <div className="flex items-center justify-between gap-2 flex-wrap">
                <div className="w-9 h-9 rounded-r-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center shrink-0">
                  <Zap className="w-4 h-4" />
                </div>
                <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11px] font-semibold">
                  {t('vault.recommendedBadge')}
                </span>
              </div>
              <div className="space-y-1 flex-1">
                <h2 className="text-[14.5px] font-bold text-chrome">
                  {t('vault.modeSeamlessTitle')}
                </h2>
                <span className="inline-block text-[11px] font-mono text-[var(--aether-tonal-teal)] font-semibold">
                  {t('vault.modeSeamlessBadge')}
                </span>
                <p className="text-[12px] text-chrome-secondary leading-relaxed pt-1">
                  {t('vault.modeSeamlessDesc')}
                </p>
              </div>
              <button
                type="button"
                disabled={busy}
                onClick={() => void onSetupMode({ mode: 'device-seamless' })}
                className="w-full flex items-center justify-center gap-2 h-10 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12.5px] font-semibold hover:opacity-95 disabled:opacity-50 transition-opacity"
              >
                <Unlock className="w-4 h-4" />
                <span>{t('vault.modeSeamlessCta')}</span>
              </button>
            </div>

            {/* 2. Windows Hello / Biometric (only when available) */}
            {helloAvailable && (
              <div className="rounded-r-2xl bg-tonal-tile border border-[var(--aether-border)] shadow-[var(--aether-shadow-rest)] p-5 flex flex-col gap-3">
                <div className="flex items-center justify-between gap-2">
                  <div className="w-9 h-9 rounded-r-lg bg-[var(--aether-tonal-surface)] text-[var(--aether-tonal-teal)] flex items-center justify-center shrink-0">
                    <Fingerprint className="w-4 h-4" />
                  </div>
                  <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-semibold">
                    {t('vault.modeHelloBadge')}
                  </span>
                </div>
                <div className="space-y-1 flex-1">
                  <h2 className="text-[14.5px] font-bold text-chrome">
                    {t('vault.modeHelloTitle')}
                  </h2>
                  <p className="text-[12px] text-chrome-secondary leading-relaxed pt-1">
                    {t('vault.modeHelloDesc')}
                  </p>
                </div>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void onSetupMode({ mode: 'device-hello' })}
                  className="w-full flex items-center justify-center gap-2 h-10 rounded-r-lg bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-chrome text-[12.5px] font-semibold disabled:opacity-50 transition-colors"
                >
                  <Fingerprint className="w-4 h-4 text-[var(--aether-tonal-teal)]" />
                  <span>{t('vault.modeHelloCta')}</span>
                </button>
              </div>
            )}

            {/* 3. Master Password (Zero-Knowledge, expandable form) */}
            <div className="rounded-r-2xl bg-tonal-tile border border-[var(--aether-border)] shadow-[var(--aether-shadow-rest)] p-5 flex flex-col gap-3">
              <div className="flex items-center justify-between gap-2">
                <div className="w-9 h-9 rounded-r-lg bg-[var(--aether-tonal-surface)] text-chrome-secondary flex items-center justify-center shrink-0">
                  <KeyRound className="w-4 h-4" />
                </div>
                <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-surface)] text-chrome-secondary text-[11px] font-semibold">
                  {t('vault.modeMasterBadge')}
                </span>
              </div>
              <div className="space-y-1 flex-1">
                <h2 className="text-[14.5px] font-bold text-chrome">
                  {t('vault.modeMasterTitle')}
                </h2>
                <p className="text-[12px] text-chrome-secondary leading-relaxed pt-1">
                  {t('vault.modeMasterDesc')}
                </p>
              </div>
              <button
                type="button"
                aria-expanded={masterExpanded}
                disabled={busy}
                onClick={() => {
                  onSetError('');
                  setMasterExpanded((v) => !v);
                }}
                className="w-full flex items-center justify-center gap-1.5 h-10 rounded-r-lg bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-chrome text-[12.5px] font-semibold disabled:opacity-50 transition-colors"
              >
                <span>{t('vault.modeMasterCta')}</span>
                {masterExpanded ? (
                  <ChevronUp className="w-4 h-4" />
                ) : (
                  <ChevronDown className="w-4 h-4" />
                )}
              </button>
            </div>
          </div>

          {masterExpanded && (
            <form
              onSubmit={handleMasterSubmit}
              className="rounded-r-2xl bg-tonal-tile border border-[var(--aether-border)] shadow-[var(--aether-shadow-rest)] p-5 space-y-3.5"
            >
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                <div className="relative">
                  <input
                    ref={masterInputRef}
                    type={showMaster ? 'text' : 'password'}
                    autoFocus
                    required
                    disabled={busy}
                    value={masterPassword}
                    onChange={(e) => setMasterPassword(e.target.value)}
                    placeholder={t('vault.masterPlaceholder')}
                    aria-label={t('vault.masterPlaceholder')}
                    className="w-full h-10 px-3.5 pe-10 rounded-r-lg bg-[var(--aether-tonal-surface-low)] border border-transparent text-[13px] text-chrome focus:border-[var(--aether-tonal-indigo)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
                  />
                  <button
                    type="button"
                    disabled={busy}
                    aria-label={showMaster ? t('vault.hidePassword') : t('vault.showPassword')}
                    aria-pressed={showMaster}
                    onClick={() => setShowMaster((v) => !v)}
                    className="absolute end-2.5 top-1/2 -translate-y-1/2 p-1 rounded-[8px] text-chrome-muted hover:text-chrome"
                  >
                    {showMaster ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                  </button>
                </div>
                <input
                  type={showMaster ? 'text' : 'password'}
                  required
                  disabled={busy}
                  value={confirmPassword}
                  onChange={(e) => setConfirmPassword(e.target.value)}
                  placeholder={t('vault.confirmPlaceholder')}
                  aria-label={t('vault.confirmPlaceholder')}
                  className="w-full h-10 px-3.5 rounded-r-lg bg-[var(--aether-tonal-surface-low)] border border-transparent text-[13px] text-chrome focus:border-[var(--aether-tonal-indigo)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
                />
              </div>

              <PasswordStrengthMeter
                length={masterPassword.length}
                level={masterStrength.level}
                bits={masterStrength.bits}
              />

              {helloAvailable && (
                <Checkbox
                  checked={enableHelloDuringSetup}
                  disabled={busy}
                  onChange={setEnableHelloDuringSetup}
                  label={t('vault.enableHelloDuringSetup')}
                />
              )}

              <div className="flex justify-end">
                <button
                  type="submit"
                  disabled={busy}
                  className="inline-flex items-center justify-center gap-2 px-5 h-10 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[13px] font-semibold hover:opacity-95 disabled:opacity-50"
                >
                  <Unlock className="w-4 h-4" />
                  <span>{t('vault.initBtn')}</span>
                </button>
              </div>
            </form>
          )}
        </div>
      </div>
    );
  }

  // Adaptive Unlock: device-seamless
  if (!isSetup && protectionMode === 'device-seamless') {
    return (
      <div className="h-full flex items-center justify-center bg-[var(--aether-tonal-surface-lowest)] text-chrome p-6 overflow-y-auto">
        <div className="w-full max-w-[400px] rounded-r-2xl bg-[var(--aether-tonal-surface-low)] border border-[var(--aether-border)] shadow-[var(--aether-shadow-modal)] p-7 space-y-5 text-center">
          <div className="flex flex-col items-center space-y-2.5">
            <div className="w-14 h-14 rounded-r-xl bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
              <ShieldCheck className="w-7 h-7" />
            </div>
            <div className="space-y-1">
              <h1 className="text-[19px] font-bold tracking-tight text-chrome">
                {t('vault.unlockTitle')}
              </h1>
              <p className="text-[12.5px] text-chrome-secondary leading-relaxed">
                {t('vault.modeSeamlessDesc')}
              </p>
            </div>
            <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-[11px] font-mono text-[var(--aether-tonal-teal)]">
              <Zap className="w-3 h-3" />
              {t('vault.modeSeamlessBadge')}
            </span>
          </div>

          {error && (
            <div className="flex items-center gap-2 px-3 py-2 rounded-r-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[12px] text-[var(--aether-danger-fg)] text-start">
              <ShieldAlert className="w-4 h-4 shrink-0" />
              <span>{error}</span>
            </div>
          )}

          <button
            type="button"
            disabled={busy}
            onClick={() => void onUnlockDevice?.()}
            className="w-full flex items-center justify-center gap-2 h-10 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[13px] font-semibold hover:opacity-95 disabled:opacity-50"
          >
            <Unlock className="w-4 h-4" />
            <span>{t('vault.unlockDeviceBtn')}</span>
          </button>
        </div>
      </div>
    );
  }

  // Adaptive Unlock: device-hello (biometric/PIN + expandable Recovery Key)
  if (!isSetup && protectionMode === 'device-hello') {
    return (
      <div className="h-full flex items-center justify-center bg-[var(--aether-tonal-surface-lowest)] text-chrome p-6 overflow-y-auto">
        <div className="w-full max-w-[400px] rounded-r-2xl bg-[var(--aether-tonal-surface-low)] border border-[var(--aether-border)] shadow-[var(--aether-shadow-modal)] p-7 space-y-5">
          <div className="flex flex-col items-center text-center space-y-2.5">
            <div className="w-14 h-14 rounded-r-xl bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
              <Fingerprint className="w-7 h-7" />
            </div>
            <div className="space-y-1">
              <h1 className="text-[19px] font-bold tracking-tight text-chrome">
                {t('vault.unlockTitle')}
              </h1>
              <p className="text-[12.5px] text-chrome-secondary leading-relaxed">
                {t('vault.modeHelloDesc')}
              </p>
            </div>
            <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-[11px] font-mono text-[var(--aether-tonal-teal)]">
              <Lock className="w-3 h-3" />
              {t('vault.modeHelloBadge')}
            </span>
          </div>

          {lockoutSecs > 0 && (
            <div className="flex items-center gap-2.5 px-3.5 py-2.5 rounded-r-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[12px]">
              <AlertTriangle className="w-4 h-4 shrink-0" />
              <span className="tabular-nums font-medium">
                {t('vault.lockedOut', { secs: lockoutSecs })}
              </span>
            </div>
          )}

          {error && (
            <div className="flex items-center gap-2 px-3 py-2 rounded-r-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[12px] text-[var(--aether-danger-fg)]">
              <ShieldAlert className="w-4 h-4 shrink-0" />
              <span>{error}</span>
            </div>
          )}

          <button
            type="button"
            disabled={busy || lockoutSecs > 0 || !onUnlockHello}
            onClick={() => void handleHelloUnlock()}
            className="w-full flex items-center justify-center gap-2 h-10 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[13px] font-semibold hover:opacity-95 disabled:opacity-50"
          >
            <Fingerprint className="w-4 h-4" />
            <span>{t('vault.unlockHelloBtn')}</span>
          </button>

          <div className="space-y-3 pt-1 border-t border-[var(--aether-border)]">
            <button
              type="button"
              aria-expanded={showRecoveryInput}
              onClick={() => {
                onSetError('');
                setShowRecoveryInput((v) => !v);
              }}
              className="w-full flex items-center justify-center gap-1.5 text-[12px] font-medium text-chrome-secondary hover:text-chrome transition-colors"
            >
              <KeyRound className="w-3.5 h-3.5" />
              <span>{t('vault.unlockRecoveryToggle')}</span>
              {showRecoveryInput ? (
                <ChevronUp className="w-3.5 h-3.5" />
              ) : (
                <ChevronDown className="w-3.5 h-3.5" />
              )}
            </button>

            {showRecoveryInput && (
              <form onSubmit={handleRecoverySubmit} className="space-y-2.5">
                <input
                  ref={recoveryInputRef}
                  type="text"
                  autoComplete="off"
                  spellCheck={false}
                  disabled={busy || lockoutSecs > 0}
                  value={recoveryKeyInput}
                  onChange={(e) => setRecoveryKeyInput(e.target.value)}
                  placeholder={t('vault.recoveryKeyPlaceholder')}
                  aria-label={t('vault.recoveryKeyPlaceholder')}
                  className="w-full h-10 px-3.5 rounded-r-lg bg-tonal-tile border border-transparent text-[12px] font-mono text-chrome focus:border-[var(--aether-tonal-indigo)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 shadow-[var(--aether-shadow-rest)] disabled:opacity-50"
                />
                <button
                  type="submit"
                  disabled={busy || lockoutSecs > 0 || !onUnlockDevice}
                  className="w-full flex items-center justify-center gap-2 h-9 rounded-r-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome text-[12.5px] font-semibold shadow-[var(--aether-shadow-rest)] disabled:opacity-50"
                >
                  <Unlock className="w-3.5 h-3.5" />
                  <span>{t('vault.unlockBtn')}</span>
                </button>
              </form>
            )}
          </div>
        </div>
      </div>
    );
  }

  // Legacy / master-password setup & unlock (100% compatible with v28-vault-hello.test.tsx)
  return (
    <div className="h-full flex items-center justify-center bg-[var(--aether-tonal-surface-lowest)] text-chrome p-6 overflow-y-auto">
      <div className="w-full max-w-[400px] rounded-r-2xl bg-[var(--aether-tonal-surface-low)] border border-[var(--aether-border)] shadow-[var(--aether-shadow-modal)] p-7 space-y-5">
        <div className="flex flex-col items-center text-center space-y-2.5">
          <div className="w-14 h-14 rounded-r-xl bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
            {isSetup ? (
              <ShieldCheck className="w-7 h-7" />
            ) : (
              <KeyRound className="w-7 h-7" />
            )}
          </div>
          <div className="space-y-1">
            <h1 className="text-[19px] font-bold tracking-tight text-chrome">
              {isSetup ? t('vault.createTitle') : t('vault.unlockTitle')}
            </h1>
            <p className="text-[12.5px] text-chrome-secondary leading-relaxed">
              {t('vault.desc')}
            </p>
          </div>
          <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-[11px] font-mono text-chrome-muted">
            <Lock className="w-3 h-3 text-[var(--aether-tonal-teal)]" />
            AES-256-GCM · scrypt
          </span>
        </div>

        {lockoutSecs > 0 && (
          <div className="flex items-center gap-2.5 px-3.5 py-2.5 rounded-r-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[12px]">
            <AlertTriangle className="w-4 h-4 shrink-0 text-[var(--aether-danger-fg)]" />
            <span className="tabular-nums font-medium">
              {t('vault.lockedOut', { secs: lockoutSecs })}
            </span>
          </div>
        )}

        <form onSubmit={handleMasterSubmit} className="space-y-3.5">
          <div className="relative">
            <input
              ref={masterInputRef}
              type={showMaster ? 'text' : 'password'}
              autoFocus
              required
              disabled={busy || lockoutSecs > 0}
              value={masterPassword}
              onChange={(e) => setMasterPassword(e.target.value)}
              placeholder={t('vault.masterPlaceholder')}
              aria-label={t('vault.masterPlaceholder')}
              className="w-full h-10 px-3.5 pe-10 rounded-r-lg bg-tonal-tile border border-transparent text-[13px] text-chrome focus:border-[var(--aether-tonal-indigo)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 shadow-[var(--aether-shadow-rest)] disabled:opacity-50"
            />
            <button
              type="button"
              disabled={busy || lockoutSecs > 0}
              aria-label={showMaster ? t('vault.hidePassword') : t('vault.showPassword')}
              aria-pressed={showMaster}
              onClick={() => setShowMaster((v) => !v)}
              className="absolute end-2.5 top-1/2 -translate-y-1/2 p-1 rounded-[8px] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] disabled:opacity-40 disabled:cursor-not-allowed"
            >
              {showMaster ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
            </button>
          </div>

          {isSetup && (
            <>
              <PasswordStrengthMeter
                length={masterPassword.length}
                level={masterStrength.level}
                bits={masterStrength.bits}
              />

              <input
                type={showMaster ? 'text' : 'password'}
                required
                disabled={busy}
                value={confirmPassword}
                onChange={(e) => setConfirmPassword(e.target.value)}
                placeholder={t('vault.confirmPlaceholder')}
                aria-label={t('vault.confirmPlaceholder')}
                className="w-full h-10 px-3.5 rounded-r-lg bg-tonal-tile border border-transparent text-[13px] text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
              />
            </>
          )}

          {error && (
            <div className="flex items-center gap-2 px-3 py-2 rounded-r-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[12px] text-[var(--aether-danger-fg)]">
              <ShieldAlert className="w-4 h-4 shrink-0 text-[var(--aether-danger-fg)]" />
              <span>{error}</span>
            </div>
          )}

          <button
            type="submit"
            disabled={busy || lockoutSecs > 0}
            className="w-full flex items-center justify-center gap-2 h-10 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[13px] font-semibold hover:opacity-95 disabled:opacity-50"
          >
            <Unlock className="w-4 h-4" />
            {isSetup ? t('vault.initBtn') : t('vault.unlockBtn')}
          </button>

          {showHelloUnlock && (
            <button
              type="button"
              disabled={busy || lockoutSecs > 0}
              onClick={() => void handleHelloUnlock()}
              className="w-full flex items-center justify-center gap-2 h-10 rounded-r-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome text-[13px] font-semibold shadow-[var(--aether-shadow-rest)] disabled:opacity-50 transition-colors"
            >
              <Fingerprint className="w-4 h-4 text-[var(--aether-tonal-teal)]" />
              {t('vault.unlockHelloBtn')}
            </button>
          )}
        </form>
      </div>
    </div>
  );
};
