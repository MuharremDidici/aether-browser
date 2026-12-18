import React, { Suspense, lazy } from 'react';
import { KeyRound, Plus, Search } from 'lucide-react';
import type { TotpCode, VaultEntrySummary } from '@shared/security-types';
import { useI18n } from '../../../i18n';
import type { VaultEntriesController } from './useVaultEntries';
import { VaultEntryDetail } from './VaultEntryDetail';
import type { DetailCopyField } from './vaultTypes';

const VaultEntryCard = lazy(() =>
  import('../../vault/VaultEntryCard').then((m) => ({ default: m.VaultEntryCard }))
);

export interface VaultEntriesListProps {
  compact: boolean;
  entriesCount: number;
  showForm: boolean;
  entryFormSlot: React.ReactNode;
  detailTotpSlot?: React.ReactNode;
  entriesCtrl: VaultEntriesController;
  totpMap: Record<string, TotpCode>;
  totpExpiresAtMap: Record<string, number>;
  revealed: Record<string, string>;
  confirmDeleteId: string | null;
  detailCopied: DetailCopyField | null;
  onOpenNewForm: () => void;
  onClearSearch: () => void;
  onCopyPassword: (id: string) => Promise<boolean>;
  onFlashDetailCopy: (field: DetailCopyField) => void;
}

export const VaultEntriesList: React.FC<VaultEntriesListProps> = ({
  compact,
  entriesCount,
  showForm,
  entryFormSlot,
  detailTotpSlot,
  entriesCtrl,
  totpMap,
  totpExpiresAtMap,
  revealed,
  confirmDeleteId,
  detailCopied,
  onOpenNewForm,
  onClearSearch,
  onCopyPassword,
  onFlashDetailCopy,
}) => {
  const { t } = useI18n();
  const {
    filtered,
    selectedEntry,
    useMasterDetail,
    compactVirtual,
    masterVirtual,
    handleSelectCard,
    handleCopyCardUsername,
    handleCopyCardTotp,
    handleEditCard,
    handleToggleRevealCard,
    handleRequestDeleteCard,
    handleConfirmDeleteCard,
    handleCancelDeleteCard,
  } = entriesCtrl;

  if (!useMasterDetail) {
    return (
      <div className="flex-1 overflow-y-auto space-y-3 min-h-0">
        {showForm && entryFormSlot}

        {entriesCount === 0 ? (
          <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] py-16 px-6 text-center space-y-3">
            <div className="w-12 h-12 mx-auto rounded-[16px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
              <KeyRound className="w-6 h-6" />
            </div>
            <div className="text-[14px] font-semibold text-chrome">{t('vault.empty')}</div>
            <p className="text-[12px] text-chrome-muted max-w-sm mx-auto">{t('vault.desc')}</p>
            <button
              type="button"
              onClick={onOpenNewForm}
              className="inline-flex items-center gap-1.5 px-4 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12.5px] font-semibold hover:opacity-95"
            >
              <Plus className="w-4 h-4" />
              {t('vault.newEntry')}
            </button>
          </div>
        ) : filtered.length === 0 ? (
          <div className="text-center py-12 text-chrome-muted text-[13px] space-y-2.5">
            <Search className="w-7 h-7 mx-auto opacity-45" />
            <div>{t('vault.noSearchMatches')}</div>
            <button
              type="button"
              onClick={onClearSearch}
              className="px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-surface-low)] shadow-[var(--aether-shadow-rest)] hover:bg-[var(--aether-tonal-surface)] text-[12px] text-chrome"
            >
              {t('common.clear')}
            </button>
          </div>
        ) : (
          <Suspense fallback={null}>
            <div
              ref={compactVirtual.containerRef}
              onScroll={compactVirtual.onScroll}
              className="flex-1 overflow-y-auto min-h-0"
            >
              <div style={{ height: compactVirtual.totalHeight, position: 'relative' }}>
                <div
                  style={{ transform: `translateY(${compactVirtual.offsetY}px)` }}
                  className="space-y-2.5"
                >
                  {compactVirtual.visibleItems.map(({ item: entry }: { item: VaultEntrySummary }) => {
                    const entryTotp = totpMap[entry.id];
                    return (
                      <VaultEntryCard
                        key={entry.id}
                        compact={compact}
                        entry={entry}
                        totp={entryTotp}
                        totpRemainingSecs={entryTotp?.remainingSecs}
                        totpExpiresAtMs={totpExpiresAtMap[entry.id]}
                        revealedPassword={revealed[entry.id]}
                        confirmingDelete={confirmDeleteId === entry.id}
                        onCopyUsername={handleCopyCardUsername}
                        onCopyPassword={onCopyPassword}
                        onCopyTotp={handleCopyCardTotp}
                        onEdit={handleEditCard}
                        onToggleReveal={handleToggleRevealCard}
                        onRequestDelete={handleRequestDeleteCard}
                        onConfirmDelete={handleConfirmDeleteCard}
                        onCancelDelete={handleCancelDeleteCard}
                      />
                    );
                  })}
                </div>
              </div>
            </div>
          </Suspense>
        )}
      </div>
    );
  }

  return (
    /* Full-page 1Password/Bitwarden Master-Detail Workspace */
    <div className="flex-1 min-h-0 grid grid-cols-1 lg:grid-cols-12 gap-4">
      {/* Left Column: Searchable Entry List */}
      <div
        ref={masterVirtual.containerRef}
        onScroll={masterVirtual.onScroll}
        className="lg:col-span-6 xl:col-span-5 flex flex-col gap-2 overflow-y-auto min-h-0 rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-2.5"
      >
        {filtered.length === 0 ? (
          <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-center py-12 px-4 text-chrome-muted text-[13px] space-y-2.5">
            <Search className="w-7 h-7 mx-auto opacity-45" />
            <div>{t('vault.noSearchMatches')}</div>
            <button
              type="button"
              onClick={onClearSearch}
              className="px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-[12px] text-chrome"
            >
              {t('common.clear')}
            </button>
          </div>
        ) : (
          <Suspense fallback={null}>
            <div style={{ height: masterVirtual.totalHeight, position: 'relative' }}>
              <div
                style={{ transform: `translateY(${masterVirtual.offsetY}px)` }}
                className="space-y-2"
              >
                {masterVirtual.visibleItems.map(({ item: entry }: { item: VaultEntrySummary }) => {
                  const entryTotp = totpMap[entry.id];
                  return (
                    <VaultEntryCard
                      key={entry.id}
                      compact={false}
                      selected={!showForm && selectedEntry?.id === entry.id}
                      entry={entry}
                      totp={entryTotp}
                      totpRemainingSecs={entryTotp?.remainingSecs}
                      totpExpiresAtMs={totpExpiresAtMap[entry.id]}
                      revealedPassword={revealed[entry.id]}
                      confirmingDelete={confirmDeleteId === entry.id}
                      onSelect={handleSelectCard}
                      onCopyUsername={handleCopyCardUsername}
                      onCopyPassword={onCopyPassword}
                      onCopyTotp={handleCopyCardTotp}
                      onEdit={handleEditCard}
                      onToggleReveal={handleToggleRevealCard}
                      onRequestDelete={handleRequestDeleteCard}
                      onConfirmDelete={handleConfirmDeleteCard}
                      onCancelDelete={handleCancelDeleteCard}
                    />
                  );
                })}
              </div>
            </div>
          </Suspense>
        )}
      </div>

      {/* Right Column: Detail Inspector or Create/Edit Form */}
      <div className="lg:col-span-6 xl:col-span-7 overflow-y-auto min-h-0">
        {showForm ? (
          entryFormSlot
        ) : selectedEntry ? (
          <VaultEntryDetail
            entry={selectedEntry}
            revealedPassword={revealed[selectedEntry.id]}
            confirmingDelete={confirmDeleteId === selectedEntry.id}
            detailCopied={detailCopied}
            totpSlot={detailTotpSlot}
            onEdit={handleEditCard}
            onRequestDelete={handleRequestDeleteCard}
            onConfirmDelete={handleConfirmDeleteCard}
            onCancelDelete={handleCancelDeleteCard}
            onCopyUsername={handleCopyCardUsername}
            onToggleReveal={handleToggleRevealCard}
            onCopyPassword={onCopyPassword}
            onFlashDetailCopy={onFlashDetailCopy}
          />
        ) : null}
      </div>
    </div>
  );
};
