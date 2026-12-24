import React from 'react';
import { Bot, FileText, Settings, Trash2 } from 'lucide-react';
import type { AetherAPI } from '@shared/ipc/api';
import { AiModelSwitcher, type AiProviderId } from './AiModelSwitcher';
import { AiVoiceIndicator } from './AiVoiceIndicator';

export interface AiPanelIdentityRowProps {
  api: AetherAPI;
  switcherRef: React.RefObject<HTMLDivElement | null>;
  switcherOpen: boolean;
  provider: string;
  providerLabel: string;
  model: string;
  updatingModel: boolean;
  ollamaModels: string[];
  loadingModels: boolean;
  modelsError: string | null;
  configIncomplete: boolean;
  canUsePageContext: boolean;
  loading: boolean;
  hasMessages: boolean;
  confirmClear: boolean;
  onToggleOpen: () => void;
  onRefreshModels: () => void;
  onSelectProvider: (provider: AiProviderId) => void;
  onSelectModel: (model: string, provider?: string) => void;
  onOpenSettings: () => void;
  onVoiceTranscript: (text: string) => void;
  onSummarize: () => void;
  onRequestClear: () => void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
  tl: (key: string, fallback: string) => string;
}

export const AiPanelIdentityRow: React.FC<AiPanelIdentityRowProps> = ({
  api,
  switcherRef,
  switcherOpen,
  provider,
  providerLabel,
  model,
  updatingModel,
  ollamaModels,
  loadingModels,
  modelsError,
  configIncomplete,
  canUsePageContext,
  loading,
  hasMessages,
  confirmClear,
  onToggleOpen,
  onRefreshModels,
  onSelectProvider,
  onSelectModel,
  onOpenSettings,
  onVoiceTranscript,
  onSummarize,
  onRequestClear,
  showToast,
  t,
  tl,
}) => (
  <div className="flex items-center justify-between gap-1.5 min-w-0">
    <div className="flex items-center gap-2 min-w-0 flex-1">
      <div className="w-7 h-7 rounded-ae-md bg-tonal-teal-soft text-tonal-on-teal-soft flex items-center justify-center shrink-0">
        <Bot className="w-3.5 h-3.5" />
      </div>
      <span className="text-body font-bold truncate shrink-0">{t('ai.title')}</span>
      <AiModelSwitcher
        switcherRef={switcherRef}
        switcherOpen={switcherOpen}
        onToggleOpen={onToggleOpen}
        provider={provider}
        providerLabel={providerLabel}
        model={model}
        updatingModel={updatingModel}
        ollamaModels={ollamaModels}
        loadingModels={loadingModels}
        modelsError={modelsError}
        onRefreshModels={onRefreshModels}
        onSelectProvider={onSelectProvider}
        onSelectModel={onSelectModel}
        onOpenSettings={onOpenSettings}
        t={t}
        tl={tl}
      />
    </div>
    <div className="flex items-center gap-0.5 shrink-0">
      <AiVoiceIndicator
        api={api}
        disabled={configIncomplete}
        onTranscript={onVoiceTranscript}
        showToast={showToast}
        tl={tl}
      />
      <button
        type="button"
        disabled={!canUsePageContext || loading || configIncomplete}
        aria-label={t('ai.summarizePage')}
        title={canUsePageContext ? t('ai.summarizePage') : t('ai.placeholder')}
        onClick={onSummarize}
        className="w-7 h-7 rounded-ae-md text-tonal-indigo hover:bg-tonal-surface flex items-center justify-center transition-colors disabled:opacity-45"
      >
        <FileText className="w-3.5 h-3.5" />
      </button>
      {hasMessages && !confirmClear && (
        <button
          type="button"
          aria-label={t('ai.clear')}
          title={t('ai.clear')}
          onClick={onRequestClear}
          className="w-7 h-7 rounded-ae-md text-chrome-muted hover:text-status-danger-fg hover:bg-tonal-surface flex items-center justify-center transition-colors"
        >
          <Trash2 className="w-3.5 h-3.5" />
        </button>
      )}
      <button
        type="button"
        aria-label={t('settings.title')}
        title={t('settings.title')}
        onClick={onOpenSettings}
        className="w-7 h-7 rounded-ae-md text-chrome-muted hover:text-chrome hover:bg-tonal-surface flex items-center justify-center transition-colors"
      >
        <Settings className="w-3.5 h-3.5" />
      </button>
    </div>
  </div>
);
