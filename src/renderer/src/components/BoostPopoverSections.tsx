import React from 'react';
import { Crosshair, Download, Loader2, Plus, Undo2, Upload, Wand2 } from 'lucide-react';

export const BoostZapperSection: React.FC<{
  isDisabled: boolean;
  zapperActive: boolean;
  selectorInput: string;
  hiddenSelectors: string[];
  onToggleZapper: () => void;
  onChangeSelectorInput: (value: string) => void;
  onAddHiddenSelector: (selector: string) => void;
  onRemoveHiddenSelector: (selector: string) => void;
  onClearHiddenSelectors: () => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}> = ({
  isDisabled,
  zapperActive,
  selectorInput,
  hiddenSelectors,
  onToggleZapper,
  onChangeSelectorInput,
  onAddHiddenSelector,
  onRemoveHiddenSelector,
  onClearHiddenSelectors,
  t,
}) => (
  <div
    className={`rounded-ae-lg bg-tonal-tile shadow-ae-rest p-3 space-y-2 ${
      isDisabled ? 'opacity-45 pointer-events-none' : ''
    }`}
  >
    <div className="flex items-center justify-between gap-2">
      <button
        type="button"
        disabled={isDisabled}
        aria-pressed={zapperActive}
        onClick={onToggleZapper}
        className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-ae-md text-caption font-semibold transition-colors ${
          zapperActive
            ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
            : 'bg-[var(--aether-tonal-surface)] text-chrome hover:bg-[var(--aether-tonal-surface-high)]'
        }`}
      >
        <Crosshair className="w-3.5 h-3.5 shrink-0" />
        <span>{t('boost.elementZapper')}</span>
      </button>
      <span className="text-micro font-mono text-chrome-muted tabular-nums">
        {t('boost.hiddenElementsCount', { count: hiddenSelectors.length })}
      </span>
    </div>

    {zapperActive && (
      <div className="space-y-1.5">
        <p className="text-caption text-[var(--aether-tonal-teal)]">
          {t('boost.elementZapperActive')}
        </p>
        <div className="flex items-center gap-1.5">
          <input
            type="text"
            aria-label={t('boost.elementZapper')}
            value={selectorInput}
            onChange={(e) => onChangeSelectorInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                onAddHiddenSelector(selectorInput);
              }
            }}
            placeholder=".ad-banner, #cookie-wall"
            className="aether-input flex-1 min-w-0 px-2 py-1 text-caption font-mono"
          />
          <button
            type="button"
            disabled={!selectorInput.trim()}
            aria-label={t('common.add')}
            onClick={() => onAddHiddenSelector(selectorInput)}
            className="aether-btn-primary px-2 py-1 rounded-ae-md text-caption"
          >
            <Plus className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>
    )}

    {hiddenSelectors.length > 0 && (
      <div className="space-y-1 pt-1 border-t border-[var(--aether-border)]">
        <div className="max-h-24 overflow-y-auto space-y-1">
          {hiddenSelectors.map((sel) => (
            <div
              key={sel}
              className="flex items-center justify-between gap-2 px-2 py-1 rounded-ae-md bg-[var(--aether-tonal-surface)] text-caption"
            >
              <code className="font-mono text-chrome-secondary truncate flex-1 min-w-0">
                {sel}
              </code>
              <button
                type="button"
                aria-label={`${t('common.undo')}: ${sel}`}
                onClick={() => onRemoveHiddenSelector(sel)}
                className="inline-flex items-center gap-1 min-w-6 min-h-6 px-1.5 py-0.5 rounded-ae-sm bg-[var(--aether-tonal-surface-lowest)] hover:bg-[var(--aether-tonal-surface-high)] text-micro text-chrome font-medium shrink-0"
              >
                <Undo2 className="w-3 h-3 rtl:rotate-180" />
                <span>{t('common.undo')}</span>
              </button>
            </div>
          ))}
        </div>
        <button
          type="button"
          onClick={onClearHiddenSelectors}
          className="text-caption font-medium text-[var(--aether-tonal-indigo)] hover:underline"
        >
          {t('boost.clearZapped')}
        </button>
      </div>
    )}
  </div>
);

export const BoostAiAndCssSections: React.FC<{
  aiBoostEnabled: boolean;
  isDisabled: boolean;
  generatingAi: boolean;
  aiPrompt: string;
  cssDraft: string;
  importInputRef: React.RefObject<HTMLInputElement | null>;
  cssTextareaRef: React.RefObject<HTMLTextAreaElement | null>;
  onChangeAiPrompt: (value: string) => void;
  onGenerateAi: () => void;
  onImportBoostFile: (e: React.ChangeEvent<HTMLInputElement>) => void;
  onExportBoost: () => void;
  onChangeCss: (value: string) => void;
  t: (key: string) => string;
}> = ({
  aiBoostEnabled,
  isDisabled,
  generatingAi,
  aiPrompt,
  cssDraft,
  importInputRef,
  cssTextareaRef,
  onChangeAiPrompt,
  onGenerateAi,
  onImportBoostFile,
  onExportBoost,
  onChangeCss,
  t,
}) => (
  <>
    {aiBoostEnabled && (
      <div
        className={`rounded-ae-lg bg-tonal-tile shadow-ae-rest p-3 space-y-1.5 ${
          isDisabled ? 'opacity-45 pointer-events-none' : ''
        }`}
      >
        <div className="aether-section-label flex items-center gap-1">
          <Wand2 className="w-3 h-3 text-[var(--aether-tonal-indigo)]" />
          <span>{t('boost.generateAi')}</span>
        </div>
        <div className="flex items-center gap-1.5">
          <input
            type="text"
            disabled={isDisabled || generatingAi}
            aria-label={t('boost.aiPromptPlaceholder')}
            value={aiPrompt}
            onChange={(e) => onChangeAiPrompt(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                onGenerateAi();
              }
            }}
            placeholder={t('boost.aiPromptPlaceholder')}
            className="aether-input flex-1 min-w-0 px-2.5 py-1.5 text-caption"
          />
          <button
            type="button"
            disabled={isDisabled || generatingAi || !aiPrompt.trim()}
            aria-label={t('boost.generateAi')}
            onClick={onGenerateAi}
            className="aether-btn-primary px-2.5 py-1.5 rounded-ae-md text-caption shrink-0"
          >
            {generatingAi ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
            ) : (
              <Wand2 className="w-3.5 h-3.5" />
            )}
            <span>{t('boost.generateAi')}</span>
          </button>
        </div>
      </div>
    )}

    <div className={`space-y-1.5 ${isDisabled ? 'opacity-45 pointer-events-none' : ''}`}>
      <div className="flex items-center justify-between gap-2">
        <label className="aether-section-label block">{t('boost.customCss')}</label>
        <div className="flex items-center gap-1">
          <input
            ref={importInputRef}
            type="file"
            accept=".aetherboost,.json,application/json"
            aria-label={t('boost.importAria')}
            onChange={onImportBoostFile}
            className="hidden"
          />
          <button
            type="button"
            disabled={isDisabled}
            title={t('boost.exportAria')}
            aria-label={t('boost.exportAria')}
            onClick={onExportBoost}
            className="inline-flex items-center gap-1 px-2 py-0.5 rounded-ae-md bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-micro font-mono text-chrome-secondary"
          >
            <Download className="w-3 h-3" />
            <span>.aetherboost</span>
          </button>
          <button
            type="button"
            disabled={isDisabled}
            title={t('boost.importAria')}
            aria-label={t('boost.importAria')}
            onClick={() => importInputRef.current?.click()}
            className="inline-flex items-center gap-1 px-2 py-0.5 rounded-ae-md bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-micro font-mono text-chrome-secondary"
          >
            <Upload className="w-3 h-3" />
            <span>{t('importer.importBtn')}</span>
          </button>
        </div>
      </div>
      <textarea
        ref={cssTextareaRef}
        rows={3}
        disabled={isDisabled}
        aria-label={t('boost.customCss')}
        value={cssDraft}
        onChange={(e) => onChangeCss(e.target.value)}
        placeholder="body { max-width: 900px; margin: auto; }"
        className="aether-input w-full p-2.5 text-caption font-mono resize-none select-text disabled:cursor-not-allowed"
      />
    </div>
  </>
);
