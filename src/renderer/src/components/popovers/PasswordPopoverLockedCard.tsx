import React from 'react';
import { Lock } from 'lucide-react';
import { MasterPasswordFields } from './PasswordPopoverAuthViews';
import type { scorePasswordStrength } from '../vault/vaultUtils';

export interface PasswordPopoverLockedSectionProps {
  isSeamlessLocked: boolean;
  isHelloOnlyLocked: boolean;
  initialized: boolean;
  masterInputRef: React.RefObject<HTMLInputElement | null>;
  showMaster: boolean;
  masterPass: string;
  confirmPass: string;
  masterStrength: ReturnType<typeof scorePasswordStrength>;
  errorMsg: string;
  busy: boolean;
  helloBusy: boolean;
  renderSeamlessUnlock: (isSavePrompt: boolean) => React.ReactNode;
  renderHelloUnlock: () => React.ReactNode;
  renderRecoveryUnlock: () => React.ReactNode;
  onUnlockAndFill: (e: React.FormEvent) => void;
  onMasterPassChange: (v: string) => void;
  onConfirmPassChange: (v: string) => void;
  onToggleShowMaster: () => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export const PasswordPopoverLockedSection: React.FC<PasswordPopoverLockedSectionProps> = ({
  isSeamlessLocked,
  isHelloOnlyLocked,
  initialized,
  masterInputRef,
  showMaster,
  masterPass,
  confirmPass,
  masterStrength,
  errorMsg,
  busy,
  helloBusy,
  renderSeamlessUnlock,
  renderHelloUnlock,
  renderRecoveryUnlock,
  onUnlockAndFill,
  onMasterPassChange,
  onConfirmPassChange,
  onToggleShowMaster,
  t,
}) => {
  if (isSeamlessLocked) {
    return (
      <div className="space-y-2.5">
        {renderSeamlessUnlock(false)}
        {errorMsg && (
          <div
            role="alert"
            className="rounded-ae-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] px-2.5 py-1.5 text-micro text-[var(--aether-danger-fg)]"
          >
            {errorMsg}
          </div>
        )}
      </div>
    );
  }
  if (isHelloOnlyLocked) {
    return (
      <div className="space-y-2.5">
        <div className="flex items-center justify-between gap-2">
          <p className="text-micro text-chrome-secondary leading-snug">
            {t('vault.lockedSiteHint')}
          </p>
          <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-micro font-medium shrink-0">
            {t('vault.modeHelloBadge')}
          </span>
        </div>
        {renderHelloUnlock()}
        {renderRecoveryUnlock()}
        {errorMsg && (
          <div
            role="alert"
            className="rounded-ae-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] px-2.5 py-1.5 text-micro text-[var(--aether-danger-fg)]"
          >
            {errorMsg}
          </div>
        )}
      </div>
    );
  }
  return (
    <form onSubmit={onUnlockAndFill} className="space-y-2.5">
      <p className="text-micro text-chrome-secondary leading-snug">{t('vault.lockedSiteHint')}</p>
      {initialized && renderHelloUnlock()}
      <MasterPasswordFields
        inputRef={masterInputRef}
        showMaster={showMaster}
        masterPass={masterPass}
        confirmPass={confirmPass}
        masterStrength={masterStrength}
        showConfirm={!initialized}
        inputHeightClass="h-9"
        onMasterPassChange={onMasterPassChange}
        onConfirmPassChange={onConfirmPassChange}
        onToggleShowMaster={onToggleShowMaster}
        t={t}
      />
      {errorMsg && (
        <div
          role="alert"
          className="rounded-ae-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] px-2.5 py-1.5 text-micro text-[var(--aether-danger-fg)]"
        >
          {errorMsg}
        </div>
      )}
      <button
        type="submit"
        disabled={busy || helloBusy}
        className="w-full inline-flex items-center justify-center gap-1.5 py-1.5 rounded-ae-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold hover:opacity-95 disabled:opacity-45"
      >
        <Lock className="w-3.5 h-3.5" />
        {t('vault.unlockAndFill')}
      </button>
    </form>
  );
};
