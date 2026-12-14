import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  AlertCircle,
  Bot,
  Check,
  Copy,
  FileText,
  Loader2,
  RotateCcw,
  Send,
  Settings,
  Sparkles,
  Square,
  Trash2,
  X,
} from 'lucide-react';
import type { AiChatMessage } from '@shared/types';
import {
  useApi,
  useSettingsCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { getHostname, isInternalUrl, isSafeNavigationUrl } from '../../utils/format';
import { Checkbox } from '../Checkbox';
import { SafeMarkdownPreview } from './SafeMarkdownPreview';

const AI_CHAT_STORAGE_KEY = 'aether.ai.chatHistory';
const AI_PENDING_PROMPT_KEY = 'aether.ai.pendingPrompt';

let privatePendingPrompt = '';

export function setPrivatePendingAiPrompt(prompt: string): void {
  privatePendingPrompt = prompt.trim();
}

function consumePrivatePendingAiPrompt(): string {
  const val = privatePendingPrompt;
  privatePendingPrompt = '';
  return val;
}

interface PanelChatMessage extends AiChatMessage {
  kind?: 'chat' | 'summarize';
  summarizeTabId?: string;
  summarizeLang?: string;
}

function normalizeChatHistoryForApi(history: PanelChatMessage[]): AiChatMessage[] {
  const out: AiChatMessage[] = [];
  for (const msg of history) {
    const clean: AiChatMessage = {
      role: msg.role,
      content: msg.content,
      ...(msg.timestamp !== undefined ? { timestamp: msg.timestamp } : {}),
    };
    const prev = out[out.length - 1];
    if (prev && prev.role === 'user' && clean.role === 'user') {
      out[out.length - 1] = {
        ...clean,
        content: `${prev.content}\n\n${clean.content}`,
      };
    } else {
      out.push(clean);
    }
  }
  return out;
}

function loadSavedMessages(): PanelChatMessage[] {
  try {
    const raw = sessionStorage.getItem(AI_CHAT_STORAGE_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter((item): item is PanelChatMessage => {
        if (!item || typeof item !== 'object') return false;
        const candidate = item as Record<string, unknown>;
        if (candidate.role !== 'user' && candidate.role !== 'assistant') return false;
        if (typeof candidate.content !== 'string') return false;
        if (
          candidate.timestamp !== undefined &&
          (typeof candidate.timestamp !== 'number' || !Number.isFinite(candidate.timestamp))
        ) {
          return false;
        }
        return true;
      })
      .slice(-50);
  } catch {
    return [];
  }
}

export const AiAssistantPanel: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { activeTab, activeTabId, activeWorkspace, openInternalPage } = useTabsCore();
  const { t, lang } = useI18n();

  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const isPrivateModeRef = useRef(isPrivateMode);
  isPrivateModeRef.current = isPrivateMode;
  const prevPrivateModeRef = useRef(isPrivateMode);

  const [messages, setMessages] = useState<PanelChatMessage[]>(() =>
    isPrivateMode ? [] : loadSavedMessages()
  );
  const [input, setInput] = useState('');
  const [includeContext, setIncludeContext] = useState(true);
  const [loading, setLoading] = useState(false);
  const [errorBanner, setErrorBanner] = useState<string | null>(null);
  const [stoppedNotice, setStoppedNotice] = useState(false);
  const [confirmClear, setConfirmClear] = useState(false);
  const [copiedIdx, setCopiedIdx] = useState<number | null>(null);

  const bottomRef = useRef<HTMLDivElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const requestSeqRef = useRef(0);
  const copyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    if (prevPrivateModeRef.current === isPrivateMode) return;
    prevPrivateModeRef.current = isPrivateMode;
    requestSeqRef.current += 1;
    setLoading(false);
    setInput('');
    setErrorBanner(null);
    setStoppedNotice(false);
    setConfirmClear(false);
    setMessages(isPrivateMode ? [] : loadSavedMessages());
  }, [isPrivateMode]);

  useEffect(() => {
    if (isPrivateMode) return;
    try {
      sessionStorage.setItem(AI_CHAT_STORAGE_KEY, JSON.stringify(messages.slice(-50)));
    } catch {
      // ignore storage errors
    }
  }, [messages, isPrivateMode]);

  useEffect(() => {
    bottomRef.current?.scrollIntoView({ behavior: 'smooth' });
  }, [messages, loading]);

  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${Math.min(120, Math.max(44, el.scrollHeight))}px`;
  }, [input]);

  useEffect(() => {
    const consumePendingPrompt = (incoming?: string) => {
      let text = incoming?.trim() ?? '';
      if (isPrivateModeRef.current) {
        if (!text) {
          text = consumePrivatePendingAiPrompt();
        } else {
          consumePrivatePendingAiPrompt();
        }
      } else if (!text) {
        try {
          text = sessionStorage.getItem(AI_PENDING_PROMPT_KEY)?.trim() ?? '';
          if (text) sessionStorage.removeItem(AI_PENDING_PROMPT_KEY);
        } catch {
          // ignore
        }
      } else {
        try {
          sessionStorage.removeItem(AI_PENDING_PROMPT_KEY);
        } catch {
          // ignore
        }
      }
      if (text) {
        setInput(text);
        window.requestAnimationFrame(() => textareaRef.current?.focus());
      }
    };

    consumePendingPrompt();
    const onPrefill = (e: Event) => {
      const detail = (e as CustomEvent<string>).detail;
      consumePendingPrompt(typeof detail === 'string' ? detail : undefined);
    };
    window.addEventListener('aether:ai-prefill', onPrefill);
    return () => {
      window.removeEventListener('aether:ai-prefill', onPrefill);
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  const isWebPage = Boolean(activeTab && !isInternalUrl(activeTab.url));
  const activeHost = isWebPage && activeTab ? getHostname(activeTab.url) : '';
  const provider = settings.aiProvider || 'ollama';
  const model = settings.aiModel || 'llama3.2';
  const hasApiKey = Boolean(settings.aiApiKeyConfigured);
  const needsKey = provider !== 'ollama' && provider !== 'custom' && !hasApiKey;

  const providerLabel =
    provider === 'openai'
      ? t('ai.providerOpenAi')
      : provider === 'anthropic'
        ? t('ai.providerAnthropic')
        : provider === 'custom'
          ? t('doh.custom')
          : t('ai.providerOllama');

  const runChatRequest = useCallback(
    async (historyToSend: PanelChatMessage[]) => {
      const seq = ++requestSeqRef.current;
      setLoading(true);
      setErrorBanner(null);
      setStoppedNotice(false);
      try {
        const res = await api.ai.chat(normalizeChatHistoryForApi(historyToSend), {
          tabId: includeContext && isWebPage ? (activeTabId ?? undefined) : undefined,
          includePageContext: includeContext && isWebPage,
        });
        if (requestSeqRef.current !== seq) return;
        if (!res.ok) {
          const errMsg = res.error || res.message || t('ai.unavailable');
          setErrorBanner(errMsg);
          showToast(errMsg, 'error');
          return;
        }
        setMessages((prev) => [
          ...prev,
          { role: 'assistant', content: res.message, timestamp: Date.now() },
        ]);
      } catch (err) {
        if (requestSeqRef.current !== seq) return;
        const msg = err instanceof Error ? err.message : t('ai.requestFailed');
        setErrorBanner(msg);
        showToast(msg, 'error');
      } finally {
        if (requestSeqRef.current === seq) {
          setLoading(false);
        }
      }
    },
    [api, includeContext, isWebPage, activeTabId, t, showToast]
  );

  const handleSend = async (e?: React.FormEvent, overrideText?: string) => {
    e?.preventDefault();
    const text = (overrideText ?? input).trim();
    if (!text || loading || needsKey) return;

    const userMsg: PanelChatMessage = {
      role: 'user',
      content: text,
      timestamp: Date.now(),
    };
    const nextHistory = [...messages, userMsg];
    setMessages(nextHistory);
    if (!overrideText) setInput('');
    setConfirmClear(false);
    await runChatRequest(nextHistory);
  };

  const runSummarizeRequest = useCallback(
    async (targetTabId: string, targetLang: string) => {
      const seq = ++requestSeqRef.current;
      setLoading(true);
      setErrorBanner(null);
      setStoppedNotice(false);
      try {
        const res = await api.ai.summarizeTab(targetTabId, targetLang);
        if (requestSeqRef.current !== seq) return;
        if (!res.ok) {
          const errMsg = res.error || res.message || t('ai.summarizeFailed');
          setErrorBanner(errMsg);
          showToast(errMsg, 'error');
          return;
        }
        setMessages((prev) => [
          ...prev,
          {
            role: 'assistant',
            content: res.message,
            timestamp: Date.now(),
            kind: 'summarize',
            summarizeTabId: targetTabId,
            summarizeLang: targetLang,
          },
        ]);
      } catch (err) {
        if (requestSeqRef.current !== seq) return;
        const msg = err instanceof Error ? err.message : t('ai.summarizeFailed');
        setErrorBanner(msg);
        showToast(msg, 'error');
      } finally {
        if (requestSeqRef.current === seq) {
          setLoading(false);
        }
      }
    },
    [api, t, showToast]
  );

  const handleSummarize = async () => {
    if (!activeTabId || !isWebPage || loading || needsKey) return;
    const promptMsg: PanelChatMessage = {
      role: 'user',
      content: `${t('ai.summarizePage')}: ${activeTab?.title || activeTab?.url}`,
      timestamp: Date.now(),
      kind: 'summarize',
      summarizeTabId: activeTabId,
      summarizeLang: lang,
    };
    setMessages((prev) => [...prev, promptMsg]);
    setConfirmClear(false);
    await runSummarizeRequest(activeTabId, lang);
  };

  const handleStop = (showNotice = true) => {
    requestSeqRef.current += 1;
    setLoading(false);
    if (showNotice) {
      setStoppedNotice(true);
    }
  };

  const handleRegenerate = async (assistantIdx: number) => {
    if (loading || needsKey) return;
    const assistantMsg = messages[assistantIdx];
    let cutIdx = assistantIdx - 1;
    while (cutIdx >= 0 && messages[cutIdx]?.role !== 'user') {
      cutIdx--;
    }
    if (cutIdx < 0) return;
    const userTrigger = messages[cutIdx];
    const baseHistory = messages.slice(0, cutIdx + 1);
    setMessages(baseHistory);
    const summarizeTabId =
      assistantMsg?.kind === 'summarize'
        ? (assistantMsg.summarizeTabId ?? activeTabId)
        : userTrigger?.kind === 'summarize'
          ? (userTrigger.summarizeTabId ?? activeTabId)
          : undefined;
    const summarizeLang =
      assistantMsg?.summarizeLang ?? userTrigger?.summarizeLang ?? lang;
    if (
      (assistantMsg?.kind === 'summarize' || userTrigger?.kind === 'summarize') &&
      summarizeTabId
    ) {
      await runSummarizeRequest(summarizeTabId, summarizeLang);
      return;
    }
    await runChatRequest(baseHistory);
  };

  const handleCopyMessage = async (idx: number, content: string) => {
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(content);
        setCopiedIdx(idx);
        showToast(t('ai.copied'), 'success');
        if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
        copyTimerRef.current = window.setTimeout(() => {
          copyTimerRef.current = null;
          setCopiedIdx((cur) => (cur === idx ? null : cur));
        }, 1500);
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const starterChips: Array<{ label: string; onClick: () => void; disabled?: boolean }> = [
    ...(isWebPage
      ? [
          {
            label: t('ai.summarizePage'),
            onClick: () => void handleSummarize(),
            disabled: needsKey,
          },
          {
            label: t('ai.starterBullets'),
            onClick: () =>
              void handleSend(
                undefined,
                t('ai.starterBulletsPrompt', {
                  page: activeTab?.title || activeTab?.url || '',
                })
              ),
            disabled: needsKey,
          },
        ]
      : []),
    {
      label: t('ai.starterExplain'),
      onClick: () =>
        void handleSend(
          undefined,
          isWebPage ? t('ai.starterExplainPagePrompt') : t('ai.starterHelpPrompt')
        ),
      disabled: needsKey,
    },
  ];

  return (
    <div className="h-full flex flex-col bg-chrome-bg text-chrome">
      {/* Header */}
      <div className="p-3 border-b border-chrome bg-chrome-surface/60 space-y-2.5 shrink-0">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2 min-w-0">
            <div className="w-7 h-7 rounded-lg bg-[var(--aether-success-bg)] border border-[var(--aether-success-border)] text-[var(--aether-success-fg)] flex items-center justify-center shrink-0">
              <Bot className="w-3.5 h-3.5" />
            </div>
            <span className="text-[13px] font-bold truncate">{t('ai.title')}</span>
          </div>
          <div className="flex items-center gap-1 shrink-0">
            {messages.length > 0 && !confirmClear && (
              <button
                type="button"
                aria-label={t('ai.clear')}
                title={t('ai.clear')}
                onClick={() => setConfirmClear(true)}
                className="btn-ghost w-7 h-7 hover:text-[var(--aether-danger-fg)]"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            )}
            <button
              type="button"
              aria-label={t('settings.title')}
              title={t('settings.title')}
              onClick={() => void openInternalPage('settings?section=ai')}
              className="btn-ghost w-7 h-7"
            >
              <Settings className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        {confirmClear && (
          <div className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[11px]">
            <span className="text-[var(--aether-danger-fg)] font-semibold truncate">
              {t('common.confirm')}
            </span>
            <div className="flex items-center gap-1 shrink-0">
              <button
                type="button"
                onClick={() => {
                  handleStop(false);
                  setMessages([]);
                  setErrorBanner(null);
                  setStoppedNotice(false);
                  setConfirmClear(false);
                }}
                className="aether-btn-danger py-0.5 px-2 text-[11px]"
              >
                {t('ai.clear')}
              </button>
              <button
                type="button"
                onClick={() => setConfirmClear(false)}
                className="aether-btn-secondary py-0.5 px-2 text-[11px]"
              >
                {t('common.cancel')}
              </button>
            </div>
          </div>
        )}

        <div className="flex items-center justify-between gap-2 text-[11px]">
          <span
            title={`${providerLabel} · ${model}`}
            className="aether-badge bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] truncate max-w-[180px]"
          >
            {providerLabel} · {model}
          </span>
          <button
            type="button"
            disabled={!isWebPage || loading || needsKey}
            title={isWebPage ? t('ai.summarizePage') : t('ai.placeholder')}
            onClick={() => void handleSummarize()}
            className="aether-btn-primary py-1 px-2.5 text-[11px] shrink-0"
          >
            <Sparkles className="w-3 h-3" />
            {t('ai.summarizePage')}
          </button>
        </div>

        {needsKey && (
          <button
            type="button"
            onClick={() => void openInternalPage('settings?section=ai')}
            className="w-full text-left px-2.5 py-2 rounded-xl bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[11px] font-medium text-[var(--aether-warning-fg)] hover:opacity-90 transition-opacity"
          >
            {t('ai.apiKey')} → {t('settings.title')}
          </button>
        )}

        {errorBanner && (
          <div className="flex items-start justify-between gap-2 px-2.5 py-2 rounded-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[11px] text-[var(--aether-danger-fg)]">
            <span className="flex items-start gap-1.5 min-w-0">
              <AlertCircle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
              <span className="break-words">{errorBanner}</span>
            </span>
            <button
              type="button"
              aria-label={t('common.dismiss')}
              onClick={() => setErrorBanner(null)}
              className="shrink-0 p-0.5 rounded hover:bg-chrome-hover"
            >
              <X className="w-3 h-3" />
            </button>
          </div>
        )}

        {stoppedNotice && (
          <div className="flex items-start justify-between gap-2 px-2.5 py-2 rounded-xl bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[11px] text-[var(--aether-warning-fg)]">
            <span className="break-words">{t('ai.stoppedClientNotice')}</span>
            <button
              type="button"
              aria-label={t('common.dismiss')}
              onClick={() => setStoppedNotice(false)}
              className="shrink-0 p-0.5 rounded hover:bg-chrome-hover"
            >
              <X className="w-3 h-3" />
            </button>
          </div>
        )}
      </div>

      {/* Messages */}
      <div className="flex-1 overflow-y-auto p-3 space-y-2.5 select-text">
        {messages.length === 0 ? (
          <div className="py-8 px-3 text-center space-y-3">
            <div className="inline-flex items-center justify-center w-11 h-11 rounded-2xl bg-[var(--aether-success-bg)] border border-[var(--aether-success-border)] text-[var(--aether-success-fg)] mx-auto">
              <Bot className="w-5 h-5" />
            </div>
            <div className="space-y-1">
              <div className="text-[13px] font-semibold text-chrome">{t('ai.title')}</div>
              <p className="text-[11.5px] text-chrome-muted leading-relaxed">
                {t('ai.placeholder')}
              </p>
            </div>
            <div className="flex flex-wrap justify-center gap-1.5 pt-1">
              {starterChips.map((chip) => (
                <button
                  key={chip.label}
                  type="button"
                  disabled={chip.disabled || loading}
                  onClick={chip.onClick}
                  className="px-3 py-1.5 rounded-full bg-chrome-surface border border-chrome hover:border-accent hover:text-accent text-[11px] font-medium text-chrome-secondary transition-colors disabled:opacity-40"
                >
                  {chip.label}
                </button>
              ))}
            </div>
          </div>
        ) : (
          messages.map((m, idx) => {
            const isUser = m.role === 'user';
            const isLastAssistant = !isUser && idx === messages.length - 1;
            return (
              <div
                key={`${m.timestamp ?? idx}-${idx}`}
                className={`group rounded-2xl px-3 py-2.5 text-[12px] leading-relaxed break-words ${
                  isUser
                    ? 'bg-accent text-[var(--aether-accent-fg)] ml-6 whitespace-pre-wrap'
                    : 'bg-chrome-surface border border-chrome text-chrome mr-2 space-y-2'
                }`}
              >
                {isUser ? (
                  m.content
                ) : (
                  <>
                    <SafeMarkdownPreview
                      content={m.content}
                      copyLabel={t('markdown.copyCode')}
                      copiedLabel={t('markdown.copied')}
                      onOpenLink={(url) => {
                        if (!isSafeNavigationUrl(url)) return;
                        void api.tabs
                          .create({ url, activate: true })
                          .catch(() => showToast(t('common.actionFailed'), 'error'));
                      }}
                    />
                    <div className="flex items-center justify-end gap-1 pt-1.5 border-t border-chrome">
                      <button
                        type="button"
                        aria-label={t('ai.copy')}
                        title={t('ai.copy')}
                        onClick={() => void handleCopyMessage(idx, m.content)}
                        className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md text-[11px] text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-colors"
                      >
                        {copiedIdx === idx ? (
                          <Check className="w-3 h-3 text-[var(--aether-success-fg)]" />
                        ) : (
                          <Copy className="w-3 h-3" />
                        )}
                        <span>{copiedIdx === idx ? t('ai.copied') : t('common.copy')}</span>
                      </button>
                      {isLastAssistant && (
                        <button
                          type="button"
                          disabled={loading || needsKey}
                          aria-label={t('ai.regenerate')}
                          title={t('ai.regenerate')}
                          onClick={() => void handleRegenerate(idx)}
                          className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md text-[11px] text-chrome-muted hover:text-chrome hover:bg-chrome-hover disabled:opacity-40 transition-colors"
                        >
                          <RotateCcw className="w-3 h-3" />
                          <span>{t('ai.regenerate')}</span>
                        </button>
                      )}
                    </div>
                  </>
                )}
              </div>
            );
          })
        )}

        {loading && (
          <div className="flex items-center justify-between gap-2 px-3 py-2 rounded-xl bg-chrome-surface border border-chrome text-[12px] text-chrome-muted mr-2">
            <span className="flex items-center gap-2 min-w-0">
              <Loader2 className="w-3.5 h-3.5 animate-spin text-accent shrink-0" />
              <span className="truncate font-mono text-[11.5px]">{model}...</span>
            </span>
            <button
              type="button"
              onClick={() => handleStop()}
              aria-label={t('ai.stop')}
              className="aether-btn-secondary py-0.5 px-2 text-[11px] shrink-0"
            >
              <Square className="w-3 h-3 fill-current" />
              {t('ai.stop')}
            </button>
          </div>
        )}
        <div ref={bottomRef} />
      </div>

      {/* Composer */}
      <form
        onSubmit={(e) => void handleSend(e)}
        className="p-3 border-t border-chrome bg-chrome-surface space-y-2 shrink-0"
      >
        {isWebPage && (
          <div className="flex items-center justify-between gap-2">
            <Checkbox
              checked={includeContext}
              onChange={setIncludeContext}
              label={
                <span className="inline-flex items-center gap-1.5 text-[11px] text-chrome-secondary">
                  <FileText className="w-3 h-3 text-accent shrink-0" />
                  <span className="truncate">{t('ai.includeContext')}</span>
                </span>
              }
            />
            {includeContext && activeHost && (
              <span className="aether-badge bg-chrome-bg border border-chrome text-chrome-muted font-mono truncate max-w-[130px] shrink-0">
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
            disabled={needsKey}
            aria-label={t('ai.placeholder')}
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !e.shiftKey) {
                e.preventDefault();
                void handleSend();
              }
            }}
            placeholder={t('ai.placeholder')}
            className="aether-input flex-1 resize-none px-3 py-2 text-[12px] disabled:opacity-50"
          />
          {loading ? (
            <button
              type="button"
              onClick={() => handleStop()}
              aria-label={t('ai.stop')}
              title={t('ai.stop')}
              className="aether-btn-danger p-2.5 shrink-0"
            >
              <Square className="w-4 h-4 fill-current" />
            </button>
          ) : (
            <button
              type="submit"
              disabled={!input.trim() || needsKey}
              aria-label={t('ai.send')}
              title={t('ai.send')}
              className="aether-btn-primary p-2.5 shrink-0"
            >
              <Send className="w-4 h-4" />
            </button>
          )}
        </div>
      </form>
    </div>
  );
};
