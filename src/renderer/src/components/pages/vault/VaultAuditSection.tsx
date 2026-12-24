import React, { Suspense, lazy } from 'react';
import { X } from 'lucide-react';
import type {
  VaultBreachReport,
  VaultEntrySummary,
  VaultHealthReport,
} from '@shared/security-types';
import { useI18n } from '../../../i18n';
import { clearNeverSaveOrigins, removeNeverSaveOrigin } from '../../vault/vaultUtils';

const VaultHealthPanel = lazy(() =>
  import('../../vault/VaultHealthPanel').then((m) => ({ default: m.VaultHealthPanel }))
);

export interface VaultAuditSectionProps {
  compact: boolean;
  entries: VaultEntrySummary[];
  health: VaultHealthReport | null;
  scoreColor: string;
  breachReport: VaultBreachReport | null;
  checkingBreaches: boolean;
  breachError: boolean;
  neverSaveOrigins: string[];
  onCheckBreaches: () => void;
  onEditEntry: (entryId: string) => void;
  onClearedNeverSave: () => void;
}

export const VaultAuditSection: React.FC<VaultAuditSectionProps> = ({
  compact,
  entries,
  health,
  scoreColor,
  breachReport,
  checkingBreaches,
  breachError,
  neverSaveOrigins,
  onCheckBreaches,
  onEditEntry,
  onClearedNeverSave,
}) => {
  const { t } = useI18n();

  return (
    <Suspense fallback={null}>
      <div className="flex-1 overflow-y-auto space-y-4 min-h-0">
        <VaultHealthPanel
          compact={compact}
          entries={entries}
          health={health}
          scoreColor={scoreColor}
          breachReport={breachReport}
          checkingBreaches={checkingBreaches}
          breachError={breachError}
          onCheckBreaches={onCheckBreaches}
          onEditEntry={onEditEntry}
        />
        {neverSaveOrigins.length > 0 && (
          <div className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-2.5">
            <div className="flex items-center justify-between gap-2">
              <div className="space-y-0.5">
                <div className="text-caption font-semibold text-chrome">
                  {t('vault.neverSaveTitle')} ({neverSaveOrigins.length})
                </div>
                <p className="text-micro text-chrome-muted">{t('vault.neverSaveDesc')}</p>
              </div>
              <button
                type="button"
                onClick={() => {
                  clearNeverSaveOrigins();
                  onClearedNeverSave();
                }}
                className="text-micro font-medium text-status-danger-fg hover:underline shrink-0"
              >
                {t('common.clear')}
              </button>
            </div>
            <div className="flex flex-wrap gap-1.5">
              {neverSaveOrigins.map((item) => (
                <span
                  key={item}
                  className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-ae-md bg-tonal-tile shadow-ae-rest text-micro font-mono"
                >
                  <span className="truncate max-w-[240px]" title={item}>
                    {item}
                  </span>
                  <button
                    type="button"
                    aria-label={`${t('vault.neverSaveRemove')}: ${item}`}
                    title={t('vault.neverSaveRemove')}
                    onClick={() => removeNeverSaveOrigin(item)}
                    className="p-0.5 rounded-ae-xs text-chrome-muted hover:text-status-danger-fg hover:bg-status-danger-bg"
                  >
                    <X className="w-3 h-3" />
                  </button>
                </span>
              ))}
            </div>
          </div>
        )}
      </div>
    </Suspense>
  );
};
