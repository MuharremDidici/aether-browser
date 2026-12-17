import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  Eye,
  EyeOff,
  Fingerprint,
  KeyRound,
  Lock,
  ShieldAlert,
  ShieldCheck,
  Unlock,
} from 'lucide-react';
import type { VaultHelloStatus } from '@shared/security-types';
import { useI18n } from '../../i18n';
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
}) => {
  const { t } = useI18n();
  const [masterPassword, setMasterPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [showMaster, setShowMaster] = useState(false);
  const masterInputRef = useRef<HTMLInputElement>(null);

  const showHelloUnlock = Boolean(!isSetup && helloStatus?.available && helloStatus?.enabled && onUnlockHello);

  const handleHelloUnlock = async () => {
    if (!onUnlockHello || busy || lockoutSecs > 0) return;
    const ok = await onUnlockHello();
    if (!ok) {
      masterInputRef.current?.focus();
    }
  };

  const masterStrength = useMemo(() => scorePasswordStrength(masterPassword), [masterPassword]);

  useEffect(() => {
    if (lockoutSecs > 0) {
      setMasterPassword('');
      setConfirmPassword('');
      setShowMaster(false);
    }
  }, [lockoutSecs > 0]);

  const handleSubmit = async (e: React.FormEvent) => {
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

  return (
    <div className="h-full flex items-center justify-center bg-[var(--aether-tonal-surface-lowest)] text-chrome p-6 overflow-y-auto">
      <div className="w-full max-w-[400px] rounded-[18px] bg-[var(--aether-tonal-surface-low)] border border-[var(--aether-border)] shadow-[var(--aether-shadow-modal)] p-7 space-y-5">
        <div className="flex flex-col items-center text-center space-y-2.5">
          <div className="w-14 h-14 rounded-[16px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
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
          <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[10.5px] font-mono text-chrome-muted">
            <Lock className="w-3 h-3 text-[var(--aether-tonal-teal)]" />
            AES-256-GCM · scrypt
          </span>
        </div>

        {lockoutSecs > 0 && (
          <div className="flex items-center gap-2.5 px-3.5 py-2.5 rounded-[12px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[12px]">
            <AlertTriangle className="w-4 h-4 shrink-0 text-[var(--aether-danger-fg)]" />
            <span className="tabular-nums font-medium">
              {t('vault.lockedOut', { secs: lockoutSecs })}
            </span>
          </div>
        )}

        <form onSubmit={handleSubmit} className="space-y-3.5">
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
              className="w-full h-10 px-3.5 pr-10 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[13px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)] disabled:opacity-50"
            />
            <button
              type="button"
              disabled={busy || lockoutSecs > 0}
              aria-label={showMaster ? t('vault.hidePassword') : t('vault.showPassword')}
              aria-pressed={showMaster}
              onClick={() => setShowMaster((v) => !v)}
              className="absolute right-2.5 top-1/2 -translate-y-1/2 p-1 rounded-[8px] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] disabled:opacity-40 disabled:cursor-not-allowed"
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
                className="w-full h-10 px-3.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[13px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
              />
            </>
          )}

          {error && (
            <div className="flex items-center gap-2 px-3 py-2 rounded-[12px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[12px] text-[var(--aether-danger-fg)]">
              <ShieldAlert className="w-4 h-4 shrink-0 text-[var(--aether-danger-fg)]" />
              <span>{error}</span>
            </div>
          )}

          <button
            type="submit"
            disabled={busy || lockoutSecs > 0}
            className="w-full flex items-center justify-center gap-2 h-10 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[13px] font-semibold hover:opacity-95 disabled:opacity-50"
          >
            <Unlock className="w-4 h-4" />
            {isSetup ? t('vault.initBtn') : t('vault.unlockBtn')}
          </button>

          {showHelloUnlock && (
            <button
              type="button"
              disabled={busy || lockoutSecs > 0}
              onClick={() => void handleHelloUnlock()}
              className="w-full flex items-center justify-center gap-2 h-10 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome text-[13px] font-semibold shadow-[var(--aether-shadow-rest)] disabled:opacity-50 transition-colors"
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
