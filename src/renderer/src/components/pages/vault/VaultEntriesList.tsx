import React, { Suspense, lazy } from 'react';
import { ArrowUpDown, KeyRound, Plus, Search, X } from 'lucide-react';
import type { TotpCode, VaultEntrySummary } from '@shared/security-types';
import { useI18n } from '../../../i18n';
import type { VaultEntriesController } from './useVaultEntries';
import { VaultEntryDetail } from './VaultEntryDetail';
import type { DetailCopyField, EntryQuickFilter, EntrySortOption } from './vaultTypes';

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
  search?: string;
  onChangeSearch?: (value: string) => void;
  searchInputRef?: React.RefObject<HTMLInputElement | null>;
  quickFilter?: EntryQuickFilter;
  onChangeQuickFilter?: (filter: EntryQuickFilter) => void;
  sortBy?: EntrySortOption;
  onChangeSortBy?: (sort: EntrySortOption) => void;
  availableTags?: string[];
  selectedTag?: string | null;
  onSelectTag?: (tag: string | null) => void;
  healthSeverityMap?: Record<string, 'none' | 'warning' | 'critical'>;
  healthIssuesMap?: Record<string, Array<'weak' | 'short' | 'reused' | 'old'>>;
  onOpenNewForm: () => void;
  onClearSearch: () => void;
  onCopyPassword: (id: string) => Promise<boolean>;
  onFlashDetailCopy: (field: DetailCopyField) => void;
  onToggleFavorite?: (entry: VaultEntrySummary) => void;
  onDuplicate?: (id: string) => void;
  onOpenSite?: (url: string) => void;
  onRotatePassword?: (id: string) => void;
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
  search = '',
  onChangeSearch,
  searchInputRef,
  quickFilter = 'all',
  onChangeQuickFilter,
  sortBy = 'lastUsed',
  onChangeSortBy,
  availableTags = [],
  selectedTag = null,
  onSelectTag,
  healthSeverityMap = {},
  healthIssuesMap = {},
  onOpenNewForm,
  onClearSearch,
  onCopyPassword,
  onFlashDetailCopy,
  onToggleFavorite,
  onDuplicate,
  onOpenSite,
  onRotatePassword,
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

  const handleListKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    if (filtered.length === 0) return;
    const tag = (e.target as HTMLElement)?.tagName;
    if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return;
    e.preventDefault();
    const currentIndex = selectedEntry
      ? filtered.findIndex((item) => item.id === selectedEntry.id)
      : -1;
    const nextIndex =
      e.key === 'ArrowDown'
        ? Math.min(filtered.length - 1, currentIndex + 1)
        : Math.max(0, currentIndex <= 0 ? 0 : currentIndex - 1);
    const next = filtered[nextIndex];
    if (next) handleSelectCard(next.id);
  };

  const filterToolbar = onChangeSearch ? (
    <div className="space-y-2 shrink-0 pb-2 border-b border-[var(--aether-border)]">
      <div className="flex items-center gap-2">
        <div className="flex items-center gap-2 h-8.5 px-2.5 rounded-r-lg bg-tonal-tile border border-transparent focus-within:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)] flex-1 min-w-0">
          <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
          <input
            ref={searchInputRef}
            aria-label={t('vault.searchPlaceholder')}
            value={search}
            onChange={(e) => onChangeSearch(e.target.value)}
            placeholder={t('vault.searchPlaceholder')}
            className="flex-1 min-w-0 bg-transparent text-[12px] outline-none placeholder:text-chrome-muted"
          />
          {search.length > 0 && (
            <button
              type="button"
              aria-label={t('common.clear')}
              title={t('common.clear')}
              onClick={() => onChangeSearch('')}
              className="p-0.5 rounded-full text-chrome-muted hover:text-chrome shrink-0"
            >
              <X className="w-3 h-3" />
            </button>
          )}
        </div>

        {onChangeSortBy && (
          <div className="relative flex items-center shrink-0">
            <ArrowUpDown className="w-3 h-3 text-chrome-muted absolute start-2 pointer-events-none" />
            <select
              aria-label={t('vault.sortRecentUsed')}
              value={sortBy}
              onChange={(e) => onChangeSortBy(e.target.value as EntrySortOption)}
              className="h-8.5 ps-6 pe-2 rounded-r-lg bg-tonal-tile text-[11px] font-medium text-chrome shadow-[var(--aether-shadow-rest)] border border-transparent focus:border-[var(--aether-tonal-indigo)] outline-none"
            >
              <option value="lastUsed">{t('vault.sortRecentUsed')}</option>
              <option value="updated">{t('vault.sortRecentUpdated')}</option>
              <option value="alpha">{t('vault.sortAlpha')}</option>
            </select>
          </div>
        )}
      </div>

      {onChangeQuickFilter && (
        <div className="flex flex-wrap items-center gap-1">
          {(
            [
              ['all', t('vault.filterAll')],
              ['favorites', t('vault.filterFavorites')],
              ['2fa', t('vault.filter2fa')],
              ['issues', t('vault.filterIssues')],
            ] as Array<[EntryQuickFilter, string]>
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              aria-pressed={quickFilter === id}
              onClick={() => onChangeQuickFilter(id)}
              className={`px-2 py-0.5 rounded-full text-[11px] font-medium transition-colors ${
                quickFilter === id
                  ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                  : 'bg-tonal-tile text-chrome-muted hover:text-chrome'
              }`}
            >
              {label}
            </button>
          ))}

          {onSelectTag &&
            availableTags.map((tag) => {
              const active = selectedTag === tag;
              return (
                <button
                  key={tag}
                  type="button"
                  aria-pressed={active}
                  onClick={() => onSelectTag(active ? null : tag)}
                  className={`px-2 py-0.5 rounded-full text-[11px] font-medium transition-colors ${
                    active
                      ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-semibold'
                      : 'bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome'
                  }`}
                >
                  #{tag}
                </button>
              );
            })}
        </div>
      )}
    </div>
  ) : null;

  if (!useMasterDetail) {
    return (
      <div className="flex-1 flex flex-col gap-3 min-h-0 overflow-hidden">
        {filterToolbar}
        <div className="flex-1 overflow-y-auto space-y-3 min-h-0">
          {showForm && entryFormSlot}

          {entriesCount === 0 ? (
            <div className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] py-16 px-6 text-center space-y-3">
              <div className="w-12 h-12 mx-auto rounded-r-xl bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
                <KeyRound className="w-6 h-6" />
              </div>
              <div className="text-[14px] font-semibold text-chrome">{t('vault.empty')}</div>
              <p className="text-[12px] text-chrome-muted max-w-sm mx-auto">{t('vault.desc')}</p>
              <button
                type="button"
                onClick={onOpenNewForm}
                className="inline-flex items-center gap-1.5 px-4 py-2 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12.5px] font-semibold hover:opacity-95"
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
                className="px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-surface-low)] shadow-[var(--aether-shadow-rest)] hover:bg-[var(--aether-tonal-surface)] text-[12px] text-chrome"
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
                          healthSeverity={healthSeverityMap[entry.id] ?? 'none'}
                          onToggleFavorite={onToggleFavorite}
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
      </div>
    );
  }

  return (
    /* 3-Pane Pro Desktop: Middle List Pane + Right Inspector */
    <div className="flex-1 min-h-0 grid grid-cols-1 lg:grid-cols-12 gap-4">
      {/* Middle Column: Search + Sort + Filter Chips + Entry List */}
      <div
        onKeyDown={handleListKeyDown}
        className="lg:col-span-5 flex flex-col gap-2 min-h-0 rounded-r-2xl bg-[var(--aether-tonal-surface-low)] p-2.5 overflow-hidden"
      >
        {filterToolbar}
        <div
          ref={masterVirtual.containerRef}
          onScroll={masterVirtual.onScroll}
          className="flex-1 overflow-y-auto min-h-0"
        >
          {filtered.length === 0 ? (
            <div className="rounded-r-lg bg-tonal-tile text-center py-12 px-4 text-chrome-muted text-[13px] space-y-2.5">
              <Search className="w-7 h-7 mx-auto opacity-45" />
              <div>{t('vault.noSearchMatches')}</div>
              <button
                type="button"
                onClick={onClearSearch}
                className="px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-[12px] text-chrome"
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
                        healthSeverity={healthSeverityMap[entry.id] ?? 'none'}
                        onSelect={handleSelectCard}
                        onToggleFavorite={onToggleFavorite}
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
      </div>

      {/* Right Column: Detail Inspector or Create/Edit Form */}
      <div className="lg:col-span-7 overflow-y-auto min-h-0">
        {showForm ? (
          entryFormSlot
        ) : selectedEntry ? (
          <VaultEntryDetail
            entry={selectedEntry}
            revealedPassword={revealed[selectedEntry.id]}
            confirmingDelete={confirmDeleteId === selectedEntry.id}
            detailCopied={detailCopied}
            healthIssues={healthIssuesMap[selectedEntry.id] ?? []}
            totpSlot={detailTotpSlot}
            onEdit={handleEditCard}
            onDuplicate={onDuplicate}
            onToggleFavorite={onToggleFavorite}
            onOpenSite={onOpenSite}
            onRotatePassword={onRotatePassword}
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
