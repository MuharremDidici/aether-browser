import React from 'react';
import { Check, Copy, Loader2, PenLine, X } from 'lucide-react';
import type { AiRewriteMode } from './aiChatUtils';

export interface AiRewriteBarState {
  text: string;
  tabId?: string;
  mode: AiRewriteMode;
  result: string;
  loading: boolean;
  error: string | null;
  copied: boolean;
}

export interface AiRewriteBarProps {
  state: AiRewriteBarState;
  modes: ReadonlyArray<{ id: AiRewriteMode; label: string }>;
  configIncomplete: boolean;
  titleLabel: string;
  dismissLabel: string;
  rewritingLabel: string;
  copiedLabel: string;
  copyLabel: string;
  onDismiss: () => void;
  onRunMode: (mode: AiRewriteMode) => void;
  onCopy: () => void;
}

export const AiRewriteBar: React.FC<AiRewriteBarProps> = ({
  state,
  modes,
  configIncomplete,
  titleLabel,
  dismissLabel,
  rewritingLabel,
  copiedLabel,
  copyLabel,
  onDismiss,
  onRunMode,
  onCopy,
}) => (
  <div
    data-testid="ai-rewrite-bar"
    className="rounded-r-lg bg-tonal-tile border border-[var(--aether-border)] shadow-[var(--aether-shadow-rest)] p-2.5 space-y-2 text-[11px]"
  >
    <div className="flex items-center justify-between gap-2">
      <span className="inline-flex items-center gap-1.5 font-semibold text-chrome truncate">
        <PenLine className="w-3 h-3 text-[var(--aether-tonal-indigo)] shrink-0" />
        <span>{titleLabel}</span>
      </span>
      <button
        type="button"
        aria-label={dismissLabel}
        onClick={onDismiss}
        className="p-0.5 rounded hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome shrink-0"
      >
        <X className="w-3 h-3" />
      </button>
    </div>
    <p className="px-2 py-1 rounded-[6px] bg-[var(--aether-tonal-surface)] text-chrome-secondary line-clamp-2 break-words">
      {state.text}
    </p>
    <div className="flex flex-wrap gap-1">
      {modes.map((item) => (
        <button
          key={item.id}
          type="button"
          disabled={state.loading || configIncomplete}
          onClick={() => onRunMode(item.id)}
          className={`px-2 py-0.5 rounded-full text-[11px] font-medium transition-colors disabled:opacity-45 ${
            state.mode === item.id && (state.loading || state.result)
              ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
              : 'bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-chrome'
          }`}
        >
          {item.label}
        </button>
      ))}
    </div>
    {state.loading && (
      <div className="flex items-center gap-1.5 text-chrome-muted">
        <Loader2 className="w-3 h-3 animate-spin text-[var(--aether-tonal-teal)]" />
        <span>{rewritingLabel}</span>
      </div>
    )}
    {state.error && (
      <p className="text-[var(--aether-danger-fg)] break-words">{state.error}</p>
    )}
    {state.result && (
      <div className="space-y-1.5 pt-1 border-t border-[var(--aether-border)]">
        <p className="px-2 py-1.5 rounded-[6px] bg-[var(--aether-tonal-surface)] text-chrome whitespace-pre-wrap break-words max-h-28 overflow-y-auto select-text">
          {state.result}
        </p>
        <div className="flex items-center justify-end gap-1">
          <button
            type="button"
            onClick={onCopy}
            className="inline-flex items-center gap-1 px-2 py-0.5 rounded-[6px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-semibold hover:opacity-90"
          >
            {state.copied ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
            <span>{state.copied ? copiedLabel : copyLabel}</span>
          </button>
        </div>
      </div>
    )}
  </div>
);
