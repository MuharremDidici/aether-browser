import React, { useState } from 'react';
import { Loader2, Pencil, Plus, Trash2, X } from 'lucide-react';
import type { MemoryFact } from '@shared/types';
import { Checkbox } from '../../Checkbox';
import { parseMemoryTagsInput } from './aiChatUtils';

interface AiMemoryDrawerProps {
  memories: MemoryFact[];
  loadingMemories: boolean;
  savingMemory?: boolean;
  includeMemory?: boolean;
  isPrivateMode?: boolean;
  onChangeIncludeMemory?: (checked: boolean) => void;
  onClose: () => void;
  onSaveMemory?: (fact: {
    id?: string;
    key: string;
    value: string;
    tags?: string[];
  }) => Promise<boolean>;
  onDeleteMemory: (id: string) => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
  tl?: (key: string, fallback: string) => string;
}

export const AiMemoryDrawer: React.FC<AiMemoryDrawerProps> = React.memo(
  ({
    memories,
    loadingMemories,
    savingMemory = false,
    includeMemory = true,
    isPrivateMode = false,
    onChangeIncludeMemory,
    onClose,
    onSaveMemory,
    onDeleteMemory,
    t,
    tl,
  }) => {
    const [formMode, setFormMode] = useState<'closed' | 'add' | 'edit'>('closed');
    const [editingId, setEditingId] = useState<string | undefined>(undefined);
    const [draftKey, setDraftKey] = useState('');
    const [draftValue, setDraftValue] = useState('');
    const [draftTags, setDraftTags] = useState('');
    const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);

    const label = (key: string, fallback: string) => {
      if (tl) return tl(key, fallback);
      const val = t(key);
      return val === key ? fallback : val;
    };

    const resetForm = () => {
      setFormMode('closed');
      setEditingId(undefined);
      setDraftKey('');
      setDraftValue('');
      setDraftTags('');
    };

    const openAddForm = () => {
      setFormMode('add');
      setEditingId(undefined);
      setDraftKey('');
      setDraftValue('');
      setDraftTags('');
    };

    const openEditForm = (fact: MemoryFact) => {
      setFormMode('edit');
      setEditingId(fact.id);
      setDraftKey(fact.key);
      setDraftValue(fact.value);
      setDraftTags((fact.tags ?? []).join(', '));
    };

    const canSubmit = Boolean(draftKey.trim() && draftValue.trim() && !savingMemory);

    const handleSubmit = async (e?: React.FormEvent) => {
      e?.preventDefault();
      if (!canSubmit || !onSaveMemory) return;
      const ok = await onSaveMemory({
        ...(formMode === 'edit' && editingId ? { id: editingId } : {}),
        key: draftKey.trim(),
        value: draftValue.trim(),
        tags: parseMemoryTagsInput(draftTags),
      });
      if (ok) resetForm();
    };

    return (
      <div
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.stopPropagation();
            if (confirmDeleteId) {
              setConfirmDeleteId(null);
            } else {
              onClose();
            }
          }
        }}
        className="rounded-ae-lg bg-tonal-tile shadow-ae-rest p-2.5 space-y-2 text-caption"
      >
        <div className="flex items-center justify-between gap-2">
          <span className="text-caption font-semibold text-chrome truncate">
            {t('pilot.memoryTitle')}
          </span>
          <div className="flex items-center gap-1 shrink-0">
            {onSaveMemory && formMode !== 'add' && (
              <button
                type="button"
                onClick={openAddForm}
                aria-label={t('pilot.memoryAdd')}
                title={t('pilot.memoryAdd')}
                className="inline-flex items-center gap-0.5 min-h-6 px-1.5 py-0.5 rounded-ae-sm bg-tonal-teal-soft text-tonal-on-teal-soft hover:opacity-90 text-micro font-semibold transition-opacity"
              >
                <Plus className="w-3 h-3" />
                <span>{t('common.add')}</span>
              </button>
            )}
            <button
              type="button"
              aria-label={t('common.close')}
              onClick={onClose}
              className="min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-tonal-surface text-chrome-muted"
            >
              <X className="w-3 h-3" />
            </button>
          </div>
        </div>

        {!isPrivateMode && onChangeIncludeMemory && (
          <div className="px-2 py-1.5 rounded-ae-sm bg-tonal-surface">
            <Checkbox
              checked={includeMemory}
              onChange={onChangeIncludeMemory}
              label={
                <span className="text-caption text-chrome-secondary">
                  {label('pilot.memoryIncludeToggle', 'Inject saved memory into prompts')}
                </span>
              }
            />
          </div>
        )}

        {formMode !== 'closed' && onSaveMemory && (
          <form
            onSubmit={(e) => void handleSubmit(e)}
            onKeyDown={(e) => {
              if (e.key === 'Escape') {
                e.stopPropagation();
                resetForm();
              }
            }}
            className="p-2 rounded-ae-md bg-tonal-surface border border-chrome space-y-1.5"
          >
            <input
              type="text"
              value={draftKey}
              maxLength={80}
              onChange={(e) => setDraftKey(e.target.value)}
              placeholder={t('pilot.memoryKey')}
              aria-label={t('pilot.memoryKey')}
              className="w-full px-2 py-1 rounded-ae-sm bg-tonal-tile border border-transparent focus:border-accent text-caption text-chrome placeholder:text-chrome-muted focus-visible:outline-none"
            />
            <textarea
              rows={2}
              value={draftValue}
              maxLength={500}
              onChange={(e) => setDraftValue(e.target.value)}
              placeholder={t('pilot.memoryValue')}
              aria-label={t('pilot.memoryValue')}
              className="w-full resize-none px-2 py-1 rounded-ae-sm bg-tonal-tile border border-transparent focus:border-accent text-caption text-chrome placeholder:text-chrome-muted focus-visible:outline-none"
            />
            <input
              type="text"
              value={draftTags}
              maxLength={160}
              onChange={(e) => setDraftTags(e.target.value)}
              placeholder={label('pilot.memoryTagsPlaceholder', 'Tags (comma-separated)')}
              aria-label={label('pilot.memoryTags', 'Memory tags')}
              className="w-full px-2 py-1 rounded-ae-sm bg-tonal-tile border border-transparent focus:border-accent text-caption text-chrome placeholder:text-chrome-muted focus-visible:outline-none"
            />
            <div className="flex items-center justify-end gap-1 pt-0.5">
              <button
                type="button"
                onClick={resetForm}
                className="min-h-6 px-2 py-0.5 rounded-ae-sm bg-tonal-tile hover:bg-tonal-surface-high text-chrome text-caption font-medium"
              >
                {t('common.cancel')}
              </button>
              <button
                type="submit"
                disabled={!canSubmit}
                className="inline-flex items-center gap-1 min-h-6 px-2 py-0.5 rounded-ae-sm bg-tonal-indigo text-tonal-on-indigo text-caption font-semibold disabled:opacity-45"
              >
                {savingMemory && <Loader2 className="w-3 h-3 animate-spin motion-reduce:animate-none" />}
                <span>{t('common.save')}</span>
              </button>
            </div>
          </form>
        )}

        {loadingMemories ? (
          <div className="py-2 flex items-center justify-center text-chrome-muted">
            <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
          </div>
        ) : memories.length === 0 ? (
          <p className="text-caption text-chrome-muted py-1">{t('pilot.memoryEmpty')}</p>
        ) : (
          <div className="max-h-36 overflow-y-auto space-y-1">
            {memories.map((fact) => (
              <div
                key={fact.id}
                className="flex items-start justify-between gap-2 px-2 py-1.5 rounded-ae-md bg-tonal-surface"
              >
                <div className="min-w-0 flex-1 space-y-0.5">
                  <div>
                    <span className="font-mono font-semibold text-chrome">{fact.key}: </span>
                    <span className="text-chrome-secondary break-words">{fact.value}</span>
                  </div>
                  {fact.tags && fact.tags.length > 0 && (
                    <div className="flex flex-wrap gap-1">
                      {fact.tags.map((tag) => (
                        <span
                          key={tag}
                          className="px-1.5 py-0.5 rounded-ae-xs bg-tonal-tile text-micro font-mono text-chrome-muted"
                        >
                          #{tag}
                        </span>
                      ))}
                    </div>
                  )}
                </div>
                <div className="flex items-center gap-0.5 shrink-0">
                  {onSaveMemory && (
                    <button
                      type="button"
                      aria-label={`${t('common.edit')}: ${fact.key}`}
                      title={t('common.edit')}
                      onClick={() => openEditForm(fact)}
                      className="min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-tonal-surface-high text-chrome-muted hover:text-chrome shrink-0"
                    >
                      <Pencil className="w-3 h-3" />
                    </button>
                  )}
                  {confirmDeleteId === fact.id ? (
                    <div className="flex items-center gap-1 shrink-0">
                      <span className="text-caption text-status-danger-fg font-medium">
                        {label('pilot.memoryDeleteConfirm', 'Delete?')}
                      </span>
                      <button
                        type="button"
                        onClick={() => {
                          setConfirmDeleteId(null);
                          if (formMode === 'edit' && editingId === fact.id) resetForm();
                          onDeleteMemory(fact.id);
                        }}
                        className="aether-btn-danger min-h-6 inline-flex items-center justify-center py-0.5 px-1.5 text-caption"
                      >
                        {t('common.delete')}
                      </button>
                      <button
                        type="button"
                        onClick={() => setConfirmDeleteId(null)}
                        className="min-h-6 px-1.5 py-0.5 rounded-ae-sm bg-tonal-tile text-chrome text-caption"
                      >
                        {t('common.cancel')}
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      aria-label={`${t('pilot.memoryDelete')}: ${fact.key}`}
                      title={t('pilot.memoryDelete')}
                      onClick={() => setConfirmDeleteId(fact.id)}
                      className="min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-status-danger-bg text-chrome-muted hover:text-status-danger-fg shrink-0"
                    >
                      <Trash2 className="w-3 h-3" />
                    </button>
                  )}
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    );
  }
);
AiMemoryDrawer.displayName = 'AiMemoryDrawer';
