import React from 'react';
import { useI18n } from '../../i18n';
import { MIN_MASTER_PASSWORD_LENGTH } from './vaultUtils';

const STRENGTH_COLORS = [
  'bg-tonal-surface-high',
  'bg-status-danger-fg',
  'bg-status-warning-fg',
  'bg-tonal-teal',
  'bg-tonal-teal',
] as const;

const STRENGTH_LABEL_KEYS: Record<0 | 1 | 2 | 3 | 4, string> = {
  0: 'vault.strengthEmpty',
  1: 'vault.strengthWeak',
  2: 'vault.strengthFair',
  3: 'vault.strengthGood',
  4: 'vault.strengthStrong',
};

const STRENGTH_TEXT_COLORS = [
  'text-chrome-muted',
  'text-status-danger-fg',
  'text-status-warning-fg',
  'text-tonal-teal',
  'text-tonal-teal',
] as const;

export const PasswordStrengthMeter: React.FC<{
  length: number;
  level: 0 | 1 | 2 | 3 | 4;
  bits: number;
  showMinLength?: boolean;
}> = ({ length, level, bits, showMinLength = true }) => {
  const { t } = useI18n();
  return (
    <div className="space-y-1.5">
      <div className="grid grid-cols-4 gap-1">
        {[1, 2, 3, 4].map((seg) => (
          <div
            key={seg}
            className={`h-1.5 rounded-full transition-colors ${
              level >= seg ? STRENGTH_COLORS[level] : 'bg-tonal-surface-high'
            }`}
          />
        ))}
      </div>
      <div className="flex items-center justify-between gap-2 text-micro text-chrome-muted tabular-nums">
        <div className="flex items-center gap-2">
          <span className={`font-semibold ${STRENGTH_TEXT_COLORS[level]}`}>
            {t(STRENGTH_LABEL_KEYS[level])}
          </span>
          {showMinLength && (
            <span
              className={
                length >= MIN_MASTER_PASSWORD_LENGTH
                  ? 'text-tonal-teal'
                  : 'text-status-warning-fg'
              }
            >
              {length} / {MIN_MASTER_PASSWORD_LENGTH}+
            </span>
          )}
        </div>
        <span className="font-mono">{t('vault.bits', { bits })}</span>
      </div>
    </div>
  );
};
