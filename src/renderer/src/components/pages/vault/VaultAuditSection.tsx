import React, { Suspense, lazy } from 'react';
import type {
  VaultBreachReport,
  VaultEntrySummary,
  VaultHealthReport,
} from '@shared/security-types';
import { NeverSaveOriginsList } from '../../vault/NeverSaveOriginsList';

const VaultHealthPanel = lazy(() =>
  import('../../vault/VaultHealthPanel').then((m) => ({ default: m.VaultHealthPanel }))
);

interface VaultAuditSectionProps {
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
}) => (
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
      <NeverSaveOriginsList
        origins={neverSaveOrigins}
        showEmpty={false}
        onCleared={onClearedNeverSave}
        className="rounded-ae-2xl bg-tonal-surface-low p-4"
      />
    </div>
  </Suspense>
);
