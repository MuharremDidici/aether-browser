import React from 'react';
import { Check, Copy, RotateCcw } from 'lucide-react';
import { SafeMarkdownPreview } from '../SafeMarkdownPreview';
import type { PanelChatMessage } from './aiChatUtils';

export interface AiMessageBubbleProps {
  message: PanelChatMessage;
  index: number;
  isCopied: boolean;
  isLastAssistant: boolean;
  actionDisabled: boolean;
  copyCodeLabel: string;
  copiedCodeLabel: string;
  copyLabel: string;
  copiedLabel: string;
  commonCopyLabel: string;
  regenerateLabel: string;
  onOpenLink: (url: string) => void;
  onCopy: (idx: number, content: string) => void;
  onRegenerate: (idx: number) => void;
}

export const AiMessageBubble: React.FC<AiMessageBubbleProps> = React.memo(
  ({
    message,
    index,
    isCopied,
    isLastAssistant,
    actionDisabled,
    copyCodeLabel,
    copiedCodeLabel,
    copyLabel,
    copiedLabel,
    commonCopyLabel,
    regenerateLabel,
    onOpenLink,
    onCopy,
    onRegenerate,
  }) => {
    const isUser = message.role === 'user';
    if (!isUser && message.isStreaming && !message.content) {
      return null;
    }

    return (
      <div
        className={`group rounded-r-lg px-3.5 py-2.5 text-[12px] leading-relaxed break-words ${
          isUser
            ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] ml-6 whitespace-pre-wrap shadow-[var(--aether-shadow-rest)]'
            : 'bg-tonal-tile text-chrome mr-2 space-y-2 shadow-[var(--aether-shadow-rest)]'
        }`}
      >
        {isUser ? (
          message.content
        ) : (
          <>
            <SafeMarkdownPreview
              content={message.content}
              copyLabel={copyCodeLabel}
              copiedLabel={copiedCodeLabel}
              onOpenLink={onOpenLink}
            />
            {message.isStreaming ? (
              <div className="flex items-center justify-between gap-2 pt-1">
                <span
                  aria-hidden="true"
                  className="inline-block w-1.5 h-3.5 rounded-sm bg-[var(--aether-tonal-teal)] animate-pulse motion-reduce:animate-none"
                />
              </div>
            ) : (
              <div className="flex items-center justify-end gap-1 pt-1.5 border-t border-[var(--aether-border)]">
                <button
                  type="button"
                  aria-label={copyLabel}
                  title={copyLabel}
                  onClick={() => onCopy(index, message.content)}
                  className="inline-flex items-center gap-1 px-2 py-0.5 rounded-[8px] text-[11px] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors"
                >
                  {isCopied ? (
                    <Check className="w-3 h-3 text-[var(--aether-tonal-teal)]" />
                  ) : (
                    <Copy className="w-3 h-3" />
                  )}
                  <span>{isCopied ? copiedLabel : commonCopyLabel}</span>
                </button>
                {isLastAssistant && (
                  <button
                    type="button"
                    disabled={actionDisabled}
                    aria-label={regenerateLabel}
                    title={regenerateLabel}
                    onClick={() => onRegenerate(index)}
                    className="inline-flex items-center gap-1 px-2 py-0.5 rounded-[8px] text-[11px] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] disabled:opacity-40 transition-colors"
                  >
                    <RotateCcw className="w-3 h-3" />
                    <span>{regenerateLabel}</span>
                  </button>
                )}
              </div>
            )}
          </>
        )}
      </div>
    );
  }
);
AiMessageBubble.displayName = 'AiMessageBubble';
