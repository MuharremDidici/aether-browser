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

export interface VaultGeneratorDrawerProps {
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
  onCopy: (text: string, label: string) => void;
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
  onCopy,
  onClose,
}) => {
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);
  const copyTimerRef = useRef<number | null>(null);

  const activeCharsetCount =
    (genUpper ? 1 : 0) + (genLower ? 1 : 0) + (genNumbers ? 1 : 0) + (genSymbols ? 1 : 0);

  const isMountedRef = useRef(false);
  useEffect(() => {
    if (!isMountedRef.current) {
      isMountedRef.current = true;
      return;
    }
    const timer = window.setTimeout(() => {
      onGenerate(false);
    }, 80);
    return () => window.clearTimeout(timer);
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
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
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

  const handleCopy = () => {
    if (!generatedPreview) return;
    onCopy(generatedPreview, t('vault.password'));
    setCopied(true);
    if (copyTimerRef.current !== null) {
      window.clearTimeout(copyTimerRef.current);
    }
    copyTimerRef.current = window.setTimeout(() => {
      setCopied(false);
      copyTimerRef.current = null;
    }, 1600);
  };

  return (
    <div className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] p-4 space-y-3.5 shrink-0">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 text-[13px] font-semibold text-chrome">
          <Sliders className="w-4 h-4 text-[var(--aether-tonal-teal)]" />
          <span>{t('vault.generate')}</span>
          <span
            className={`px-2 py-0.5 rounded-full text-[11px] font-mono font-semibold tabular-nums ${
              genEntropyBits >= 80
                ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                : genEntropyBits >= 55
                  ? 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)]'
                  : 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
            }`}
          >
            {t('vault.bits', { bits: genEntropyBits })}
          </span>
        </div>

        <div className="flex items-center gap-2">
          {onChangeMode && (
            <div className="inline-flex items-center gap-1 p-0.5 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)]">
              <button
                type="button"
                aria-pressed={genMode === 'random'}
                onClick={() => onChangeMode('random')}
                className={`px-2.5 py-1 rounded-r-md text-[11px] font-semibold transition-colors ${
                  genMode === 'random'
                    ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                    : 'text-chrome-muted hover:text-chrome'
                }`}
              >
                {t('vault.genModeRandom')}
              </button>
              <button
                type="button"
                aria-pressed={genMode === 'passphrase'}
                onClick={() => onChangeMode('passphrase')}
                className={`px-2.5 py-1 rounded-r-md text-[11px] font-semibold transition-colors ${
                  genMode === 'passphrase'
                    ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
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
            onClick={onClose}
            className="w-7 h-7 rounded-r-md hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome flex items-center justify-center"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
      </div>

      <div className={`flex ${compact ? 'flex-col' : 'flex-wrap items-center'} gap-2`}>
        <div className="flex-1 min-w-0 px-3.5 py-2.5 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] font-mono text-[13.5px] tracking-wide select-all break-all">
          {generatedPreview ? renderColorizedPassword(generatedPreview) : '—'}
        </div>
        <div className="flex items-center gap-2 shrink-0">
          <button
            type="button"
            onClick={() => onGenerate(showForm)}
            className="inline-flex items-center gap-1.5 px-3 py-2 rounded-r-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] hover:opacity-90 text-[12px] font-semibold shrink-0"
          >
            <RefreshCw className="w-3.5 h-3.5" />
            {t('vault.generate')}
          </button>
          {generatedPreview && (
            <button
              type="button"
              onClick={handleCopy}
              className="inline-flex items-center gap-1.5 px-3 py-2 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 shrink-0"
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
        <div className="flex flex-wrap items-center gap-x-4 gap-y-2.5 text-[11.5px] text-chrome-muted pt-0.5">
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
                  aria-label={`${t('vault.genSeparator')} ${opt.label}`}
                  onClick={() => onChangeSeparator?.(opt.value)}
                  className={`w-7 h-6 rounded-[6px] font-mono text-[12px] font-semibold transition-colors ${
                    genSeparator === opt.value
                      ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                      : 'bg-tonal-tile text-chrome-secondary hover:text-chrome shadow-[var(--aether-shadow-rest)]'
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
        <div className="flex flex-wrap items-center gap-x-4 gap-y-2 text-[11.5px] text-chrome-muted pt-0.5">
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
