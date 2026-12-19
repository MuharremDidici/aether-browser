import React from 'react';
import { Check, ChevronDown, RefreshCw, Settings } from 'lucide-react';
import { QUICK_PROVIDER_MODELS } from './aiChatUtils';

export type AiProviderId = 'ollama' | 'lmstudio' | 'llamacpp' | 'openai' | 'anthropic' | 'custom';

export interface AiModelSwitcherProps {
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
    return (
      <div ref={switcherRef} className="relative min-w-0">
        <button
          type="button"
          aria-haspopup="menu"
          aria-expanded={switcherOpen}
          aria-label={`${tl('ai.switchModel', 'Switch model')}: ${providerLabel} · ${model}`}
          title={`${providerLabel} · ${model}`}
          onClick={onToggleOpen}
          className="px-2.5 py-1 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-semibold hover:opacity-90 transition-opacity inline-flex items-center gap-1 max-w-[185px] cursor-pointer"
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
            className="absolute left-0 top-full mt-1.5 z-30 w-64 rounded-r-xl bg-[var(--aether-tonal-surface-low)] border border-[var(--aether-border)] shadow-[var(--aether-shadow-flyout)] p-2.5 space-y-2 text-[11px]"
          >
            <div className="space-y-1">
              <div className="px-1.5 font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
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
                      className={`flex items-center justify-between gap-1 px-2 py-1.5 rounded-r-md text-left transition-colors shadow-[var(--aether-shadow-rest)] ${
                        active
                          ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold'
                          : 'bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome'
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
                  <span className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
                    {t('ai.localModels')}
                  </span>
                  <button
                    type="button"
                    disabled={loadingModels}
                    aria-label={tl('ai.refreshModels', 'Refresh models')}
                    title={tl('ai.refreshModels', 'Refresh models')}
                    onClick={onRefreshModels}
                    className="p-1 rounded-md hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome disabled:opacity-45"
                  >
                    <RefreshCw className={`w-3 h-3 ${loadingModels ? 'animate-spin' : ''}`} />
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
                          className={`w-full flex items-center justify-between gap-2 px-2 py-1 rounded-r-md text-left font-mono transition-colors ${
                            active
                              ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold'
                              : 'bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome'
                          }`}
                        >
                          <span className="truncate">{mName}</span>
                          {active && <Check className="w-3 h-3 shrink-0" />}
                        </button>
                      );
                    })}
                  </div>
                ) : (
                  <div className="px-2 py-1 text-[11px] text-chrome-muted">
                    {loadingModels
                      ? `${t('ai.model')}...`
                      : modelsError || t('ai.noLocalModels')}
                  </div>
                )}
              </div>
            )}

            {QUICK_PROVIDER_MODELS[provider] && (
              <div className="space-y-1 pt-1.5 border-t border-[var(--aether-border)]">
                <div className="px-1.5 font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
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
                        className={`w-full flex items-center justify-between gap-2 px-2 py-1 rounded-r-md text-left font-mono transition-colors ${
                          active
                            ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold'
                            : 'bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome'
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
                className="w-full flex items-center justify-between gap-2 px-2 py-1.5 rounded-r-md text-[11px] font-medium text-[var(--aether-tonal-indigo)] hover:bg-[var(--aether-tonal-surface)] transition-colors"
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
