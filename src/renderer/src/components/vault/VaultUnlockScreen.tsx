import React, { useMemo, useState } from 'react';
import { AlertTriangle, Eye, EyeOff, KeyRound, ShieldAlert, Unlock } from 'lucide-react';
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
}

export const VaultUnlockScreen: React.FC<VaultUnlockScreenProps> = ({
  isSetup,
  busy,
  lockoutSecs,
  error,
  onSetError,
  onSetup,
  onUnlock,
}) => {
  const { t } = useI18n();
  const [masterPassword, setMasterPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [showMaster, setShowMaster] = useState(false);

  const masterStrength = useMemo(() => scorePasswordStrength(masterPassword), [masterPassword]);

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
    <div className="h-full flex items-center justify-center bg-chrome-bg text-chrome p-6 overflow-y-auto">
      <div className="surface-popover w-full max-w-sm rounded-2xl bg-chrome-surface border border-chrome p-6 space-y-4">
        <div className="flex flex-col items-center text-center space-y-2">
          <div className="w-12 h-12 rounded-2xl bg-accent-soft flex items-center justify-center">
            <KeyRound className="w-6 h-6 text-accent" />
          </div>
          <h1 className="text-lg font-bold">
            {isSetup ? t('vault.createTitle') : t('vault.unlockTitle')}
          </h1>
          <p className="text-[12px] text-chrome-muted">{t('vault.desc')}</p>
        </div>

        {lockoutSecs > 0 && (
          <div className="flex items-center gap-2 px-3 py-2.5 rounded-xl bg-[var(--aether-danger-bg)] border border-rose-500/40 text-[var(--aether-danger-fg)] text-[12px]">
            <AlertTriangle className="w-4 h-4 shrink-0 text-[var(--aether-danger-fg)]" />
            <span className="tabular-nums">{t('vault.lockedOut', { secs: lockoutSecs })}</span>
          </div>
        )}

        <form onSubmit={handleSubmit} className="space-y-3">
          <div className="relative">
            <input
              type={showMaster ? 'text' : 'password'}
              autoFocus
              required
              disabled={busy || lockoutSecs > 0}
              value={masterPassword}
              onChange={(e) => setMasterPassword(e.target.value)}
              placeholder={t('vault.masterPlaceholder')}
              aria-label={t('vault.masterPlaceholder')}
              className="w-full px-3 py-2 pr-9 rounded-xl bg-chrome-bg border border-chrome text-[13px] outline-none focus:border-accent disabled:opacity-50"
            />
            <button
              type="button"
              aria-label={t('vault.password')}
              aria-pressed={showMaster}
              onClick={() => setShowMaster((v) => !v)}
              className="absolute right-2.5 top-1/2 -translate-y-1/2 text-chrome-muted hover:text-chrome"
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
                className="w-full px-3 py-2 rounded-xl bg-chrome-bg border border-chrome text-[13px] outline-none focus:border-accent"
              />
            </>
          )}

          {error && (
            <div className="flex items-center gap-2 px-3 py-2 rounded-xl bg-[var(--aether-danger-bg)] border border-rose-500/30 text-[12px] text-[var(--aether-danger-fg)]">
              <ShieldAlert className="w-4 h-4 shrink-0 text-[var(--aether-danger-fg)]" />
              <span>{error}</span>
            </div>
          )}

          <button
            type="submit"
            disabled={busy || lockoutSecs > 0}
            className="w-full flex items-center justify-center gap-2 py-2.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[13px] font-semibold hover:opacity-90 disabled:opacity-50"
          >
            <Unlock className="w-4 h-4" />
            {isSetup ? t('vault.initBtn') : t('vault.unlockBtn')}
          </button>
        </form>
      </div>
    </div>
  );
};
