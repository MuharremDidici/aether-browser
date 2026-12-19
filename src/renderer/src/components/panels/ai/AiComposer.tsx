import React from 'react';
import { FileText, Send, Square } from 'lucide-react';
import { Checkbox } from '../../Checkbox';

export interface AiComposerProps {
  textareaRef: React.RefObject<HTMLTextAreaElement | null>;
  input: string;
  onChangeInput: (val: string) => void;
  onSubmit: (e?: React.FormEvent) => void;
  onStop: () => void;
  loading: boolean;
  configIncomplete: boolean;
  canUsePageContext: boolean;
  includeContext: boolean;
  onChangeIncludeContext: (checked: boolean) => void;
  activeHost: string;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export const AiComposer: React.FC<AiComposerProps> = React.memo(
  ({
    textareaRef,
    input,
    onChangeInput,
    onSubmit,
    onStop,
    loading,
    configIncomplete,
    canUsePageContext,
    includeContext,
    onChangeIncludeContext,
    activeHost,
    t,
  }) => {
    return (
      <form
        onSubmit={onSubmit}
        className="p-3 border-t border-[var(--aether-border)] bg-[var(--aether-tonal-surface-low)] space-y-2 shrink-0"
      >
        {canUsePageContext && (
          <div className="flex items-center justify-between gap-2">
            <Checkbox
              checked={includeContext}
              onChange={onChangeIncludeContext}
              label={
                <span className="inline-flex items-center gap-1.5 text-[11px] text-chrome-secondary">
                  <FileText className="w-3 h-3 text-[var(--aether-tonal-teal)] shrink-0" />
                  <span className="truncate">{t('ai.includeContext')}</span>
                </span>
              }
            />
            {includeContext && activeHost && (
              <span className="px-2 py-0.5 rounded-full bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-[11px] text-[var(--aether-tonal-teal)] font-mono truncate max-w-[130px] shrink-0">
                {t('ai.contextAttached', { host: activeHost })}
              </span>
            )}
          </div>
        )}
        <div className="flex items-end gap-1.5">
          <textarea
            ref={textareaRef}
            rows={2}
            value={input}
            disabled={configIncomplete}
            aria-label={t('ai.placeholder')}
            onChange={(e) => onChangeInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !e.shiftKey) {
                e.preventDefault();
                onSubmit();
              }
            }}
            placeholder={t('ai.placeholder')}
            className="flex-1 resize-none px-3 py-2 rounded-r-lg bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] text-[12px] text-chrome placeholder:text-chrome-muted focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 shadow-[var(--aether-shadow-rest)] disabled:opacity-50"
          />
          {loading ? (
            <button
              type="button"
              onClick={onStop}
              aria-label={t('ai.stop')}
              title={t('ai.stop')}
              className="aether-btn-danger p-2.5 rounded-r-lg shrink-0"
            >
              <Square className="w-4 h-4 fill-current" />
            </button>
          ) : (
            <button
              type="submit"
              disabled={!input.trim() || configIncomplete}
              aria-label={t('ai.send')}
              title={t('ai.send')}
              className="p-2.5 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 transition-opacity shrink-0 disabled:opacity-45"
            >
              <Send className="w-4 h-4" />
            </button>
          )}
        </div>
      </form>
    );
  }
);
AiComposer.displayName = 'AiComposer';
