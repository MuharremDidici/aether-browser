import React from 'react';
import { Check, ChevronDown, RefreshCw, Settings } from 'lucide-react';
import { QUICK_PROVIDER_MODELS } from './aiChatUtils';

export type AiProviderId = 'ollama' | 'lmstudio' | 'llamacpp' | 'openai' | 'anthropic' | 'custom';

interface AiModelSwitcherProps {
  switcherRef: React.RefObject<HTMLDivElement | null>;
  switcherOpen: boolean;
  onToggleOpen: () => void;
  provider: string;
  providerLabel: string;
  model: string;
  updatingModel: boolean;
  ollamaModels: string[];
  loadingModels: boolean;
  modelsError: string | null;
  onRefreshModels: () => void;
  onSelectProvider: (nextProvider: AiProviderId) => void;
  onSelectModel: (nextModel: string, nextProvider?: string) => void;
  onOpenSettings: () => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
  tl: (key: string, fallback: string) => string;
}

export const AiModelSwitcher: React.FC<AiModelSwitcherProps> = React.memo(
  ({
    switcherRef,
    switcherOpen,
    onToggleOpen,
    provider,
    providerLabel,
    model,
    updatingModel,
    ollamaModels,
    loadingModels,
    modelsError,
    onRefreshModels,
    onSelectProvider,
    onSelectModel,
    onOpenSettings,
    t,
    tl,
  }) => {
    const handleMenuKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
      if (e.nativeEvent.isComposing || e.key === 'Process') return;
      if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp' && e.key !== 'Home' && e.key !== 'End') {
        return;
      }
      const items = Array.from(
        e.currentTarget.querySelectorAll<HTMLButtonElement>(
          '[role="menuitem"]:not([disabled]), [role="menuitemradio"]:not([disabled])'
        )
      );
      if (items.length === 0) return;
      e.preventDefault();
      const activeEl = document.activeElement as HTMLElement | null;
      const currentIdx = activeEl ? items.indexOf(activeEl as HTMLButtonElement) : -1;
      let nextIdx = 0;
      if (e.key === 'ArrowDown') {
        nextIdx = currentIdx >= 0 ? (currentIdx + 1) % items.length : 0;
      } else if (e.key === 'ArrowUp') {
        nextIdx = currentIdx >= 0 ? (currentIdx - 1 + items.length) % items.length : items.length - 1;
      } else if (e.key === 'Home') {
        nextIdx = 0;
      } else if (e.key === 'End') {
        nextIdx = items.length - 1;
      }
      items[nextIdx]?.focus();
    };

    return (
      <div ref={switcherRef} className="relative min-w-0">
        <button
          type="button"
          aria-haspopup="menu"
          aria-expanded={switcherOpen}
          aria-label={`${tl('ai.switchModel', 'Switch model')}: ${providerLabel} · ${model}`}
          title={`${providerLabel} · ${model}`}
          onClick={onToggleOpen}
          className="px-2 py-1 rounded-ae-md bg-tonal-teal-soft text-tonal-on-teal-soft text-micro font-semibold hover:opacity-90 transition-opacity inline-flex items-center gap-1 max-w-[148px] min-w-0 cursor-pointer"
        >
          <span className="truncate">
            {providerLabel} · {model}
          </span>
          <ChevronDown
            className={`w-3 h-3 shrink-0 transition-transform ${switcherOpen ? 'rotate-180' : ''}`}
          />
        </button>

        {switcherOpen && (
          <div
            role="menu"
            aria-label={tl('ai.switchModel', 'Switch model')}
            onKeyDown={handleMenuKeyDown}
            className="absolute start-0 top-full mt-1.5 z-popover w-64 rounded-ae-xl bg-tonal-surface-low border border-[var(--aether-border)] shadow-ae-flyout p-2.5 space-y-2 text-micro"
          >
            <div className="space-y-1">
              <div className="px-1.5 text-caption font-medium text-chrome-secondary">
                {t('ai.provider')}
              </div>
              <div className="grid grid-cols-2 gap-1">
                {(
                  [
                    { id: 'ollama', label: t('ai.providerOllama') },
                    { id: 'lmstudio', label: 'LM Studio' },
                    { id: 'llamacpp', label: 'llama.cpp' },
                    { id: 'openai', label: t('ai.providerOpenAi') },
                    { id: 'anthropic', label: t('ai.providerAnthropic') },
                    { id: 'custom', label: t('doh.custom') },
                  ] as const
                ).map((opt) => {
                  const active = provider === opt.id;
                  return (
                    <button
                      key={opt.id}
                      type="button"
                      role="menuitemradio"
                      aria-checked={active}
                      disabled={updatingModel}
                      onClick={() => onSelectProvider(opt.id)}
                      className={`flex items-center justify-between gap-1 px-2 py-1.5 rounded-ae-md text-start transition-colors shadow-ae-rest ${
                        active
                          ? 'bg-tonal-indigo text-tonal-on-indigo font-semibold'
                          : 'bg-tonal-tile hover:bg-tonal-surface text-chrome'
                      }`}
                    >
                      <span className="truncate">{opt.label}</span>
                      {active && <Check className="w-3 h-3 shrink-0" />}
                    </button>
                  );
                })}
              </div>
            </div>

            {provider === 'ollama' && (
              <div className="space-y-1 pt-1.5 border-t border-[var(--aether-border)]">
                <div className="flex items-center justify-between gap-2 px-1.5">
                  <span className="text-caption font-medium text-chrome-secondary">
                    {t('ai.localModels')}
                  </span>
                  <button
                    type="button"
                    disabled={loadingModels}
                    aria-label={tl('ai.refreshModels', 'Refresh models')}
                    title={tl('ai.refreshModels', 'Refresh models')}
                    onClick={onRefreshModels}
                    className="min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-sm hover:bg-tonal-surface text-chrome-muted hover:text-chrome disabled:opacity-45"
                  >
                    <RefreshCw
                      className={`w-3 h-3 ${loadingModels ? 'animate-spin motion-reduce:animate-none' : ''}`}
                    />
                  </button>
                </div>
                {ollamaModels.length > 0 ? (
                  <div className="max-h-32 overflow-y-auto space-y-1">
                    {ollamaModels.map((mName) => {
                      const active = mName === model;
                      return (
                        <button
                          key={mName}
                          type="button"
                          role="menuitemradio"
                          aria-checked={active}
                          disabled={updatingModel}
                          onClick={() => onSelectModel(mName, 'ollama')}
                          className={`w-full flex items-center justify-between gap-2 px-2 py-1 rounded-ae-md text-start font-mono transition-colors ${
                            active
                              ? 'bg-tonal-indigo text-tonal-on-indigo font-semibold'
                              : 'bg-tonal-tile hover:bg-tonal-surface text-chrome'
                          }`}
                        >
                          <span className="truncate">{mName}</span>
                          {active && <Check className="w-3 h-3 shrink-0" />}
                        </button>
                      );
                    })}
                  </div>
                ) : (
                  <div className="px-2 py-1 text-micro text-chrome-muted">
                    {loadingModels
                      ? `${t('ai.model')}...`
                      : modelsError || t('ai.noLocalModels')}
                  </div>
                )}
              </div>
            )}

            {QUICK_PROVIDER_MODELS[provider] && (
              <div className="space-y-1 pt-1.5 border-t border-[var(--aether-border)]">
                <div className="px-1.5 text-caption font-medium text-chrome-secondary">
                  {t('ai.model')}
                </div>
                <div className="space-y-1">
                  {QUICK_PROVIDER_MODELS[provider]!.map((mName) => {
                    const active = mName === model;
                    return (
                      <button
                        key={mName}
                        type="button"
                        role="menuitemradio"
                        aria-checked={active}
                        disabled={updatingModel}
                        onClick={() => onSelectModel(mName)}
                        className={`w-full flex items-center justify-between gap-2 px-2 py-1 rounded-ae-md text-start font-mono transition-colors ${
                          active
                            ? 'bg-tonal-indigo text-tonal-on-indigo font-semibold'
                            : 'bg-tonal-tile hover:bg-tonal-surface text-chrome'
                        }`}
                      >
                        <span className="truncate">{mName}</span>
                        {active && <Check className="w-3 h-3 shrink-0" />}
                      </button>
                    );
                  })}
                </div>
              </div>
            )}

            <div className="pt-1.5 border-t border-[var(--aether-border)]">
              <button
                type="button"
                role="menuitem"
                onClick={onOpenSettings}
                className="w-full flex items-center justify-between gap-2 px-2 py-1.5 rounded-ae-md text-micro font-medium text-tonal-indigo hover:bg-tonal-surface transition-colors"
              >
                <span>{t('settings.title')}</span>
                <Settings className="w-3 h-3 shrink-0" />
              </button>
            </div>
          </div>
        )}
      </div>
    );
  }
);
AiModelSwitcher.displayName = 'AiModelSwitcher';
