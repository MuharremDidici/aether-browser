import React, { useMemo, useState } from 'react';
import {
  ChevronDown,
  Eye,
  EyeOff,
  Fingerprint,
  Loader2,
  Lock,
  ShieldAlert,
  ShieldCheck,
  Unlock,
} from 'lucide-react';
import type { VaultHelloStatus, VaultProtectionMode } from '@shared/security-types';
import { PasswordStrengthMeter } from '../../vault/PasswordStrengthMeter';
import { MIN_MASTER_PASSWORD_LENGTH, scorePasswordStrength } from '../../vault/vaultUtils';

interface InlineUnlockViewProps {
  isSetup: boolean;
  protectionMode?: VaultProtectionMode;
  verifyingHello: boolean;
  busy: boolean;
  error: string;
  helloStatus: VaultHelloStatus | null;
  masterInputRef: React.RefObject<HTMLInputElement | null>;
  onSwitchToPassword: () => void;
  onRetryHello: () => void;
  onStartSeamlessSetup?: () => void;
  onUnlockDevice?: (recoveryKey?: string) => void;
  onSubmitUnlock: (masterPassword: string) => void;
  onSubmitSetup: (masterPassword: string) => void;
  onClearError: () => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const InlineUnlockView: React.FC<InlineUnlockViewProps> = ({
  isSetup,
  protectionMode,
  verifyingHello,
  busy,
  error,
  helloStatus,
  masterInputRef,
  onSwitchToPassword,
  onRetryHello,
  onStartSeamlessSetup,
  onUnlockDevice,
  onSubmitUnlock,
  onSubmitSetup,
  onClearError,
  t,
}) => {
  const [masterPassword, setMasterPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [showMaster, setShowMaster] = useState(false);
  const [showMasterSetup, setShowMasterSetup] = useState(false);
  const [showRecovery, setShowRecovery] = useState(false);
  const [recoveryKey, setRecoveryKey] = useState('');
  const [localValidationError, setLocalValidationError] = useState('');

  const strength = useMemo(() => scorePasswordStrength(masterPassword), [masterPassword]);
  const displayError = localValidationError || error;
  const canUseHello = Boolean(!isSetup && helloStatus?.available && helloStatus?.enabled);

  const renderErrorAlert = () =>
    displayError ? (
      <div
        role="alert"
        className="flex items-start gap-2 px-2.5 py-2 rounded-ae-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-caption leading-snug"
      >
        <ShieldAlert className="w-3.5 h-3.5 shrink-0 mt-0.5" aria-hidden="true" />
        <span>{displayError}</span>
      </div>
    ) : null;

  if (verifyingHello) {
    return (
      <div className="space-y-3 py-1">
        <div className="flex items-center gap-2.5 px-3 py-2.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
          <Loader2
            className="w-4 h-4 text-[var(--aether-tonal-indigo)] animate-spin motion-reduce:animate-none shrink-0"
            aria-hidden="true"
          />
          <span className="text-caption font-medium text-chrome">
            {t('vault.helloUnlocking')}
          </span>
        </div>
        {protectionMode === 'device-hello' ? (
          onUnlockDevice && (
            <button
              type="button"
              onClick={() => {
                setShowRecovery(true);
                onSwitchToPassword();
              }}
              className="w-full h-8 px-3 rounded-ae-md bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-caption font-medium text-chrome-secondary hover:text-chrome transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            >
              {t('vault.unlockRecoveryToggle')}
            </button>
          )
        ) : (
          <button
            type="button"
            onClick={onSwitchToPassword}
            className="w-full h-8 px-3 rounded-ae-md bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-caption font-medium text-chrome-secondary hover:text-chrome transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
          >
            {t('vault.inlineUseMasterPassword')}
          </button>
        )}
      </div>
    );
  }

  if (!isSetup && protectionMode === 'device-seamless') {
    const handleSeamlessRecoverySubmit = (e: React.FormEvent) => {
      e.preventDefault();
      if (busy || !onUnlockDevice) return;
      const trimmed = recoveryKey.trim();
      if (!trimmed) return;
      setLocalValidationError('');
      onClearError();
      onUnlockDevice(trimmed);
    };

    return (
      <div className="space-y-2.5">
        <div className="flex items-center justify-between gap-2 px-1">
          <span className="inline-flex items-center gap-1.5 text-micro font-medium text-chrome-secondary">
            <ShieldCheck className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" aria-hidden="true" />
            <span>{t('vault.modeSeamlessBadge')}</span>
          </span>
        </div>
        {renderErrorAlert()}
        <button
          type="button"
          disabled={busy || !onUnlockDevice}
          onClick={() => onUnlockDevice?.()}
          className="w-full h-9 px-3 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold inline-flex items-center justify-center gap-1.5 hover:opacity-95 disabled:opacity-50 transition-opacity shadow-ae-rest focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
        >
          {busy ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none shrink-0" aria-hidden="true" />
          ) : (
            <Unlock className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
          )}
          <span>{t('vault.unlockDeviceBtn')}</span>
        </button>

        {Boolean(displayError) && onUnlockDevice && (
          <div className="space-y-2 pt-0.5">
            <p className="text-caption text-chrome-muted leading-snug px-1">
              {t('vault.seamlessRecoveryHint')}
            </p>
            <button
              type="button"
              aria-expanded={showRecovery}
              onClick={() => {
                setShowRecovery((v) => !v);
                setLocalValidationError('');
              }}
              className="w-full flex items-center justify-between gap-2 px-2 py-1 rounded-ae-md text-caption font-medium text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            >
              <span>{t('vault.unlockRecoveryToggle')}</span>
              <ChevronDown
                className={`w-3.5 h-3.5 transition-transform ${showRecovery ? 'rotate-180' : ''}`}
                aria-hidden="true"
              />
            </button>
            {showRecovery && (
              <form onSubmit={handleSeamlessRecoverySubmit} className="space-y-2">
                <input
                  ref={masterInputRef}
                  type="text"
                  dir="ltr"
                  autoComplete="off"
                  spellCheck={false}
                  disabled={busy}
                  value={recoveryKey}
                  onChange={(e) => {
                    setRecoveryKey(e.target.value);
                    if (localValidationError) setLocalValidationError('');
                    if (error) onClearError();
                  }}
                  placeholder={t('vault.recoveryKeyPlaceholder')}
                  aria-label={t('vault.recoveryKeyPlaceholder')}
                  className="w-full h-9 px-3 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] text-caption font-mono [unicode-bidi:isolate] text-chrome placeholder:text-chrome-muted focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 shadow-ae-rest disabled:opacity-50"
                />
                <button
                  type="submit"
                  disabled={busy || !recoveryKey.trim()}
                  className="w-full h-8 px-3 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold inline-flex items-center justify-center gap-1.5 hover:opacity-95 disabled:opacity-50 transition-opacity focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
                >
                  {busy ? (
                    <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none shrink-0" aria-hidden="true" />
                  ) : (
                    <Unlock className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
                  )}
                  <span>{t('vault.unlockAndFill')}</span>
                </button>
              </form>
            )}
          </div>
        )}
      </div>
    );
  }

  if (!isSetup && protectionMode === 'device-hello') {
    const handleRecoverySubmit = (e: React.FormEvent) => {
      e.preventDefault();
      if (busy || !onUnlockDevice) return;
      const trimmed = recoveryKey.trim();
      if (!trimmed) return;
      setLocalValidationError('');
      onClearError();
      onUnlockDevice(trimmed);
    };

    return (
      <div className="space-y-2.5">
        <div className="flex items-center justify-between gap-2 px-1">
          <span className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-micro font-medium">
            <Fingerprint className="w-3 h-3 shrink-0" aria-hidden="true" />
            <span>{t('vault.modeHelloBadge')}</span>
          </span>
        </div>

        {canUseHello && (
          <button
            type="button"
            disabled={busy}
            aria-label={t('vault.unlockHelloBtn')}
            onClick={onRetryHello}
            className="w-full h-9 px-3 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold inline-flex items-center justify-center gap-1.5 hover:opacity-95 disabled:opacity-50 transition-opacity shadow-ae-rest focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
          >
            {busy ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none shrink-0" aria-hidden="true" />
            ) : (
              <Fingerprint className="w-4 h-4 shrink-0" aria-hidden="true" />
            )}
            <span>{t('vault.unlockHelloBtn')}</span>
          </button>
        )}

        {onUnlockDevice && (
          <div className="space-y-2">
            <button
              type="button"
              aria-expanded={showRecovery}
              onClick={() => {
                setShowRecovery((v) => !v);
                setLocalValidationError('');
                onClearError();
              }}
              className="w-full flex items-center justify-between gap-2 px-2 py-1 rounded-ae-md text-caption font-medium text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            >
              <span>{t('vault.unlockRecoveryToggle')}</span>
              <ChevronDown
                className={`w-3.5 h-3.5 transition-transform ${showRecovery ? 'rotate-180' : ''}`}
                aria-hidden="true"
              />
            </button>

            {showRecovery && (
              <form onSubmit={handleRecoverySubmit} className="space-y-2">
                <input
                  ref={masterInputRef}
                  type="text"
                  dir="ltr"
                  autoComplete="off"
                  spellCheck={false}
                  disabled={busy}
                  value={recoveryKey}
                  onChange={(e) => {
                    setRecoveryKey(e.target.value);
                    if (localValidationError) setLocalValidationError('');
                    if (error) onClearError();
                  }}
                  placeholder={t('vault.recoveryKeyPlaceholder')}
                  aria-label={t('vault.recoveryKeyPlaceholder')}
                  className="w-full h-9 px-3 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] text-caption font-mono [unicode-bidi:isolate] text-chrome placeholder:text-chrome-muted focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 shadow-ae-rest disabled:opacity-50"
                />
                <button
                  type="submit"
                  disabled={busy || !recoveryKey.trim()}
                  className="w-full h-8 px-3 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold inline-flex items-center justify-center gap-1.5 hover:opacity-95 disabled:opacity-50 transition-opacity focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
                >
                  {busy ? (
                    <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none shrink-0" aria-hidden="true" />
                  ) : (
                    <Unlock className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
                  )}
                  <span>{t('vault.unlockAndFill')}</span>
                </button>
              </form>
            )}
          </div>
        )}

        {renderErrorAlert()}
      </div>
    );
  }

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (busy) return;
    setLocalValidationError('');
    onClearError();

    if (isSetup) {
      if (masterPassword.length < MIN_MASTER_PASSWORD_LENGTH) {
        setLocalValidationError(t('vault.minLengthError'));
        return;
      }
      if (masterPassword !== confirmPassword) {
        setLocalValidationError(t('vault.mismatch'));
        return;
      }
      onSubmitSetup(masterPassword);
      return;
    }

    if (!masterPassword) return;
    onSubmitUnlock(masterPassword);
  };

  if (isSetup && onStartSeamlessSetup) {
    return (
      <div className="space-y-2.5">
        <div className="flex items-center justify-between gap-2 px-1">
          <span className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-micro font-medium">
            <ShieldCheck className="w-3 h-3 shrink-0" aria-hidden="true" />
            <span>{t('vault.modeSeamlessBadge')}</span>
          </span>
        </div>

        <button
          type="button"
          disabled={busy}
          onClick={onStartSeamlessSetup}
          className="w-full h-9 px-3 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold inline-flex items-center justify-center gap-1.5 hover:opacity-95 disabled:opacity-50 transition-opacity shadow-ae-rest focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
        >
          {busy ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none shrink-0" aria-hidden="true" />
          ) : (
            <ShieldCheck className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
          )}
          <span>{t('vault.inlineStartSeamless')}</span>
        </button>

        {!showMasterSetup && renderErrorAlert()}

        <button
          type="button"
          aria-expanded={showMasterSetup}
          onClick={() => {
            setShowMasterSetup((v) => !v);
            setLocalValidationError('');
            onClearError();
          }}
          className="w-full flex items-center justify-between gap-2 px-2 py-1 rounded-ae-md text-caption font-medium text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
        >
          <span>{t('vault.saveProtectOption')}</span>
          <ChevronDown
            className={`w-3.5 h-3.5 transition-transform ${showMasterSetup ? 'rotate-180' : ''}`}
            aria-hidden="true"
          />
        </button>

        {showMasterSetup && (
          <form onSubmit={handleSubmit} className="space-y-2.5 pt-1">
            <div className="relative">
              <input
                ref={masterInputRef}
                type={showMaster ? 'text' : 'password'}
                dir="ltr"
                autoFocus
                disabled={busy}
                value={masterPassword}
                onChange={(e) => {
                  setMasterPassword(e.target.value);
                  if (localValidationError) setLocalValidationError('');
                  if (error) onClearError();
                }}
                placeholder={t('vault.masterPlaceholder')}
                aria-label={t('vault.masterPlaceholder')}
                className="w-full h-9 ps-3 pe-9 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] text-caption [unicode-bidi:isolate] text-chrome placeholder:text-chrome-muted focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 shadow-ae-rest disabled:opacity-50"
              />
              <button
                type="button"
                disabled={busy}
                aria-label={showMaster ? t('vault.hidePassword') : t('vault.showPassword')}
                aria-pressed={showMaster}
                onClick={() => setShowMaster((v) => !v)}
                className="absolute end-1.5 top-1/2 -translate-y-1/2 w-6 h-6 rounded-ae-sm flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] disabled:opacity-40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
              >
                {showMaster ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
              </button>
            </div>
            <PasswordStrengthMeter
              length={masterPassword.length}
              level={strength.level}
              bits={strength.bits}
            />
            <input
              type={showMaster ? 'text' : 'password'}
              dir="ltr"
              disabled={busy}
              value={confirmPassword}
              onChange={(e) => {
                setConfirmPassword(e.target.value);
                if (localValidationError) setLocalValidationError('');
                if (error) onClearError();
              }}
              placeholder={t('vault.confirmPlaceholder')}
              aria-label={t('vault.confirmPlaceholder')}
              className="w-full h-9 px-3 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] text-caption [unicode-bidi:isolate] text-chrome placeholder:text-chrome-muted focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 shadow-ae-rest disabled:opacity-50"
            />
            {renderErrorAlert()}
            <button
              type="submit"
              disabled={busy}
              className="w-full h-8 px-3 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold inline-flex items-center justify-center gap-1.5 hover:opacity-95 disabled:opacity-50 transition-opacity focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            >
              {busy ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" aria-hidden="true" />
              ) : (
                <Lock className="w-3.5 h-3.5" aria-hidden="true" />
              )}
              <span>{t('vault.initBtn')}</span>
            </button>
          </form>
        )}
      </div>
    );
  }

  return (
    <form onSubmit={handleSubmit} className="space-y-2.5">
      <div className="relative">
        <input
          ref={masterInputRef}
          type={showMaster ? 'text' : 'password'}
          dir="ltr"
          autoFocus
          disabled={busy}
          value={masterPassword}
          onChange={(e) => {
            setMasterPassword(e.target.value);
            if (localValidationError) setLocalValidationError('');
            if (error) onClearError();
          }}
          placeholder={t('vault.masterPlaceholder')}
          aria-label={t('vault.masterPlaceholder')}
          className="w-full h-9 ps-3 pe-9 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] text-caption [unicode-bidi:isolate] text-chrome placeholder:text-chrome-muted focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 shadow-ae-rest disabled:opacity-50"
        />
        <button
          type="button"
          disabled={busy}
          aria-label={showMaster ? t('vault.hidePassword') : t('vault.showPassword')}
          aria-pressed={showMaster}
          onClick={() => setShowMaster((v) => !v)}
          className="absolute end-1.5 top-1/2 -translate-y-1/2 w-6 h-6 rounded-ae-sm flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] disabled:opacity-40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
        >
          {showMaster ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
        </button>
      </div>

      {isSetup && (
        <>
          <PasswordStrengthMeter
            length={masterPassword.length}
            level={strength.level}
            bits={strength.bits}
          />
          <input
            type={showMaster ? 'text' : 'password'}
            dir="ltr"
            disabled={busy}
            value={confirmPassword}
            onChange={(e) => {
              setConfirmPassword(e.target.value);
              if (localValidationError) setLocalValidationError('');
              if (error) onClearError();
            }}
            placeholder={t('vault.confirmPlaceholder')}
            aria-label={t('vault.confirmPlaceholder')}
            className="w-full h-9 px-3 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] text-caption [unicode-bidi:isolate] text-chrome placeholder:text-chrome-muted focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 shadow-ae-rest disabled:opacity-50"
          />
        </>
      )}

      {renderErrorAlert()}

      <div className="flex items-center gap-1.5">
        <button
          type="submit"
          disabled={busy || (!isSetup && !masterPassword)}
          className="flex-1 h-8 px-3 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold inline-flex items-center justify-center gap-1.5 hover:opacity-95 disabled:opacity-50 transition-opacity focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
        >
          {busy ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" aria-hidden="true" />
          ) : isSetup ? (
            <Lock className="w-3.5 h-3.5" aria-hidden="true" />
          ) : (
            <Unlock className="w-3.5 h-3.5" aria-hidden="true" />
          )}
          <span>{isSetup ? t('vault.initBtn') : t('vault.unlockAndFill')}</span>
        </button>

        {canUseHello && (
          <button
            type="button"
            disabled={busy}
            aria-label={t('vault.unlockHelloBtn')}
            title={t('vault.unlockHelloBtn')}
            onClick={onRetryHello}
            className="h-8 px-2.5 rounded-ae-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-[var(--aether-tonal-teal)] shadow-ae-rest inline-flex items-center justify-center shrink-0 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
          >
            <Fingerprint className="w-4 h-4" aria-hidden="true" />
          </button>
        )}
      </div>
    </form>
  );
};
