import React, { useState } from 'react';
import { Loader2, Pencil, Plus, Trash2, X } from 'lucide-react';
import type { MemoryFact } from '@shared/types';
import { Checkbox } from '../../Checkbox';
import { parseMemoryTagsInput } from './aiChatUtils';

export interface AiMemoryDrawerProps {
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
      <div className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] p-2.5 space-y-2 text-[11px]">
        <div className="flex items-center justify-between gap-2">
          <span className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)] truncate">
            {t('pilot.memoryTitle')}
          </span>
          <div className="flex items-center gap-1 shrink-0">
            {onSaveMemory && formMode !== 'add' && (
              <button
                type="button"
                onClick={openAddForm}
                aria-label={t('pilot.memoryAdd')}
                title={t('pilot.memoryAdd')}
                className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded-[8px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] hover:opacity-90 text-[11px] font-semibold transition-opacity"
              >
                <Plus className="w-3 h-3" />
                <span>{t('common.add')}</span>
              </button>
            )}
            <button
              type="button"
              aria-label={t('common.close')}
              onClick={onClose}
              className="p-0.5 rounded hover:bg-[var(--aether-tonal-surface)] text-chrome-muted"
            >
              <X className="w-3 h-3" />
            </button>
          </div>
        </div>

        {!isPrivateMode && onChangeIncludeMemory && (
          <div className="px-2 py-1.5 rounded-[8px] bg-[var(--aether-tonal-surface)]">
            <Checkbox
              checked={includeMemory}
              onChange={onChangeIncludeMemory}
              label={
                <span className="text-[11px] text-chrome-secondary">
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
            className="p-2 rounded-[8px] bg-[var(--aether-tonal-surface)] border border-[var(--aether-border)] space-y-1.5"
          >
            <input
              type="text"
              value={draftKey}
              maxLength={80}
              onChange={(e) => setDraftKey(e.target.value)}
              placeholder={t('pilot.memoryKey')}
              aria-label={t('pilot.memoryKey')}
              className="w-full px-2 py-1 rounded-[6px] bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] text-[11px] text-chrome placeholder:text-chrome-muted focus-visible:outline-none"
            />
            <textarea
              rows={2}
              value={draftValue}
              maxLength={500}
              onChange={(e) => setDraftValue(e.target.value)}
              placeholder={t('pilot.memoryValue')}
              aria-label={t('pilot.memoryValue')}
              className="w-full resize-none px-2 py-1 rounded-[6px] bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] text-[11px] text-chrome placeholder:text-chrome-muted focus-visible:outline-none"
            />
            <input
              type="text"
              value={draftTags}
              maxLength={160}
              onChange={(e) => setDraftTags(e.target.value)}
              placeholder={label('pilot.memoryTagsPlaceholder', 'Tags (comma-separated)')}
              aria-label={label('pilot.memoryTags', 'Memory tags')}
              className="w-full px-2 py-1 rounded-[6px] bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] text-[11px] text-chrome placeholder:text-chrome-muted focus-visible:outline-none"
            />
            <div className="flex items-center justify-end gap-1 pt-0.5">
              <button
                type="button"
                onClick={resetForm}
                className="px-2 py-0.5 rounded-[6px] bg-tonal-tile hover:bg-[var(--aether-tonal-surface-high)] text-chrome text-[11px] font-medium"
              >
                {t('common.cancel')}
              </button>
              <button
                type="submit"
                disabled={!canSubmit}
                className="inline-flex items-center gap-1 px-2 py-0.5 rounded-[6px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11px] font-semibold disabled:opacity-45"
              >
                {savingMemory && <Loader2 className="w-3 h-3 animate-spin" />}
                <span>{t('common.save')}</span>
              </button>
            </div>
          </form>
        )}

        {loadingMemories ? (
          <div className="py-2 flex items-center justify-center text-chrome-muted">
            <Loader2 className="w-3.5 h-3.5 animate-spin" />
          </div>
        ) : memories.length === 0 ? (
          <p className="text-[11px] text-chrome-muted py-1">{t('pilot.memoryEmpty')}</p>
        ) : (
          <div className="max-h-36 overflow-y-auto space-y-1">
            {memories.map((fact) => (
              <div
                key={fact.id}
                className="flex items-start justify-between gap-2 px-2 py-1.5 rounded-[8px] bg-[var(--aether-tonal-surface)]"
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
                          className="px-1.5 py-0.5 rounded-full bg-tonal-tile text-[11px] font-mono text-chrome-muted"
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
                      className="p-1 rounded hover:bg-[var(--aether-tonal-surface-high)] text-chrome-muted hover:text-chrome shrink-0"
                    >
                      <Pencil className="w-3 h-3" />
                    </button>
                  )}
                  <button
                    type="button"
                    aria-label={`${t('pilot.memoryDelete')}: ${fact.key}`}
                    title={t('pilot.memoryDelete')}
                    onClick={() => {
                      if (formMode === 'edit' && editingId === fact.id) resetForm();
                      onDeleteMemory(fact.id);
                    }}
                    className="p-1 rounded hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)] shrink-0"
                  >
                    <Trash2 className="w-3 h-3" />
                  </button>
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
