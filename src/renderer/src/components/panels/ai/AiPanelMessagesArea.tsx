import React from 'react';
import { Bot, Loader2, Square } from 'lucide-react';
import type { PanelChatMessage } from './aiChatUtils';
import { AiMessageBubble } from './AiMessageBubble';
import { EmptyState } from '../../ui/EmptyState';

interface AiStarterChip {
  label: string;
  onClick: () => void;
  disabled: boolean;
}

interface AiPanelMessagesAreaProps {
  messagesContainerRef: React.RefObject<HTMLDivElement | null>;
  bottomRef: React.RefObject<HTMLDivElement | null>;
  messages: PanelChatMessage[];
  starterChips: AiStarterChip[];
  loading: boolean;
  configIncomplete: boolean;
  model: string;
  copiedIdx: number | null;
  copyCodeLabel: string;
  copiedCodeLabel: string;
  copyLabel: string;
  copiedLabel: string;
  commonCopyLabel: string;
  regenerateLabel: string;
  onScroll: () => void;
  onOpenLink: (url: string) => void;
  onCopy: (idx: number, content: string) => void;
  onRegenerate: (assistantIdx: number) => void;
  onStop: () => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export const AiPanelMessagesArea: React.FC<AiPanelMessagesAreaProps> = ({
  messagesContainerRef,
  bottomRef,
  messages,
  starterChips,
  loading,
  configIncomplete,
  model,
  copiedIdx,
  copyCodeLabel,
  copiedCodeLabel,
  copyLabel,
  copiedLabel,
  commonCopyLabel,
  regenerateLabel,
  onScroll,
  onOpenLink,
  onCopy,
  onRegenerate,
  onStop,
  t,
}) => (
  <div
    ref={messagesContainerRef}
    onScroll={onScroll}
    className="flex-1 overflow-y-auto p-3 space-y-2.5 select-text"
  >
    {messages.length === 0 ? (
      <EmptyState
        compact
        icon={<Bot className="w-5 h-5 text-tonal-on-teal-soft" />}
        title={t('ai.title')}
        description={t('ai.placeholder')}
        action={
          <div className="flex flex-wrap justify-center gap-1.5">
            {starterChips.map((chip) => (
              <button
                key={chip.label}
                type="button"
                disabled={chip.disabled || loading}
                onClick={chip.onClick}
                className="px-2.5 py-1.5 rounded-ae-md bg-tonal-tile hover:bg-tonal-surface text-caption font-medium text-chrome-secondary hover:text-tonal-indigo shadow-ae-rest transition-colors disabled:opacity-40"
              >
                {chip.label}
              </button>
            ))}
          </div>
        }
      />
    ) : (
      messages.map((m, idx) => (
        <AiMessageBubble
          key={m.requestId ? `${m.requestId}-${idx}` : `${m.timestamp ?? idx}-${idx}`}
          message={m}
          index={idx}
          isCopied={copiedIdx === idx}
          isLastAssistant={m.role !== 'user' && idx === messages.length - 1}
          actionDisabled={loading || configIncomplete}
          copyCodeLabel={copyCodeLabel}
          copiedCodeLabel={copiedCodeLabel}
          copyLabel={copyLabel}
          copiedLabel={copiedLabel}
          commonCopyLabel={commonCopyLabel}
          regenerateLabel={regenerateLabel}
          onOpenLink={onOpenLink}
          onCopy={onCopy}
          onRegenerate={onRegenerate}
        />
      ))
    )}
    {loading && (
      <div className="flex items-center justify-between gap-2 px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-caption text-chrome-muted me-2">
        <span className="flex items-center gap-2 min-w-0">
          <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none text-tonal-teal shrink-0" />
          <span className="truncate font-mono text-micro">{model}...</span>
        </span>
        <button
          type="button"
          onClick={onStop}
          aria-label={t('ai.stop')}
          className="inline-flex items-center gap-1 py-1 px-2 rounded-ae-sm bg-tonal-surface hover:bg-tonal-surface-high text-chrome text-caption font-medium shrink-0"
        >
          <Square className="w-3 h-3 fill-current" />
          {t('ai.stop')}
        </button>
      </div>
    )}
    <div ref={bottomRef} />
  </div>
);
