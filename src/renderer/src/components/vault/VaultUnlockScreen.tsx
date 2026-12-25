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

interface VaultUnlockScreenProps {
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
  const [seamlessUnlockFailed, setSeamlessUnlockFailed] = useState(false);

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

  // First-run onboarding: calm native desktop vertical selectable option rows (<= 1 card depth)
  if (isSetup && onSetupMode) {
    return (
      <div className="h-full flex items-center justify-center bg-tonal-surface-lowest text-chrome p-6 overflow-y-auto">
        <div className="w-full max-w-[640px] rounded-ae-2xl bg-tonal-surface-low shadow-ae-modal p-6 sm:p-7 space-y-5">
          <div className="flex items-start gap-3.5">
            <div className="w-11 h-11 rounded-ae-lg bg-tonal-teal-soft text-tonal-on-teal-soft flex items-center justify-center shrink-0">
              <ShieldCheck className="w-5 h-5" />
            </div>
            <div className="space-y-1 min-w-0 flex-1">
              <div className="flex flex-wrap items-center gap-2">
                <h1 className="font-display text-title font-bold tracking-[-0.02em] text-chrome">
                  {t('vault.createTitle')}
                </h1>
                <span className="inline-flex items-center gap-1 text-micro font-mono text-chrome-muted">
                  <Lock className="w-3 h-3 text-tonal-teal" />
                  AES-256-GCM · scrypt
                </span>
              </div>
              <p className="text-caption text-chrome-secondary leading-relaxed">
                {t('vault.onboardingSubtitle')}
              </p>
            </div>
          </div>

          {error && (
            <div
              role="alert"
              className="flex items-center gap-2 px-3.5 py-2.5 rounded-ae-lg bg-status-danger-bg border border-status-danger-border text-caption text-status-danger-fg"
            >
              <ShieldAlert className="w-4 h-4 shrink-0" />
              <span>{error}</span>
            </div>
          )}

          <div className="divide-y divide-[var(--aether-border)] border-t border-b border-chrome">
            {/* 1. Seamless Passwordless (Recommended) */}
            <div className="py-4 flex flex-col sm:flex-row sm:items-center gap-3.5">
              <div className="w-9 h-9 rounded-ae-lg bg-tonal-teal-soft text-tonal-on-teal-soft flex items-center justify-center shrink-0">
                <ShieldCheck className="w-4 h-4" />
              </div>
              <div className="space-y-0.5 flex-1 min-w-0">
                <div className="flex flex-wrap items-center gap-2">
                  <h2 className="text-body font-semibold text-chrome">
                    {t('vault.modeSeamlessTitle')}
                  </h2>
                  <span className="px-2 py-0.5 rounded-full bg-tonal-teal-soft text-tonal-on-teal-soft text-micro font-medium">
                    {t('vault.recommendedBadge')}
                  </span>
                </div>
                <p className="text-caption text-chrome-secondary leading-relaxed">
                  {t('vault.modeSeamlessDesc')}
                </p>
              </div>
              <button
                type="button"
                disabled={busy}
                onClick={() => void onSetupMode({ mode: 'device-seamless' })}
                className="aether-btn-primary h-9 px-4 shrink-0"
              >
                <Unlock className="w-3.5 h-3.5" />
                <span>{t('vault.modeSeamlessCta')}</span>
              </button>
            </div>

            {/* 2. Windows Hello / Biometric (only when available) */}
            {helloAvailable && (
              <div className="py-4 flex flex-col sm:flex-row sm:items-center gap-3.5">
                <div className="w-9 h-9 rounded-ae-lg bg-tonal-surface text-tonal-teal flex items-center justify-center shrink-0">
                  <Fingerprint className="w-4 h-4" />
                </div>
                <div className="space-y-0.5 flex-1 min-w-0">
                  <h2 className="text-body font-semibold text-chrome">
                    {t('vault.modeHelloTitle')}
                  </h2>
                  <p className="text-caption text-chrome-secondary leading-relaxed">
                    {t('vault.modeHelloDesc')}
                  </p>
                </div>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void onSetupMode({ mode: 'device-hello' })}
                  className="aether-btn-secondary h-9 px-4 shrink-0"
                >
                  <Fingerprint className="w-3.5 h-3.5 text-tonal-teal" />
                  <span>{t('vault.modeHelloCta')}</span>
                </button>
              </div>
            )}

            {/* 3. Master Password (Zero-Knowledge, expandable form) */}
            <div className="py-4 space-y-3.5">
              <div className="flex flex-col sm:flex-row sm:items-center gap-3.5">
                <div className="w-9 h-9 rounded-ae-lg bg-tonal-surface text-chrome-secondary flex items-center justify-center shrink-0">
                  <KeyRound className="w-4 h-4" />
                </div>
                <div className="space-y-0.5 flex-1 min-w-0">
                  <h2 className="text-body font-semibold text-chrome">
                    {t('vault.modeMasterTitle')}
                  </h2>
                  <p className="text-caption text-chrome-secondary leading-relaxed">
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
                  className="aether-btn-secondary h-9 px-4 shrink-0"
                >
                  <span>{t('vault.modeMasterCta')}</span>
                  {masterExpanded ? (
                    <ChevronUp className="w-4 h-4" />
                  ) : (
                    <ChevronDown className="w-4 h-4" />
                  )}
                </button>
              </div>

              {masterExpanded && (
                <form
                  onSubmit={handleMasterSubmit}
                  className="pt-2 sm:ps-[50px] space-y-3"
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
                        className="aether-input h-10 pe-10 text-body"
                      />
                      <button
                        type="button"
                        disabled={busy}
                        aria-label={showMaster ? t('vault.hidePassword') : t('vault.showPassword')}
                        aria-pressed={showMaster}
                        onClick={() => setShowMaster((v) => !v)}
                        className="absolute end-2 top-1/2 -translate-y-1/2 p-1 rounded-ae-md text-chrome-muted hover:text-chrome"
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
                      className="aether-input h-10 text-body"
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
                      className="aether-btn-primary px-5 h-10 text-body"
                    >
                      <Unlock className="w-4 h-4" />
                      <span>{t('vault.initBtn')}</span>
                    </button>
                  </div>
                </form>
              )}
            </div>
          </div>
        </div>
      </div>
    );
  }

  // Adaptive Unlock: device-seamless
  if (!isSetup && protectionMode === 'device-seamless') {
    return (
      <div className="h-full flex items-center justify-center bg-tonal-surface-lowest text-chrome p-6 overflow-y-auto">
        <div className="w-full max-w-[400px] rounded-ae-2xl bg-tonal-surface-low shadow-ae-modal p-7 space-y-5 text-center">
          <div className="flex flex-col items-center space-y-2.5">
            <div className="w-12 h-12 rounded-ae-xl bg-tonal-teal-soft text-tonal-on-teal-soft flex items-center justify-center">
              <ShieldCheck className="w-6 h-6" />
            </div>
            <div className="space-y-1">
              <h1 className="font-display text-title font-bold tracking-[-0.02em] text-chrome">
                {t('vault.unlockTitle')}
              </h1>
              <p className="text-caption text-chrome-secondary leading-relaxed">
                {t('vault.modeSeamlessDesc')}
              </p>
            </div>
            <span className="inline-flex items-center gap-1.5 text-micro font-mono text-tonal-teal">
              <ShieldCheck className="w-3 h-3" />
              {t('vault.modeSeamlessBadge')}
            </span>
          </div>

          {error && (
            <div
              role="alert"
              className="flex items-center gap-2 px-3 py-2 rounded-ae-lg bg-status-danger-bg border border-status-danger-border text-caption text-status-danger-fg text-start"
            >
              <ShieldAlert className="w-4 h-4 shrink-0" />
              <span>{error}</span>
            </div>
          )}

          <button
            type="button"
            disabled={busy}
            onClick={() => {
              void (async () => {
                const ok = await onUnlockDevice?.();
                if (!ok) setSeamlessUnlockFailed(true);
                else setSeamlessUnlockFailed(false);
              })();
            }}
            className="aether-btn-primary w-full h-10 text-body"
          >
            <Unlock className="w-4 h-4" />
            <span>{t('vault.unlockDeviceBtn')}</span>
          </button>

          {(seamlessUnlockFailed || Boolean(error) || showRecoveryInput) && (
            <div className="space-y-3 pt-3 border-t border-chrome text-start">
              <button
                type="button"
                aria-expanded={showRecoveryInput}
                onClick={() => {
                  onSetError('');
                  setShowRecoveryInput((v) => !v);
                }}
                className="w-full flex items-center justify-center gap-1.5 text-caption font-medium text-chrome-secondary hover:text-chrome transition-colors"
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
                    dir="ltr"
                    autoComplete="off"
                    spellCheck={false}
                    disabled={busy || lockoutSecs > 0}
                    value={recoveryKeyInput}
                    onChange={(e) => setRecoveryKeyInput(e.target.value)}
                    placeholder={t('vault.recoveryKeyPlaceholder')}
                    aria-label={t('vault.recoveryKeyPlaceholder')}
                    className="aether-input h-10 font-mono text-caption [unicode-bidi:isolate]"
                  />
                  <button
                    type="submit"
                    disabled={busy || lockoutSecs > 0 || !onUnlockDevice}
                    className="aether-btn-secondary w-full h-9 text-caption font-semibold"
                  >
                    <Unlock className="w-3.5 h-3.5" />
                    <span>{t('vault.unlockBtn')}</span>
                  </button>
                </form>
              )}
            </div>
          )}
        </div>
      </div>
    );
  }

  // Adaptive Unlock: device-hello (biometric/PIN + expandable Recovery Key)
  if (!isSetup && protectionMode === 'device-hello') {
    return (
      <div className="h-full flex items-center justify-center bg-tonal-surface-lowest text-chrome p-6 overflow-y-auto">
        <div className="w-full max-w-[400px] rounded-ae-2xl bg-tonal-surface-low shadow-ae-modal p-7 space-y-5">
          <div className="flex flex-col items-center text-center space-y-2.5">
            <div className="w-12 h-12 rounded-ae-xl bg-tonal-teal-soft text-tonal-on-teal-soft flex items-center justify-center">
              <Fingerprint className="w-6 h-6" />
            </div>
            <div className="space-y-1">
              <h1 className="font-display text-title font-bold tracking-[-0.02em] text-chrome">
                {t('vault.unlockTitle')}
              </h1>
              <p className="text-caption text-chrome-secondary leading-relaxed">
                {t('vault.modeHelloDesc')}
              </p>
            </div>
            <span className="inline-flex items-center gap-1.5 text-micro font-mono text-tonal-teal">
              <Lock className="w-3 h-3" />
              {t('vault.modeHelloBadge')}
            </span>
          </div>

          {lockoutSecs > 0 && (
            <div
              role="alert"
              className="flex items-center gap-2.5 px-3.5 py-2.5 rounded-ae-lg bg-status-danger-bg border border-status-danger-border text-status-danger-fg text-caption"
            >
              <AlertTriangle className="w-4 h-4 shrink-0" />
              <span className="tabular-nums font-medium">
                {t('vault.lockedOut', { secs: lockoutSecs })}
              </span>
            </div>
          )}

          {error && (
            <div
              role="alert"
              className="flex items-center gap-2 px-3 py-2 rounded-ae-lg bg-status-danger-bg border border-status-danger-border text-caption text-status-danger-fg"
            >
              <ShieldAlert className="w-4 h-4 shrink-0" />
              <span>{error}</span>
            </div>
          )}

          <button
            type="button"
            disabled={busy || lockoutSecs > 0 || !onUnlockHello}
            onClick={() => void handleHelloUnlock()}
            className="aether-btn-primary w-full h-10 text-body"
          >
            <Fingerprint className="w-4 h-4" />
            <span>{t('vault.unlockHelloBtn')}</span>
          </button>

          <div className="space-y-3 pt-3 border-t border-chrome">
            <button
              type="button"
              aria-expanded={showRecoveryInput}
              onClick={() => {
                onSetError('');
                setShowRecoveryInput((v) => !v);
              }}
              className="w-full flex items-center justify-center gap-1.5 text-caption font-medium text-chrome-secondary hover:text-chrome transition-colors"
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
                  dir="ltr"
                  autoComplete="off"
                  spellCheck={false}
                  disabled={busy || lockoutSecs > 0}
                  value={recoveryKeyInput}
                  onChange={(e) => setRecoveryKeyInput(e.target.value)}
                  placeholder={t('vault.recoveryKeyPlaceholder')}
                  aria-label={t('vault.recoveryKeyPlaceholder')}
                  className="aether-input h-10 font-mono text-caption [unicode-bidi:isolate]"
                />
                <button
                  type="submit"
                  disabled={busy || lockoutSecs > 0 || !onUnlockDevice}
                  className="aether-btn-secondary w-full h-9 text-caption font-semibold"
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
    <div className="h-full flex items-center justify-center bg-tonal-surface-lowest text-chrome p-6 overflow-y-auto">
      <div className="w-full max-w-[400px] rounded-ae-2xl bg-tonal-surface-low shadow-ae-modal p-7 space-y-5">
        <div className="flex flex-col items-center text-center space-y-2.5">
          <div className="w-12 h-12 rounded-ae-xl bg-tonal-teal-soft text-tonal-on-teal-soft flex items-center justify-center">
            {isSetup ? (
              <ShieldCheck className="w-6 h-6" />
            ) : (
              <KeyRound className="w-6 h-6" />
            )}
          </div>
          <div className="space-y-1">
            <h1 className="font-display text-title font-bold tracking-[-0.02em] text-chrome">
              {isSetup ? t('vault.createTitle') : t('vault.unlockTitle')}
            </h1>
            <p className="text-caption text-chrome-secondary leading-relaxed">
              {t('vault.desc')}
            </p>
          </div>
          <span className="inline-flex items-center gap-1.5 text-micro font-mono text-chrome-muted">
            <Lock className="w-3 h-3 text-tonal-teal" />
            AES-256-GCM · scrypt
          </span>
        </div>

        {lockoutSecs > 0 && (
          <div
            role="alert"
            className="flex items-center gap-2.5 px-3.5 py-2.5 rounded-ae-lg bg-status-danger-bg border border-status-danger-border text-status-danger-fg text-caption"
          >
            <AlertTriangle className="w-4 h-4 shrink-0 text-status-danger-fg" />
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
              className="aether-input h-10 pe-10 text-body"
            />
            <button
              type="button"
              disabled={busy || lockoutSecs > 0}
              aria-label={showMaster ? t('vault.hidePassword') : t('vault.showPassword')}
              aria-pressed={showMaster}
              onClick={() => setShowMaster((v) => !v)}
              className="absolute end-2 top-1/2 -translate-y-1/2 p-1 rounded-ae-md text-chrome-muted hover:text-chrome hover:bg-tonal-surface disabled:opacity-40 disabled:cursor-not-allowed"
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
                className="aether-input h-10 text-body"
              />
            </>
          )}

          {error && (
            <div
              role="alert"
              className="flex items-center gap-2 px-3 py-2 rounded-ae-lg bg-status-danger-bg border border-status-danger-border text-caption text-status-danger-fg"
            >
              <ShieldAlert className="w-4 h-4 shrink-0 text-status-danger-fg" />
              <span>{error}</span>
            </div>
          )}

          <button
            type="submit"
            disabled={busy || lockoutSecs > 0}
            className="aether-btn-primary w-full h-10 text-body"
          >
            <Unlock className="w-4 h-4" />
            {isSetup ? t('vault.initBtn') : t('vault.unlockBtn')}
          </button>

          {showHelloUnlock && (
            <button
              type="button"
              disabled={busy || lockoutSecs > 0}
              onClick={() => void handleHelloUnlock()}
              className="aether-btn-secondary w-full h-10 text-body font-semibold"
            >
              <Fingerprint className="w-4 h-4 text-tonal-teal" />
              {t('vault.unlockHelloBtn')}
            </button>
          )}
        </form>
      </div>
    </div>
  );
};
