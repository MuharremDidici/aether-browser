import React from 'react';
import { useI18n } from '../../i18n';
import { MIN_MASTER_PASSWORD_LENGTH } from './vaultUtils';

const STRENGTH_COLORS = [
  'bg-chrome-elevated',
  'bg-rose-500',
  'bg-amber-400',
  'bg-cyan-400',
  'bg-emerald-400',
] as const;

export const PasswordStrengthMeter: React.FC<{
  length: number;
  level: 0 | 1 | 2 | 3 | 4;
  bits: number;
}> = ({ length, level, bits }) => {
  const { t } = useI18n();
  return (
    <div className="space-y-1.5">
      <div className="grid grid-cols-4 gap-1">
        {[1, 2, 3, 4].map((seg) => (
          <div
            key={seg}
            className={`h-1.5 rounded-full transition-colors ${
              level >= seg ? STRENGTH_COLORS[level] : 'bg-chrome-elevated'
            }`}
          />
        ))}
      </div>
      <div className="flex items-center justify-between text-[11px] text-chrome-muted tabular-nums">
        <span
          className={
            length >= MIN_MASTER_PASSWORD_LENGTH
              ? 'text-[var(--aether-success-fg)]'
              : 'text-[var(--aether-warning-fg)]'
          }
        >
          {length} / {MIN_MASTER_PASSWORD_LENGTH}+
        </span>
        <span className="font-mono">{t('vault.bits', { bits })}</span>
      </div>
    </div>
  );
};
