import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Check, Copy, RefreshCw, Sliders, X } from 'lucide-react';
import { useI18n } from '../../i18n';
import { Checkbox } from '../Checkbox';
import { PasswordStrengthMeter } from './PasswordStrengthMeter';
import { estimatePassphraseEntropy, scorePasswordStrength } from './vaultUtils';

const SEPARATOR_OPTIONS = [
  { value: '-', label: '-' },
  { value: '.', label: '.' },
  { value: '_', label: '_' },
  { value: ' ', label: '␣' },
] as const;

interface VaultGeneratorDrawerProps {
  compact?: boolean;
  genMode?: 'random' | 'passphrase';
  onChangeMode?: (mode: 'random' | 'passphrase') => void;
  genLength: number;
  genUpper: boolean;
  genLower: boolean;
  genNumbers: boolean;
  genSymbols: boolean;
  genExcludeAmbiguous?: boolean;
  genWordCount?: number;
  genSeparator?: string;
  genCapitalize?: boolean;
  genIncludeNumber?: boolean;
  generatedPreview: string;
  showForm: boolean;
  onChangeLength: (len: number) => void;
  onChangeUpper: (v: boolean) => void;
  onChangeLower: (v: boolean) => void;
  onChangeNumbers: (v: boolean) => void;
  onChangeSymbols: (v: boolean) => void;
  onChangeExcludeAmbiguous?: (v: boolean) => void;
  onChangeWordCount?: (v: number) => void;
  onChangeSeparator?: (v: string) => void;
  onChangeCapitalize?: (v: boolean) => void;
  onChangeIncludeNumber?: (v: boolean) => void;
  onGenerate: (applyToForm: boolean) => void;
  onUsePassword?: (password: string) => void;
  onCopy: (text: string, label: string) => Promise<boolean> | boolean | void;
  onClose: () => void;
}

function renderColorizedPassword(pwd: string): React.ReactNode {
  return Array.from(pwd).map((ch, idx) => {
    if (/[0-9]/.test(ch)) {
      return (
        <span key={idx} className="text-[var(--aether-tonal-teal)] font-semibold">
          {ch}
        </span>
      );
    }
    if (/[^A-Za-z0-9]/.test(ch)) {
      return (
        <span key={idx} className="text-[var(--aether-warning-fg)] font-semibold">
          {ch}
        </span>
      );
    }
    return <span key={idx}>{ch}</span>;
  });
}

export const VaultGeneratorDrawer: React.FC<VaultGeneratorDrawerProps> = ({
  compact = false,
  genMode = 'random',
  onChangeMode,
  genLength,
  genUpper,
  genLower,
  genNumbers,
  genSymbols,
  genExcludeAmbiguous = false,
  genWordCount = 4,
  genSeparator = '-',
  genCapitalize = true,
  genIncludeNumber = true,
  generatedPreview,
  showForm,
  onChangeLength,
  onChangeUpper,
  onChangeLower,
  onChangeNumbers,
  onChangeSymbols,
  onChangeExcludeAmbiguous,
  onChangeWordCount,
  onChangeSeparator,
  onChangeCapitalize,
  onChangeIncludeNumber,
  onGenerate,
  onUsePassword,
  onCopy,
  onClose,
}) => {
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);
  const copyTimerRef = useRef<number | null>(null);
  const debounceTimerRef = useRef<number | null>(null);
  const mountedRef = useRef(true);

  const cancelPendingDebounce = () => {
    if (debounceTimerRef.current !== null) {
      window.clearTimeout(debounceTimerRef.current);
      debounceTimerRef.current = null;
    }
  };

  const activeCharsetCount =
    (genUpper ? 1 : 0) + (genLower ? 1 : 0) + (genNumbers ? 1 : 0) + (genSymbols ? 1 : 0);

  const isMountedRef = useRef(false);
  useEffect(() => {
    if (!isMountedRef.current) {
      isMountedRef.current = true;
      return;
    }
    cancelPendingDebounce();
    debounceTimerRef.current = window.setTimeout(() => {
      debounceTimerRef.current = null;
      onGenerate(false);
    }, 80);
    return () => cancelPendingDebounce();
  }, [
    genMode,
    genLength,
    genUpper,
    genLower,
    genNumbers,
    genSymbols,
    genExcludeAmbiguous,
    genWordCount,
    genSeparator,
    genCapitalize,
    genIncludeNumber,
    onGenerate,
  ]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      cancelPendingDebounce();
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
        copyTimerRef.current = null;
      }
    };
  }, []);

  const genEntropyBits = useMemo(() => {
    if (genMode === 'passphrase') {
      return estimatePassphraseEntropy(genWordCount, genIncludeNumber, genCapitalize);
    }
    let pool = 0;
    if (genLower) pool += genExcludeAmbiguous ? 23 : 26;
    if (genUpper) pool += genExcludeAmbiguous ? 22 : 26;
    if (genNumbers) pool += genExcludeAmbiguous ? 8 : 10;
    if (genSymbols) pool += 23;
    if (pool === 0) pool = 26;
    return Math.round(genLength * Math.log2(pool));
  }, [
    genMode,
    genLength,
    genLower,
    genUpper,
    genNumbers,
    genSymbols,
    genExcludeAmbiguous,
    genWordCount,
    genIncludeNumber,
    genCapitalize,
  ]);

  const previewStrength = useMemo(
    () => scorePasswordStrength(generatedPreview),
    [generatedPreview]
  );

  const handleCopy = async () => {
    if (!generatedPreview) return;
    const result = await onCopy(generatedPreview, t('vault.password'));
    if (!mountedRef.current || result === false) return;
    setCopied(true);
    if (copyTimerRef.current !== null) {
      window.clearTimeout(copyTimerRef.current);
    }
    copyTimerRef.current = window.setTimeout(() => {
      copyTimerRef.current = null;
      if (mountedRef.current) setCopied(false);
    }, 1600);
  };

  return (
    <div className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-3.5 shrink-0">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 text-body font-semibold text-chrome">
          <Sliders className="w-4 h-4 text-tonal-teal" />
          <span>{t('vault.generate')}</span>
          <span
            className={`px-2 py-0.5 rounded-full text-micro font-mono font-semibold tabular-nums ${
              genEntropyBits >= 80
                ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
                : genEntropyBits >= 55
                  ? 'bg-status-warning-bg text-status-warning-fg'
                  : 'bg-status-danger-bg text-status-danger-fg'
            }`}
          >
            {t('vault.bits', { bits: genEntropyBits })}
          </span>
        </div>

        <div className="flex items-center gap-2">
          {onChangeMode && (
            <div className="inline-flex items-center gap-1 p-0.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
              <button
                type="button"
                aria-pressed={genMode === 'random'}
                onClick={() => onChangeMode('random')}
                className={`px-2.5 py-1 rounded-ae-md text-micro font-semibold transition-colors ${
                  genMode === 'random'
                    ? 'bg-tonal-indigo text-tonal-on-indigo'
                    : 'text-chrome-muted hover:text-chrome'
                }`}
              >
                {t('vault.genModeRandom')}
              </button>
              <button
                type="button"
                aria-pressed={genMode === 'passphrase'}
                onClick={() => onChangeMode('passphrase')}
                className={`px-2.5 py-1 rounded-ae-md text-micro font-semibold transition-colors ${
                  genMode === 'passphrase'
                    ? 'bg-tonal-indigo text-tonal-on-indigo'
                    : 'text-chrome-muted hover:text-chrome'
                }`}
              >
                {t('vault.genModePassphrase')}
              </button>
            </div>
          )}

          <button
            type="button"
            aria-label={t('common.close')}
            onClick={() => {
              cancelPendingDebounce();
              onClose();
            }}
            className="btn-ghost w-7 h-7 rounded-ae-md"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
      </div>

      <div className={`flex ${compact ? 'flex-col' : 'flex-wrap items-center'} gap-2`}>
        <div
          dir="ltr"
          className="flex-1 min-w-0 px-3.5 py-2.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest font-mono text-body tracking-wide select-all break-all [unicode-bidi:isolate]"
        >
          {generatedPreview ? renderColorizedPassword(generatedPreview) : '—'}
        </div>
        <div className="flex items-center gap-2 shrink-0 flex-wrap">
          <button
            type="button"
            onClick={() => {
              cancelPendingDebounce();
              onGenerate(showForm);
            }}
            className="inline-flex items-center gap-1.5 px-3 py-2 rounded-ae-lg bg-tonal-teal-soft text-tonal-on-teal-soft hover:opacity-90 text-caption font-semibold shrink-0"
          >
            <RefreshCw className="w-3.5 h-3.5" />
            {t('vault.generate')}
          </button>
          {generatedPreview && (onUsePassword || showForm) && (
            <button
              type="button"
              onClick={() => {
                if (onUsePassword) {
                  onUsePassword(generatedPreview);
                } else {
                  onGenerate(true);
                }
              }}
              className="aether-btn-secondary px-3 py-2 shrink-0 font-semibold"
            >
              <Check className="w-3.5 h-3.5 text-tonal-teal" />
              {t('vault.usePassword')}
            </button>
          )}
          {generatedPreview && (
            <button
              type="button"
              onClick={() => void handleCopy()}
              className="aether-btn-primary px-3 py-2 shrink-0"
            >
              {copied ? <Check className="w-3.5 h-3.5" /> : <Copy className="w-3.5 h-3.5" />}
              {t('common.copy')}
            </button>
          )}
        </div>
      </div>

      {generatedPreview && (
        <PasswordStrengthMeter
          length={generatedPreview.length}
          level={genEntropyBits >= 80 ? 4 : genEntropyBits >= 55 ? 3 : previewStrength.level}
          bits={genEntropyBits}
          showMinLength={false}
        />
      )}

      {genMode === 'passphrase' ? (
        <div className="flex flex-wrap items-center gap-x-4 gap-y-2.5 text-micro text-chrome-muted pt-0.5">
          <label className="flex items-center gap-2.5">
            <span>
              {t('vault.genWordCount')}:{' '}
              <strong className="text-chrome tabular-nums">{genWordCount}</strong>
            </span>
            <input
              type="range"
              min={3}
              max={8}
              value={genWordCount}
              aria-label={t('vault.genWordCount')}
              onChange={(e) => onChangeWordCount?.(Number(e.target.value))}
              className="accent-[var(--aether-tonal-indigo)] w-28"
            />
          </label>

          <div className="flex items-center gap-1.5">
            <span>{t('vault.genSeparator')}:</span>
            <div className="inline-flex items-center gap-1">
              {SEPARATOR_OPTIONS.map((opt) => (
                <button
                  key={opt.value}
                  type="button"
                  aria-pressed={genSeparator === opt.value}
                  aria-label={`${t('vault.genSeparator')} ${opt.value === ' ' ? t('vault.genSeparatorSpace') : opt.label}`}
                  onClick={() => onChangeSeparator?.(opt.value)}
                  className={`w-7 h-6 rounded-ae-sm font-mono text-caption font-semibold transition-colors ${
                    genSeparator === opt.value
                      ? 'bg-tonal-indigo text-tonal-on-indigo'
                      : 'bg-tonal-tile text-chrome-secondary hover:text-chrome shadow-ae-rest'
                  }`}
                >
                  {opt.label}
                </button>
              ))}
            </div>
          </div>

          <Checkbox
            checked={genCapitalize}
            onChange={(v) => onChangeCapitalize?.(v)}
            label={t('vault.genCapitalize')}
          />
          <Checkbox
            checked={genIncludeNumber}
            onChange={(v) => onChangeIncludeNumber?.(v)}
            label={t('vault.genIncludeNumber')}
          />
        </div>
      ) : (
        <div className="flex flex-wrap items-center gap-x-4 gap-y-2 text-micro text-chrome-muted pt-0.5">
          <label className="flex items-center gap-2.5">
            <span>
              {t('vault.length')}: <strong className="text-chrome tabular-nums">{genLength}</strong>
            </span>
            <input
              type="range"
              min={8}
              max={64}
              value={genLength}
              aria-label={t('vault.length')}
              onChange={(e) => onChangeLength(Number(e.target.value))}
              className="accent-[var(--aether-tonal-indigo)] w-28"
            />
          </label>
          <Checkbox
            checked={genUpper}
            disabled={genUpper && activeCharsetCount <= 1}
            onChange={(v) => {
              if (v || activeCharsetCount > 1) onChangeUpper(v);
            }}
            label="A–Z"
          />
          <Checkbox
            checked={genLower}
            disabled={genLower && activeCharsetCount <= 1}
            onChange={(v) => {
              if (v || activeCharsetCount > 1) onChangeLower(v);
            }}
            label="a–z"
          />
          <Checkbox
            checked={genNumbers}
            disabled={genNumbers && activeCharsetCount <= 1}
            onChange={(v) => {
              if (v || activeCharsetCount > 1) onChangeNumbers(v);
            }}
            label={`${t('vault.numbers')} (0–9)`}
          />
          <Checkbox
            checked={genSymbols}
            disabled={genSymbols && activeCharsetCount <= 1}
            onChange={(v) => {
              if (v || activeCharsetCount > 1) onChangeSymbols(v);
            }}
            label={`${t('vault.symbols')} (!@#)`}
          />
          {onChangeExcludeAmbiguous && (
            <Checkbox
              checked={genExcludeAmbiguous}
              onChange={onChangeExcludeAmbiguous}
              label={t('vault.genExcludeAmbiguous')}
            />
          )}
        </div>
      )}
    </div>
  );
};
