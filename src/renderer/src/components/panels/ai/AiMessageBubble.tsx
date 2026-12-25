import React from 'react';
import { Check, Copy, RotateCcw } from 'lucide-react';
import { SafeMarkdownPreview } from '../SafeMarkdownPreview';
import type { PanelChatMessage } from './aiChatUtils';

interface AiMessageBubbleProps {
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
        className={`group rounded-ae-lg px-3.5 py-2.5 text-caption leading-relaxed break-words ${
          isUser
            ? 'bg-tonal-indigo text-tonal-on-indigo ms-6 whitespace-pre-wrap shadow-ae-rest'
            : 'bg-tonal-tile text-chrome me-2 space-y-2 shadow-ae-rest'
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
                  className="inline-block w-1.5 h-3.5 rounded-ae-xs bg-tonal-teal aether-streaming-cursor"
                />
              </div>
            ) : (
              <div className="flex items-center justify-end gap-1 pt-1.5 border-t border-[var(--aether-border)]">
                <button
                  type="button"
                  aria-label={copyLabel}
                  title={copyLabel}
                  onClick={() => onCopy(index, message.content)}
                  className="inline-flex items-center gap-1 min-h-6 px-2 py-0.5 rounded-ae-sm text-micro text-chrome-muted hover:text-chrome hover:bg-tonal-surface transition-colors"
                >
                  {isCopied ? (
                    <Check className="w-3 h-3 text-tonal-teal" />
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
                    className="inline-flex items-center gap-1 min-h-6 px-2 py-0.5 rounded-ae-sm text-micro text-chrome-muted hover:text-chrome hover:bg-tonal-surface disabled:opacity-40 transition-colors"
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
