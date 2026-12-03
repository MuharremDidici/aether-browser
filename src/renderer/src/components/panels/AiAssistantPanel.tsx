import React, { useEffect, useRef, useState } from 'react';
import {
  Bot,
  FileText,
  Loader2,
  Send,
  Settings,
  Sparkles,
  Trash2,
} from 'lucide-react';
import type { AiChatMessage } from '@shared/types';
import {
  useSettings,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { isInternalUrl } from '../../utils/format';

const AI_CHAT_STORAGE_KEY = 'aether.ai.chatHistory';

function loadSavedMessages(): AiChatMessage[] {
  try {
    const raw = sessionStorage.getItem(AI_CHAT_STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.slice(-50) : [];
  } catch {
    return [];
  }
}

export const AiAssistantPanel: React.FC = () => {
  const { api, settings } = useSettings();
  const { showToast } = useToast();
  const { activeTab, activeTabId, openInternalPage } = useTabsCore();
  const { t, lang } = useI18n();

  const [messages, setMessages] = useState<AiChatMessage[]>(() => loadSavedMessages());
  const [input, setInput] = useState('');
  const [includeContext, setIncludeContext] = useState(true);
  const [loading, setLoading] = useState(false);
  const bottomRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    try {
      sessionStorage.setItem(AI_CHAT_STORAGE_KEY, JSON.stringify(messages.slice(-50)));
    } catch {
      // ignore storage errors
    }
  }, [messages]);

  useEffect(() => {
    bottomRef.current?.scrollIntoView({ behavior: 'smooth' });
  }, [messages, loading]);

  const isWebPage = Boolean(activeTab && !isInternalUrl(activeTab.url));
  const provider = settings.aiProvider || 'ollama';
  const model = settings.aiModel || 'llama3.2';
  const needsKey = provider !== 'ollama' && !settings.aiApiKey;

  const providerLabel =
    provider === 'openai'
      ? t('ai.providerOpenAi')
      : provider === 'anthropic'
        ? t('ai.providerAnthropic')
        : t('ai.providerOllama');

  const handleSend = async (e?: React.FormEvent) => {
    e?.preventDefault();
    const text = input.trim();
    if (!text || loading) return;

    const userMsg: AiChatMessage = {
      role: 'user',
      content: text,
      timestamp: Date.now(),
    };
    const nextHistory = [...messages, userMsg];
    setMessages(nextHistory);
    setInput('');
    setLoading(true);

    try {
      const res = await api.ai.chat(nextHistory, {
        tabId: includeContext && isWebPage ? (activeTabId ?? undefined) : undefined,
        includePageContext: includeContext && isWebPage,
      });
      const reply = res.ok
        ? res.message
        : res.error || res.message || t('ai.unavailable');
      setMessages((prev) => [
        ...prev,
        { role: 'assistant', content: reply, timestamp: Date.now() },
      ]);
      if (!res.ok) showToast(reply, 'info');
    } catch (err) {
      const msg = err instanceof Error ? err.message : t('ai.requestFailed');
      setMessages((prev) => [
        ...prev,
        { role: 'assistant', content: msg, timestamp: Date.now() },
      ]);
    } finally {
      setLoading(false);
    }
  };

  const handleSummarize = async () => {
    if (!activeTabId || !isWebPage || loading) return;
    const promptMsg: AiChatMessage = {
      role: 'user',
      content: `${t('ai.summarizePage')}: ${activeTab?.title || activeTab?.url}`,
      timestamp: Date.now(),
    };
    setMessages((prev) => [...prev, promptMsg]);
    setLoading(true);
    try {
      const res = await api.ai.summarizeTab(activeTabId, lang);
      const reply = res.ok
        ? res.message
        : res.error || res.message || t('ai.summarizeFailed');
      setMessages((prev) => [
        ...prev,
        { role: 'assistant', content: reply, timestamp: Date.now() },
      ]);
    } catch (err) {
      const msg = err instanceof Error ? err.message : t('ai.summarizeFailed');
      setMessages((prev) => [
        ...prev,
        { role: 'assistant', content: msg, timestamp: Date.now() },
      ]);
    } finally {
      setLoading(false);
    }
  };

  return (
    <div className="h-full flex flex-col bg-chrome-bg text-chrome">
      {/* Header */}
      <div className="p-3 border-b border-chrome space-y-2 shrink-0">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2 min-w-0">
            <Bot className="w-4 h-4 text-[var(--aether-success-fg)] shrink-0" />
            <span className="text-[13px] font-bold truncate">{t('ai.title')}</span>
          </div>
          <div className="flex items-center gap-1 shrink-0">
            {messages.length > 0 && (
              <button
                type="button"
                aria-label={t('ai.clear')}
                title={t('ai.clear')}
                onClick={() => setMessages([])}
                className="p-1 rounded-lg text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-chrome-hover"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            )}
            <button
              type="button"
              aria-label={t('settings.title')}
              title={t('settings.title')}
              onClick={() => openInternalPage('settings?section=ai')}
              className="p-1 rounded-lg text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
            >
              <Settings className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        <div className="flex items-center justify-between gap-2 text-[10px]">
          <span className="px-2 py-0.5 rounded-md bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] font-medium truncate">
            {providerLabel} · {model}
          </span>
          <button
            type="button"
            disabled={!isWebPage || loading}
            title={isWebPage ? t('ai.summarizePage') : t('ai.placeholder')}
            onClick={handleSummarize}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-accent text-[var(--aether-accent-fg)] font-semibold hover:opacity-90 disabled:opacity-40 shrink-0"
          >
            <Sparkles className="w-3 h-3" />
            {t('ai.summarizePage')}
          </button>
        </div>

        {needsKey && (
          <button
            type="button"
            onClick={() => openInternalPage('settings?section=ai')}
            className="w-full text-left px-2.5 py-1.5 rounded-lg bg-[var(--aether-warning-bg)] border border-amber-500/30 text-[11px] text-[var(--aether-warning-fg)] hover:opacity-90"
          >
            {t('ai.apiKey')} → {t('settings.title')}
          </button>
        )}
      </div>

      {/* Messages */}
      <div className="flex-1 overflow-y-auto p-3 space-y-2.5 select-text">
        {messages.length === 0 ? (
          <div className="py-10 px-3 text-center space-y-2">
            <div className="inline-flex items-center justify-center w-10 h-10 rounded-2xl bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] mx-auto">
              <Bot className="w-5 h-5" />
            </div>
            <div className="text-[12px] font-semibold">{t('ai.title')}</div>
            <p className="text-[11px] text-chrome-muted leading-relaxed">
              {t('ai.placeholder')}
            </p>
          </div>
        ) : (
          messages.map((m, idx) => (
            <div
              key={`${m.timestamp ?? idx}-${idx}`}
              className={`rounded-xl px-3 py-2 text-[12px] leading-relaxed whitespace-pre-wrap break-words ${
                m.role === 'user'
                  ? 'bg-accent text-[var(--aether-accent-fg)] ml-6'
                  : 'bg-chrome-surface border border-chrome text-chrome mr-4'
              }`}
            >
              {m.content}
            </div>
          ))
        )}

        {loading && (
          <div className="flex items-center gap-2 px-3 py-2 rounded-xl bg-chrome-surface border border-chrome text-[12px] text-chrome-muted mr-4">
            <Loader2 className="w-3.5 h-3.5 animate-spin text-accent" />
            <span>{model}...</span>
          </div>
        )}
        <div ref={bottomRef} />
      </div>

      {/* Composer */}
      <form onSubmit={handleSend} className="p-2.5 border-t border-chrome bg-chrome-surface space-y-2 shrink-0">
        {isWebPage && (
          <label className="flex items-center gap-1.5 text-[10px] text-chrome-muted cursor-pointer">
            <input
              type="checkbox"
              checked={includeContext}
              onChange={(e) => setIncludeContext(e.target.checked)}
              className="accent-[var(--aether-accent)]"
            />
            <FileText className="w-3 h-3" />
            <span className="truncate">{t('ai.includeContext')}</span>
          </label>
        )}
        <div className="flex items-end gap-1.5">
          <textarea
            rows={2}
            value={input}
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !e.shiftKey) {
                e.preventDefault();
                handleSend();
              }
            }}
            placeholder={t('ai.placeholder')}
            className="flex-1 resize-none rounded-xl bg-chrome-bg border border-chrome px-2.5 py-1.5 text-[12px] text-chrome outline-none focus:border-accent placeholder:text-chrome-muted"
          />
          <button
            type="submit"
            disabled={!input.trim() || loading}
            aria-label={t('ai.send')}
            className="p-2 rounded-xl bg-accent text-[var(--aether-accent-fg)] hover:opacity-90 disabled:opacity-40 shrink-0"
          >
            <Send className="w-4 h-4" />
          </button>
        </div>
      </form>
    </div>
  );
};
