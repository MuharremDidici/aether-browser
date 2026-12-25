import React from 'react';
import { Check, Copy, Eye, EyeOff, KeyRound } from 'lucide-react';
import { useI18n } from '../../../i18n';
import { PasswordStrengthMeter } from '../../vault/PasswordStrengthMeter';
import type { scorePasswordStrength } from '../../vault/vaultUtils';
import { SettingCard } from '../SettingsPrimitives';

export const SyncKeyCard: React.FC<{
  compact: boolean;
  configured: boolean;
  busyAction: string | null;
  generatedSecret: string | null;
  revealSecret: boolean;
  copiedSecret: boolean;
  recoveryInput: string;
  passphrase: string;
  passphraseLongEnough: boolean;
  strength: ReturnType<typeof scorePasswordStrength>;
  onGenerateRecoverySecret: () => void;
  onToggleRevealSecret: () => void;
  onCopySecret: () => void;
  onRecoveryInputChange: (value: string) => void;
  onUseRecoverySecret: (e: React.FormEvent) => void;
  onPassphraseChange: (value: string) => void;
  onSetupPassphrase: (e: React.FormEvent) => void;
}> = ({
  compact,
  configured,
  busyAction,
  generatedSecret,
  revealSecret,
  copiedSecret,
  recoveryInput,
  passphrase,
  passphraseLongEnough,
  strength,
  onGenerateRecoverySecret,
  onToggleRevealSecret,
  onCopySecret,
  onRecoveryInputChange,
  onUseRecoverySecret,
  onPassphraseChange,
  onSetupPassphrase,
}) => {
  const { t } = useI18n();
  const passphraseLength = Array.from(passphrase).length;

  return (
    <SettingCard
      title={t('sync.step1Title')}
      description={t('sync.keyCardDesc')}
      badge={
        <span
          className={`inline-flex items-center gap-1 text-micro font-mono font-semibold px-2 py-0.5 rounded-full ${
            configured
              ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
              : 'bg-[var(--aether-tonal-surface)] text-chrome-secondary'
          }`}
        >
          {configured ? <Check className="w-3 h-3" /> : '1'}
        </span>
      }
    >
      <div className="space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <button
            type="button"
            onClick={onGenerateRecoverySecret}
            disabled={busyAction !== null}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold hover:opacity-95 disabled:opacity-50"
          >
            <KeyRound className="w-3.5 h-3.5" />
            {t('sync.generateRecoveryBtn')}
          </button>
        </div>

        {generatedSecret && (
          <div className="rounded-ae-lg p-3.5 bg-tonal-tile shadow-ae-rest space-y-2">
            <div className="flex items-center justify-between gap-2">
              <span className="text-micro font-semibold text-chrome-secondary">
                {t('sync.recoverySecretLabel')}
              </span>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={onToggleRevealSecret}
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded-ae-md bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-micro text-chrome-secondary hover:text-chrome"
                >
                  {revealSecret ? <EyeOff className="w-3 h-3" /> : <Eye className="w-3 h-3" />}
                  {revealSecret ? t('sync.hideSecret') : t('sync.revealSecret')}
                </button>
                <button
                  type="button"
                  onClick={onCopySecret}
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded-ae-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-micro font-semibold"
                >
                  {copiedSecret ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
                  {t('sync.copySecret')}
                </button>
              </div>
            </div>
            <code
              dir="ltr"
              className="block font-mono text-micro break-all select-all text-chrome [unicode-bidi:isolate]"
            >
              {revealSecret ? generatedSecret : 'AETHER-••••••••-••••••••-••••••••-••••••••'}
            </code>
            <p className="text-micro text-[var(--aether-warning-fg)]">
              {t('sync.recoveryWarning')}
            </p>
          </div>
        )}

        <form onSubmit={onUseRecoverySecret} className="flex flex-col sm:flex-row gap-2">
          <input
            type="password"
            dir="ltr"
            autoComplete="off"
            value={recoveryInput}
            onChange={(e) => onRecoveryInputChange(e.target.value)}
            placeholder={t('sync.recoverySecretPlaceholder')}
            aria-label={t('sync.recoverySecretLabel')}
            className="flex-1 px-3 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 [unicode-bidi:isolate]"
          />
          <button
            type="submit"
            disabled={!recoveryInput.trim() || busyAction !== null}
            className="inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-ae-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-caption font-medium text-chrome transition-colors disabled:opacity-50"
          >
            {t('sync.importRecoveryBtn')}
          </button>
        </form>
      </div>

      <form
        onSubmit={onSetupPassphrase}
        className="pt-2.5 border-t border-[var(--aether-border)] space-y-2.5"
      >
        <div className="space-y-1">
          <label
            htmlFor="sync-passphrase-input"
            className="block text-micro font-medium text-chrome-secondary"
          >
            {t('sync.passphraseLabel')}
          </label>
          <div className={`flex ${compact ? 'flex-col' : 'flex-col sm:flex-row'} gap-2`}>
            <input
              id="sync-passphrase-input"
              type="password"
              autoComplete="new-password"
              value={passphrase}
              onChange={(e) => onPassphraseChange(e.target.value)}
              placeholder={t('sync.passphrasePlaceholder')}
              aria-label={t('sync.passphraseLabel')}
              className="flex-1 px-3 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            />
            <button
              type="submit"
              disabled={!passphraseLongEnough || busyAction !== null}
              className="inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-ae-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-caption font-medium text-chrome transition-colors disabled:opacity-50"
            >
              <KeyRound className="w-3.5 h-3.5" />
              {t('sync.setupPassphraseBtn')}
            </button>
          </div>
        </div>

        <PasswordStrengthMeter
          length={passphraseLength}
          level={strength.level}
          bits={strength.bits}
          showMinLength={false}
        />
        <p
          className={`text-micro tabular-nums ${
            passphraseLongEnough ? 'text-[var(--aether-tonal-teal)]' : 'text-chrome-muted'
          }`}
        >
          {t('sync.passphraseMinHint', { count: passphraseLength })}
        </p>
      </form>
    </SettingCard>
  );
};
