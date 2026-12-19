import React from 'react';
import { Loader2, Trash2, X } from 'lucide-react';
import type { MemoryFact } from '@shared/types';

export interface AiMemoryDrawerProps {
  memories: MemoryFact[];
  loadingMemories: boolean;
  onClose: () => void;
  onDeleteMemory: (id: string) => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export const AiMemoryDrawer: React.FC<AiMemoryDrawerProps> = React.memo(
  ({ memories, loadingMemories, onClose, onDeleteMemory, t }) => {
    return (
      <div className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] p-2.5 space-y-1.5 text-[11px]">
        <div className="flex items-center justify-between gap-2">
          <span className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
            {t('pilot.memoryTitle')}
          </span>
          <button
            type="button"
            aria-label={t('common.close')}
            onClick={onClose}
            className="p-0.5 rounded hover:bg-[var(--aether-tonal-surface)] text-chrome-muted"
          >
            <X className="w-3 h-3" />
          </button>
        </div>
        {loadingMemories ? (
          <div className="py-2 flex items-center justify-center text-chrome-muted">
            <Loader2 className="w-3.5 h-3.5 animate-spin" />
          </div>
        ) : memories.length === 0 ? (
          <p className="text-[11px] text-chrome-muted py-1">{t('pilot.memoryEmpty')}</p>
        ) : (
          <div className="max-h-32 overflow-y-auto space-y-1">
            {memories.map((fact) => (
              <div
                key={fact.id}
                className="flex items-center justify-between gap-2 px-2 py-1 rounded-[8px] bg-[var(--aether-tonal-surface)]"
              >
                <div className="min-w-0 flex-1">
                  <span className="font-mono font-semibold text-chrome">{fact.key}: </span>
                  <span className="text-chrome-secondary break-words">{fact.value}</span>
                </div>
                <button
                  type="button"
                  aria-label={`${t('pilot.memoryDelete')}: ${fact.key}`}
                  title={t('pilot.memoryDelete')}
                  onClick={() => onDeleteMemory(fact.id)}
                  className="p-1 rounded hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)] shrink-0"
                >
                  <Trash2 className="w-3 h-3" />
                </button>
              </div>
            ))}
          </div>
        )}
      </div>
    );
  }
);
AiMemoryDrawer.displayName = 'AiMemoryDrawer';
