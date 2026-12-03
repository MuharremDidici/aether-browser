import React, { useMemo } from 'react';
import { Copy, RefreshCw, Sliders, X } from 'lucide-react';
import { useI18n } from '../../i18n';

export interface VaultGeneratorDrawerProps {
  genLength: number;
  genUpper: boolean;
  genLower: boolean;
  genNumbers: boolean;
  genSymbols: boolean;
  generatedPreview: string;
  showForm: boolean;
  onChangeLength: (len: number) => void;
  onChangeUpper: (v: boolean) => void;
  onChangeLower: (v: boolean) => void;
  onChangeNumbers: (v: boolean) => void;
  onChangeSymbols: (v: boolean) => void;
  onGenerate: (applyToForm: boolean) => void;
  onCopy: (text: string, label: string) => void;
  onClose: () => void;
}

export const VaultGeneratorDrawer: React.FC<VaultGeneratorDrawerProps> = ({
  genLength,
  genUpper,
  genLower,
  genNumbers,
  genSymbols,
  generatedPreview,
  showForm,
  onChangeLength,
  onChangeUpper,
  onChangeLower,
  onChangeNumbers,
  onChangeSymbols,
  onGenerate,
  onCopy,
  onClose,
}) => {
  const { t } = useI18n();

  const genEntropyBits = useMemo(() => {
    let pool = 0;
    if (genLower) pool += 26;
    if (genUpper) pool += 26;
    if (genNumbers) pool += 10;
    if (genSymbols) pool += 22;
    if (pool === 0) pool = 26;
    return Math.round(genLength * Math.log2(pool));
  }, [genLength, genLower, genUpper, genNumbers, genSymbols]);

  return (
    <div className="surface-popover rounded-2xl bg-chrome-surface border border-accent/60 p-4 space-y-3">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 text-[13px] font-semibold">
          <Sliders className="w-4 h-4 text-accent" />
          <span>{t('vault.generate')}</span>
          <span
            className={`px-2 py-0.5 rounded-full text-[10px] font-mono font-semibold ${
              genEntropyBits >= 80
                ? 'bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)]'
                : genEntropyBits >= 55
                  ? 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)]'
                  : 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
            }`}
          >
            {t('vault.bits', { bits: genEntropyBits })}
          </span>
        </div>
        <button
          type="button"
          aria-label={t('common.close')}
          onClick={onClose}
          className="p-1 rounded hover:bg-chrome-hover text-chrome-muted"
        >
          <X className="w-4 h-4" />
        </button>
      </div>

      <div className="flex items-center gap-2">
        <div className="flex-1 px-3 py-2 rounded-xl bg-chrome-bg border border-chrome font-mono text-[13px] select-all truncate">
          {generatedPreview || '—'}
        </div>
        <button
          type="button"
          onClick={() => onGenerate(showForm)}
          className="inline-flex items-center gap-1 px-3 py-2 rounded-xl bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] hover:opacity-90 text-[12px] font-semibold shrink-0"
        >
          <RefreshCw className="w-3.5 h-3.5" />
          {t('vault.generate')}
        </button>
        {generatedPreview && (
          <button
            type="button"
            onClick={() => onCopy(generatedPreview, t('vault.password'))}
            className="inline-flex items-center gap-1 px-3 py-2 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold shrink-0"
          >
            <Copy className="w-3.5 h-3.5" />
            {t('common.copy')}
          </button>
        )}
      </div>

      <div className="flex flex-wrap items-center gap-4 text-[11px] text-chrome-muted">
        <label className="flex items-center gap-2">
          <span>
            {t('vault.length')}: <strong className="text-chrome tabular-nums">{genLength}</strong>
          </span>
          <input
            type="range"
            min={8}
            max={64}
            value={genLength}
            onChange={(e) => onChangeLength(Number(e.target.value))}
            className="accent-[var(--aether-accent)]"
          />
        </label>
        <label className="flex items-center gap-1.5 cursor-pointer">
          <input
            type="checkbox"
            checked={genUpper}
            onChange={(e) => onChangeUpper(e.target.checked)}
            className="accent-[var(--aether-accent)]"
          />
          A–Z
        </label>
        <label className="flex items-center gap-1.5 cursor-pointer">
          <input
            type="checkbox"
            checked={genLower}
            onChange={(e) => onChangeLower(e.target.checked)}
            className="accent-[var(--aether-accent)]"
          />
          a–z
        </label>
        <label className="flex items-center gap-1.5 cursor-pointer">
          <input
            type="checkbox"
            checked={genNumbers}
            onChange={(e) => onChangeNumbers(e.target.checked)}
            className="accent-[var(--aether-accent)]"
          />
          {t('vault.numbers')} (0–9)
        </label>
        <label className="flex items-center gap-1.5 cursor-pointer">
          <input
            type="checkbox"
            checked={genSymbols}
            onChange={(e) => onChangeSymbols(e.target.checked)}
            className="accent-[var(--aether-accent)]"
          />
          {t('vault.symbols')} (!@#)
        </label>
      </div>
    </div>
  );
};
