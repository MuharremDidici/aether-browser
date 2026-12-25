import React, { useMemo, useState } from 'react';
import { Copy, Edit2, FileText, Plus, Search, Star, Tag, Trash2, X } from 'lucide-react';
import type { VaultEntrySummary } from '@shared/security-types';
import { useI18n } from '../../../i18n';
import { EmptyState } from '../../ui/EmptyState';
import { formatRelativeDays } from '../../vault/vaultUtils';

interface VaultNotesTabProps {
  compact: boolean;
  notes: VaultEntrySummary[];
  search: string;
  confirmDeleteId: string | null;
  onClearSearch: () => void;
  onNewNote: () => void;
  onEditNote: (id: string) => void;
  onToggleFavorite: (entry: VaultEntrySummary) => void;
  onCopyNote: (text: string, label: string) => Promise<boolean>;
  onRequestDelete: (id: string) => void;
  onConfirmDelete: (id: string) => Promise<void>;
  onCancelDelete: () => void;
  showForm: boolean;
  onCloseForm?: () => void;
  entryFormSlot: React.ReactNode;
}

export const VaultNotesTab: React.FC<VaultNotesTabProps> = ({
  compact,
  notes,
  search,
  confirmDeleteId,
  onClearSearch,
  onNewNote,
  onEditNote,
  onToggleFavorite,
  onCopyNote,
  onRequestDelete,
  onConfirmDelete,
  onCancelDelete,
  showForm,
  onCloseForm,
  entryFormSlot,
}) => {
  const { t } = useI18n();
  const [selectedNoteId, setSelectedNoteId] = useState<string | null>(null);

  const filteredNotes = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return notes;
    return notes.filter(
      (n) =>
        n.title.toLowerCase().includes(q) ||
        (n.notes && n.notes.toLowerCase().includes(q)) ||
        (n.tags && n.tags.some((tg) => tg.toLowerCase().includes(q)))
    );
  }, [notes, search]);

  const activeNote = useMemo(() => {
    if (filteredNotes.length === 0) return null;
    return filteredNotes.find((n) => n.id === selectedNoteId) ?? filteredNotes[0] ?? null;
  }, [filteredNotes, selectedNoteId]);

  return (
    <div className="flex-1 flex flex-col gap-3 min-h-0 overflow-hidden">
      <div className="flex items-center justify-between gap-2 shrink-0">
        <h2 className="text-subhead font-semibold text-chrome flex items-center gap-2">
          <FileText className="w-4 h-4 text-tonal-teal" />
          <span>{t('vault.navNotes')}</span>
        </h2>
        <button
          type="button"
          onClick={onNewNote}
          className="aether-btn-primary px-3.5 py-1.5"
        >
          <Plus className="w-3.5 h-3.5" />
          <span>{t('vault.newNote')}</span>
        </button>
      </div>

      {compact ? (
        <div className="flex-1 overflow-y-auto space-y-3 min-h-0">
          {showForm && entryFormSlot}
          {notes.length === 0 ? (
            <div className="rounded-ae-2xl bg-tonal-surface-low">
              <EmptyState
                compact
                icon={<FileText className="w-5 h-5" />}
                title={t('vault.notesEmpty')}
              />
            </div>
          ) : filteredNotes.length === 0 ? (
            <EmptyState
              compact
              icon={<Search className="w-5 h-5" />}
              title={t('vault.noSearchMatches')}
              action={
                <button
                  type="button"
                  onClick={onClearSearch}
                  className="aether-btn-secondary px-3.5 py-1.5"
                >
                  {t('common.clear')}
                </button>
              }
            />
          ) : (
            filteredNotes.map((note) => (
              <div
                key={note.id}
                className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-2.5"
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0 flex-1">
                    <div className="text-body font-semibold text-chrome truncate">
                      {note.title}
                    </div>
                    <div className="text-micro text-chrome-muted tabular-nums">
                      {formatRelativeDays(note.updatedAt, t)}
                    </div>
                  </div>
                  <div className="flex items-center gap-1 shrink-0">
                    <button
                      type="button"
                      aria-pressed={Boolean(note.favorite)}
                      aria-label={note.favorite ? t('vault.favoriteRemove') : t('vault.favoriteAdd')}
                      onClick={() => onToggleFavorite(note)}
                      className={`p-1.5 rounded-ae-md ${
                        note.favorite ? 'text-status-warning-fg' : 'text-chrome-muted hover:text-status-warning-fg'
                      }`}
                    >
                      <Star className={`w-3.5 h-3.5 ${note.favorite ? 'fill-current' : ''}`} />
                    </button>
                    {note.notes && (
                      <button
                        type="button"
                        aria-label={`${t('common.copy')} ${note.title}`}
                        onClick={() => void onCopyNote(note.notes ?? '', note.title)}
                        className="p-1.5 rounded-ae-md text-chrome-muted hover:text-chrome"
                      >
                        <Copy className="w-3.5 h-3.5" />
                      </button>
                    )}
                    <button
                      type="button"
                      aria-label={`${t('common.edit')} ${note.title}`}
                      onClick={() => onEditNote(note.id)}
                      className="p-1.5 rounded-ae-md text-chrome-muted hover:text-chrome"
                    >
                      <Edit2 className="w-3.5 h-3.5" />
                    </button>
                    {confirmDeleteId === note.id ? (
                      <div className="inline-flex items-center gap-1">
                        <button
                          type="button"
                          onClick={() => void onConfirmDelete(note.id)}
                          className="aether-btn-danger px-2 py-1 rounded-ae-md text-micro"
                        >
                          {t('vault.confirmDelete')}
                        </button>
                        <button
                          type="button"
                          aria-label={t('common.cancel')}
                          onClick={onCancelDelete}
                          className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-md bg-tonal-tile text-chrome-muted"
                        >
                          <X className="w-3 h-3" />
                        </button>
                      </div>
                    ) : (
                      <button
                        type="button"
                        aria-label={`${t('common.delete')} ${note.title}`}
                        onClick={() => onRequestDelete(note.id)}
                        className="p-1.5 rounded-ae-md text-chrome-muted hover:text-status-danger-fg"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    )}
                  </div>
                </div>
                {note.notes && (
                  <p className="text-caption text-chrome-secondary whitespace-pre-wrap break-words leading-relaxed pt-2 border-t border-chrome">
                    {note.notes}
                  </p>
                )}
              </div>
            ))
          )}
        </div>
      ) : notes.length === 0 && !showForm ? (
        <div className="rounded-ae-2xl bg-tonal-surface-low">
          <EmptyState
            icon={<FileText className="w-5 h-5" />}
            title={t('vault.notesEmpty')}
            action={
              <button
                type="button"
                onClick={onNewNote}
                className="aether-btn-primary px-4 py-2"
              >
                <Plus className="w-4 h-4" />
                <span>{t('vault.newNote')}</span>
              </button>
            }
          />
        </div>
      ) : (
        <div className="flex-1 min-h-0 grid grid-cols-1 lg:grid-cols-12 gap-4">
          <div className="lg:col-span-5 rounded-ae-2xl bg-tonal-surface-low p-2.5 overflow-y-auto min-h-0 space-y-2">
            {filteredNotes.length === 0 ? (
              <EmptyState
                compact
                icon={<Search className="w-5 h-5" />}
                title={t('vault.noSearchMatches')}
              />
            ) : (
              filteredNotes.map((note) => {
                const selected = !showForm && activeNote?.id === note.id;
                return (
                  <button
                    key={note.id}
                    type="button"
                    onClick={() => {
                      if (showForm) onCloseForm?.();
                      setSelectedNoteId(note.id);
                    }}
                    className={`w-full text-start p-3 rounded-ae-lg transition-[background-color,box-shadow] shadow-ae-rest space-y-1 ${
                      selected
                        ? 'bg-tonal-tile ring-2 ring-[var(--aether-tonal-indigo)]'
                        : 'bg-tonal-tile hover:bg-tonal-surface'
                    }`}
                  >
                    <div className="flex items-center gap-1.5 min-w-0">
                      <FileText className="w-3.5 h-3.5 text-tonal-teal shrink-0" />
                      <span className="text-body font-semibold text-chrome truncate flex-1">
                        {note.title}
                      </span>
                      {note.favorite && (
                        <Star className="w-3 h-3 text-status-warning-fg fill-current shrink-0" />
                      )}
                    </div>
                    {note.notes && (
                      <p className="text-micro text-chrome-muted line-clamp-2 break-words">
                        {note.notes}
                      </p>
                    )}
                    <div className="text-micro text-chrome-muted tabular-nums">
                      {formatRelativeDays(note.updatedAt, t)}
                    </div>
                  </button>
                );
              })
            )}
          </div>

          <div className="lg:col-span-7 overflow-y-auto min-h-0">
            {showForm ? (
              entryFormSlot
            ) : activeNote ? (
              <div className="rounded-ae-2xl bg-tonal-surface-low p-5 space-y-4">
                <div className="flex items-start justify-between gap-3 pb-4 border-b border-chrome">
                  <div className="min-w-0 flex-1 space-y-1">
                    <h3 className="font-display text-title font-bold text-chrome truncate">
                      {activeNote.title}
                    </h3>
                    <div className="text-micro text-chrome-muted tabular-nums">
                      {t('vault.metaUpdated')}: {formatRelativeDays(activeNote.updatedAt, t)}
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    <button
                      type="button"
                      aria-pressed={Boolean(activeNote.favorite)}
                      aria-label={activeNote.favorite ? t('vault.favoriteRemove') : t('vault.favoriteAdd')}
                      onClick={() => onToggleFavorite(activeNote)}
                      className={`p-2 rounded-ae-md ${
                        activeNote.favorite
                          ? 'bg-status-warning-bg text-status-warning-fg'
                          : 'bg-tonal-surface text-chrome-muted hover:text-status-warning-fg'
                      }`}
                    >
                      <Star className={`w-3.5 h-3.5 ${activeNote.favorite ? 'fill-current' : ''}`} />
                    </button>
                    {activeNote.notes && (
                      <button
                        type="button"
                        onClick={() => void onCopyNote(activeNote.notes ?? '', activeNote.title)}
                        className="aether-btn-secondary px-3 py-1.5 rounded-ae-md"
                      >
                        <Copy className="w-3.5 h-3.5" />
                        <span>{t('common.copy')}</span>
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() => onEditNote(activeNote.id)}
                      className="aether-btn-secondary px-3 py-1.5 rounded-ae-md"
                    >
                      <Edit2 className="w-3.5 h-3.5" />
                      <span>{t('common.edit')}</span>
                    </button>
                    {confirmDeleteId === activeNote.id ? (
                      <div className="inline-flex items-center gap-1">
                        <button
                          type="button"
                          onClick={() => void onConfirmDelete(activeNote.id)}
                          className="aether-btn-danger px-2.5 py-1.5 rounded-ae-md"
                        >
                          {t('vault.confirmDelete')}
                        </button>
                        <button
                          type="button"
                          onClick={onCancelDelete}
                          className="aether-btn-secondary px-2.5 py-1.5 rounded-ae-md"
                        >
                          {t('common.cancel')}
                        </button>
                      </div>
                    ) : (
                      <button
                        type="button"
                        aria-label={`${t('common.delete')} ${activeNote.title}`}
                        onClick={() => onRequestDelete(activeNote.id)}
                        className="p-2 rounded-ae-md bg-tonal-surface hover:bg-status-danger-bg text-chrome-muted hover:text-status-danger-fg"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    )}
                  </div>
                </div>

                {activeNote.tags && activeNote.tags.length > 0 && (
                  <div className="flex flex-wrap items-center gap-1.5">
                    <Tag className="w-3.5 h-3.5 text-chrome-muted" />
                    {activeNote.tags.map((tag) => (
                      <span
                        key={tag}
                        className="px-2.5 py-0.5 rounded-full bg-tonal-teal-soft text-tonal-on-teal-soft text-micro font-medium"
                      >
                        {tag}
                      </span>
                    ))}
                  </div>
                )}

                <p className="text-body text-chrome whitespace-pre-wrap break-words leading-relaxed select-text min-h-[120px]">
                  {activeNote.notes || '—'}
                </p>
              </div>
            ) : null}
          </div>
        </div>
      )}
    </div>
  );
};
