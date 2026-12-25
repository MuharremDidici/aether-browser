import React from 'react';
import { Check, Copy, Loader2, PenLine, X } from 'lucide-react';
import type { AiRewriteMode } from './aiChatUtils';

interface AiRewriteBarState {
  text: string;
  tabId?: string;
  mode: AiRewriteMode;
  result: string;
  loading: boolean;
  error: string | null;
  copied: boolean;
}

interface AiRewriteBarProps {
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
    className="rounded-ae-lg bg-tonal-tile border border-[var(--aether-border)] shadow-ae-rest p-2.5 space-y-2 text-micro"
  >
    <div className="flex items-center justify-between gap-2">
      <span className="inline-flex items-center gap-1.5 font-semibold text-chrome truncate">
        <PenLine className="w-3 h-3 text-tonal-indigo shrink-0" />
        <span>{titleLabel}</span>
      </span>
      <button
        type="button"
        aria-label={dismissLabel}
        onClick={onDismiss}
        className="min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-tonal-surface text-chrome-muted hover:text-chrome shrink-0"
      >
        <X className="w-3 h-3" />
      </button>
    </div>
    <p className="px-2 py-1 rounded-ae-sm bg-tonal-surface text-chrome-secondary line-clamp-2 break-words">
      {state.text}
    </p>
    <div className="flex flex-wrap gap-1">
      {modes.map((item) => (
        <button
          key={item.id}
          type="button"
          disabled={state.loading || configIncomplete}
          onClick={() => onRunMode(item.id)}
          className={`min-h-6 px-2 py-0.5 rounded-ae-sm text-micro font-medium transition-colors disabled:opacity-45 ${
            state.mode === item.id && (state.loading || state.result)
              ? 'bg-tonal-indigo text-tonal-on-indigo'
              : 'bg-tonal-surface hover:bg-tonal-surface-high text-chrome'
          }`}
        >
          {item.label}
        </button>
      ))}
    </div>
    {state.loading && (
      <div className="flex items-center gap-1.5 text-chrome-muted">
        <Loader2 className="w-3 h-3 animate-spin motion-reduce:animate-none text-tonal-teal" />
        <span>{rewritingLabel}</span>
      </div>
    )}
    {state.error && (
      <p className="text-status-danger-fg break-words">{state.error}</p>
    )}
    {state.result && (
      <div className="space-y-1.5 pt-1 border-t border-[var(--aether-border)]">
        <p className="px-2 py-1.5 rounded-ae-sm bg-tonal-surface text-chrome whitespace-pre-wrap break-words max-h-28 overflow-y-auto select-text">
          {state.result}
        </p>
        <div className="flex items-center justify-end gap-1">
          <button
            type="button"
            onClick={onCopy}
            className="inline-flex items-center gap-1 min-h-6 px-2 py-0.5 rounded-ae-sm bg-tonal-teal-soft text-tonal-on-teal-soft text-micro font-semibold hover:opacity-90"
          >
            {state.copied ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
            <span>{state.copied ? copiedLabel : copyLabel}</span>
          </button>
        </div>
      </div>
    )}
  </div>
);
