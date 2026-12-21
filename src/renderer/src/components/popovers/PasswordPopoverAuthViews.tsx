import React from 'react';
import {
  Ban,
  ChevronDown,
  Eye,
  EyeOff,
  Fingerprint,
  Loader2,
  Lock,
  RefreshCw,
  ShieldCheck,
  Unlock,
  X,
} from 'lucide-react';
import type { VaultHelloStatus } from '@shared/security-types';
import { PasswordStrengthMeter } from '../vault/PasswordStrengthMeter';

export type ExtendedVaultHelloStatus = VaultHelloStatus & {
  hardwareBacked?: boolean;
};

const CLIPBOARD_TIMEOUT_STORAGE_KEY = 'aether_vault_clipboard_secs';

export function getClipboardTimeoutSecs(): number {
  try {
    const raw = window.localStorage.getItem(CLIPBOARD_TIMEOUT_STORAGE_KEY);
    const parsed = raw ? Number(raw) : NaN;
    if (Number.isFinite(parsed)) {
      return Math.min(120, Math.max(15, Math.round(parsed)));
    }
  } catch {
    // ignore storage errors
  }
  return 30;
}

type TranslateFn = (key: string, params?: Record<string, string | number>) => string;

interface HelloUnlockBlockProps {
  canUseHello: boolean;
  helloBadgeText: string | null;
  busy: boolean;
  helloBusy: boolean;
  onUnlockHello: () => void;
  t: TranslateFn;
}

export const HelloUnlockBlock: React.FC<HelloUnlockBlockProps> = ({
  canUseHello,
  helloBadgeText,
  busy,
  helloBusy,
  onUnlockHello,
  t,
}) => {
  if (!canUseHello) return null;
  return (
    <div className="space-y-1.5">
      <button
        type="button"
        disabled={busy || helloBusy}
        onClick={onUnlockHello}
        className="w-full inline-flex items-center justify-center gap-1.5 py-2 rounded-r-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-45 shadow-[var(--aether-shadow-rest)]"
      >
        {helloBusy ? (
          <Loader2 className="w-4 h-4 animate-spin shrink-0" />
        ) : (
          <Fingerprint className="w-4 h-4 shrink-0" />
        )}
        <span>{helloBusy ? t('vault.helloUnlocking') : t('vault.helloUnlockBtn')}</span>
      </button>
      {helloBadgeText && (
        <div className="flex justify-center">
          <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-medium">
            <ShieldCheck className="w-3 h-3 shrink-0" />
            <span>{helloBadgeText}</span>
          </span>
        </div>
      )}
    </div>
  );
};

interface RecoveryUnlockBlockProps {
  available: boolean;
  showRecoveryInput: boolean;
  recoveryKeyInput: string;
  recoveryInputRef: React.RefObject<HTMLInputElement | null>;
  busy: boolean;
  helloBusy: boolean;
  onToggleRecovery: () => void;
  onRecoveryKeyChange: (value: string) => void;
  onSubmitRecovery: (key: string) => void;
  t: TranslateFn;
}

export const RecoveryUnlockBlock: React.FC<RecoveryUnlockBlockProps> = ({
  available,
  showRecoveryInput,
  recoveryKeyInput,
  recoveryInputRef,
  busy,
  helloBusy,
  onToggleRecovery,
  onRecoveryKeyChange,
  onSubmitRecovery,
  t,
}) => {
  if (!available) return null;
  return (
    <div className="space-y-1.5">
      <button
        type="button"
        aria-expanded={showRecoveryInput}
        onClick={onToggleRecovery}
        className="w-full flex items-center justify-between gap-2 px-2 py-1 rounded-lg text-[11px] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors"
      >
        <span>{t('vault.unlockRecoveryToggle')}</span>
        <ChevronDown
          className={`w-3.5 h-3.5 transition-transform ${showRecoveryInput ? 'rotate-180' : ''}`}
        />
      </button>
      {showRecoveryInput && (
        <div className="space-y-1.5">
          <input
            ref={recoveryInputRef}
            type="text"
            autoComplete="off"
            spellCheck={false}
            disabled={busy || helloBusy}
            aria-label={t('vault.recoveryKeyPlaceholder')}
            value={recoveryKeyInput}
            onChange={(e) => onRecoveryKeyChange(e.target.value)}
            placeholder={t('vault.recoveryKeyPlaceholder')}
            className="aether-input w-full h-8 px-2.5 text-[11.5px] font-mono"
          />
          <button
            type="button"
            disabled={busy || helloBusy || !recoveryKeyInput.trim()}
            onClick={() => onSubmitRecovery(recoveryKeyInput.trim())}
            className="w-full inline-flex items-center justify-center gap-1.5 py-1.5 rounded-r-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11.5px] font-semibold hover:opacity-95 disabled:opacity-45"
          >
            {busy ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin shrink-0" />
            ) : (
              <Unlock className="w-3.5 h-3.5 shrink-0" />
            )}
            <span>{t('vault.unlockAndFill')}</span>
          </button>
        </div>
      )}
    </div>
  );
};

interface SeamlessUnlockCardProps {
  isSavePrompt: boolean;
  busy: boolean;
  helloBusy: boolean;
  onUnlockDevice: () => void;
  t: TranslateFn;
}

export const SeamlessUnlockCard: React.FC<SeamlessUnlockCardProps> = ({
  isSavePrompt,
  busy,
  helloBusy,
  onUnlockDevice,
  t,
}) => (
  <div className="p-2.5 rounded-r-xl bg-tonal-tile shadow-[var(--aether-shadow-rest)] space-y-2">
    <div className="flex items-center justify-between gap-2">
      <span className="inline-flex items-center gap-1.5 text-[11px] font-medium text-chrome-secondary">
        <Lock className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
        <span>{isSavePrompt ? t('vault.unlockToSave') : t('vault.lockedSiteHint')}</span>
      </span>
      <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-medium shrink-0">
        {t('vault.modeSeamlessBadge')}
      </span>
    </div>
    <button
      type="button"
      disabled={busy || helloBusy}
      onClick={onUnlockDevice}
      className="w-full inline-flex items-center justify-center gap-1.5 py-2 rounded-r-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-45 shadow-[var(--aether-shadow-rest)]"
    >
      {busy ? (
        <Loader2 className="w-4 h-4 animate-spin shrink-0" />
      ) : (
        <Unlock className="w-4 h-4 shrink-0" />
      )}
      <span>{t('vault.unlockDeviceBtn')}</span>
    </button>
  </div>
);

interface MasterPasswordInputProps {
  inputRef: React.RefObject<HTMLInputElement | null>;
  showMaster: boolean;
  masterPass: string;
  confirmPass: string;
  masterStrength: { level: 0 | 1 | 2 | 3 | 4; bits: number };
  showConfirm: boolean;
  inputHeightClass?: string;
  onMasterPassChange: (value: string) => void;
  onConfirmPassChange: (value: string) => void;
  onToggleShowMaster: () => void;
  t: TranslateFn;
}

export const MasterPasswordFields: React.FC<MasterPasswordInputProps> = ({
  inputRef,
  showMaster,
  masterPass,
  confirmPass,
  masterStrength,
  showConfirm,
  inputHeightClass = 'h-8',
  onMasterPassChange,
  onConfirmPassChange,
  onToggleShowMaster,
  t,
}) => (
  <>
    <div className="relative flex items-center">
      <input
        ref={inputRef}
        type={showMaster ? 'text' : 'password'}
        autoFocus
        aria-label={t('vault.masterPassPlaceholder')}
        value={masterPass}
        onChange={(e) => onMasterPassChange(e.target.value)}
        placeholder={t('vault.masterPassPlaceholder')}
        className={`aether-input w-full ${inputHeightClass} py-1.5 ps-2.5 pe-8 text-[12px]`}
      />
      <button
        type="button"
        aria-label={showMaster ? t('vault.hidePassword') : t('vault.showPassword')}
        onClick={onToggleShowMaster}
        className="absolute end-1.5 btn-ghost w-6 h-6"
      >
        {showMaster ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
      </button>
    </div>
    {showConfirm && (
      <>
        <PasswordStrengthMeter
          length={masterPass.length}
          level={masterStrength.level}
          bits={masterStrength.bits}
        />
        <input
          type={showMaster ? 'text' : 'password'}
          aria-label={t('vault.confirmPlaceholder')}
          value={confirmPass}
          onChange={(e) => onConfirmPassChange(e.target.value)}
          placeholder={t('vault.confirmPlaceholder')}
          className={`aether-input w-full ${inputHeightClass} py-1.5 px-2.5 text-[12px]`}
        />
      </>
    )}
  </>
);

interface SeamlessSaveCardProps {
  showMasterSetup: boolean;
  masterInputRef: React.RefObject<HTMLInputElement | null>;
  showMaster: boolean;
  masterPass: string;
  confirmPass: string;
  masterStrength: { level: 0 | 1 | 2 | 3 | 4; bits: number };
  onToggleMasterSetup: () => void;
  onMasterPassChange: (value: string) => void;
  onConfirmPassChange: (value: string) => void;
  onToggleShowMaster: () => void;
  t: TranslateFn;
}

export const SeamlessSaveCard: React.FC<SeamlessSaveCardProps> = ({
  showMasterSetup,
  masterInputRef,
  showMaster,
  masterPass,
  confirmPass,
  masterStrength,
  onToggleMasterSetup,
  onMasterPassChange,
  onConfirmPassChange,
  onToggleShowMaster,
  t,
}) => (
  <div className="p-2.5 rounded-r-xl bg-tonal-tile shadow-[var(--aether-shadow-rest)] space-y-2">
    <div className="flex items-start justify-between gap-2">
      <span className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-medium">
        <ShieldCheck className="w-3.5 h-3.5 shrink-0" />
        <span>{t('vault.saveInstantHint')}</span>
      </span>
      <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-surface)] text-chrome-muted text-[11px] font-medium shrink-0">
        {t('vault.modeSeamlessBadge')}
      </span>
    </div>

    <button
      type="button"
      aria-expanded={showMasterSetup}
      onClick={onToggleMasterSetup}
      className="w-full flex items-center justify-between gap-2 px-2 py-1 rounded-lg text-[11px] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors"
    >
      <span>{t('vault.saveProtectOption')}</span>
      <ChevronDown
        className={`w-3.5 h-3.5 transition-transform ${showMasterSetup ? 'rotate-180' : ''}`}
      />
    </button>

    {showMasterSetup && (
      <div className="space-y-2 pt-1">
        <MasterPasswordFields
          inputRef={masterInputRef}
          showMaster={showMaster}
          masterPass={masterPass}
          confirmPass={confirmPass}
          masterStrength={masterStrength}
          showConfirm
          onMasterPassChange={onMasterPassChange}
          onConfirmPassChange={onConfirmPassChange}
          onToggleShowMaster={onToggleShowMaster}
          t={t}
        />
      </div>
    )}
  </div>
);

interface GeneratedPasswordPreviewProps {
  value: string;
  generating: boolean;
  onRegenerate: () => void;
  t: TranslateFn;
}

export const GeneratedPasswordPreview: React.FC<GeneratedPasswordPreviewProps> = ({
  value,
  generating,
  onRegenerate,
  t,
}) => (
  <div className="p-2.5 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] ring-1 ring-[var(--aether-tonal-teal)]/45 space-y-1.5">
    <div className="flex items-center justify-between gap-2 text-[11px] font-semibold text-[var(--aether-tonal-teal)]">
      <span>{t('vault.generatedPreview')}</span>
      <button
        type="button"
        disabled={generating}
        aria-label={t('vault.regenerate')}
        title={t('vault.regenerate')}
        onClick={onRegenerate}
        className="btn-ghost w-5 h-5"
      >
        <RefreshCw className={`w-3 h-3 ${generating ? 'animate-spin' : ''}`} />
      </button>
    </div>
    <div className="font-mono text-[11.5px] text-chrome break-all select-all bg-[var(--aether-tonal-surface)] rounded-[9px] px-2.5 py-1.5">
      {value}
    </div>
  </div>
);

interface NeverSaveOriginsSectionProps {
  origins: string[];
  expanded: boolean;
  onToggle: () => void;
  onRemove: (origin: string) => void;
  t: TranslateFn;
}

export const NeverSaveOriginsSection: React.FC<NeverSaveOriginsSectionProps> = ({
  origins,
  expanded,
  onToggle,
  onRemove,
  t,
}) => {
  if (origins.length === 0) return null;
  return (
    <div className="pt-1 border-t border-[var(--aether-border)]/60 space-y-1.5">
      <button
        type="button"
        aria-expanded={expanded}
        onClick={onToggle}
        className="w-full flex items-center justify-between gap-2 px-2 py-1 rounded-lg text-[11px] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors"
      >
        <span className="inline-flex items-center gap-1.5">
          <Ban className="w-3 h-3" />
          <span>
            {t('vault.neverSaveTitle')} ({origins.length})
          </span>
        </span>
        <ChevronDown
          className={`w-3.5 h-3.5 transition-transform ${expanded ? 'rotate-180' : ''}`}
        />
      </button>
      {expanded && (
        <div className="max-h-28 overflow-y-auto space-y-1 px-1">
          {origins.map((origin) => (
            <div
              key={origin}
              className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-r-md bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-[11px] font-mono"
            >
              <span className="truncate">{origin}</span>
              <button
                type="button"
                aria-label={`${t('vault.neverSaveRemove')}: ${origin}`}
                title={t('vault.neverSaveRemove')}
                onClick={() => onRemove(origin)}
                className="p-0.5 rounded text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)] shrink-0"
              >
                <X className="w-3 h-3" />
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
};
