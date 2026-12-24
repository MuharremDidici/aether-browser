import React from 'react';
import { AlertCircle, ArrowLeftRight, Check, Copy, Loader2, X } from 'lucide-react';
import type { TranslateErrorCode } from '@shared/types';
import {
  MAX_QUICK_TRANSLATE_CHARS,
  formatTranslateError,
  getTranslateLanguageDisplayName,
  isRtlTranslateLanguage,
} from '../utils/translate';
import { TranslateLanguagePicker } from './TranslateLanguagePicker';

export interface QuickTranslateBoxProps {
  quickTextareaRef: React.RefObject<HTMLTextAreaElement | null>;
  quickSourceLang: string;
  quickTargetLang: string;
  quickDetectedLang: string | null;
  quickInput: string;
  quickResult: string;
  quickCached: boolean;
  quickProvider: string | null;
  quickTruncated: boolean;
  quickBusy: boolean;
  quickError: { error?: string; errorCode?: TranslateErrorCode } | null;
  copiedQuick: boolean;
  isBlockedByPolicy: boolean;
  canSwapQuick: boolean;
  recentLangs: string[];
  onSubmit: (e: React.FormEvent) => void;
  onChangeSourceLang: (code: string) => void;
  onSwapLanguages: () => void;
  onChangeTargetLang: (code: string) => void;
  onChangeInput: (value: string) => void;
  onRunQuickTranslate: () => void;
  onClearQuick: () => void;
  onCopyQuickResult: () => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export const QuickTranslateBox: React.FC<QuickTranslateBoxProps> = ({
  quickTextareaRef,
  quickSourceLang,
  quickTargetLang,
  quickDetectedLang,
  quickInput,
  quickResult,
  quickCached,
  quickProvider,
  quickTruncated,
  quickBusy,
  quickError,
  copiedQuick,
  isBlockedByPolicy,
  canSwapQuick,
  recentLangs,
  onSubmit,
  onChangeSourceLang,
  onSwapLanguages,
  onChangeTargetLang,
  onChangeInput,
  onRunQuickTranslate,
  onClearQuick,
  onCopyQuickResult,
  t,
}) => (
  <form onSubmit={onSubmit} className="p-3 rounded-ae-lg bg-tonal-tile shadow-ae-rest space-y-2">
    <div className="flex items-center justify-between gap-2">
      <div className="aether-section-label">{t('translate.quickBoxTitle')}</div>
      <span className="text-micro text-chrome-muted">{t('translate.ctrlEnterHint')}</span>
    </div>

    <div className="flex items-center gap-1.5">
      <TranslateLanguagePicker
        id="aether-quick-src-lang"
        label={`${t('translate.quickBoxTitle')} — ${t('translate.sourceLang')}`}
        value={quickSourceLang}
        onChange={onChangeSourceLang}
        allowAuto
        detectedCode={quickDetectedLang ?? undefined}
        disabled={isBlockedByPolicy}
        compact
      />
      <button
        type="button"
        aria-label={t('translate.swapLanguages')}
        title={t('translate.swapLanguages')}
        disabled={isBlockedByPolicy || !canSwapQuick}
        onClick={onSwapLanguages}
        className="btn-ghost w-7 h-7 rounded-ae-md shrink-0"
      >
        <ArrowLeftRight className="w-3.5 h-3.5" />
      </button>
      <TranslateLanguagePicker
        id="aether-quick-dst-lang"
        label={`${t('translate.quickBoxTitle')} — ${t('translate.targetLang')}`}
        value={quickTargetLang}
        onChange={onChangeTargetLang}
        recentLangs={recentLangs}
        disabled={isBlockedByPolicy}
        compact
      />
    </div>

    <div className="relative">
      <textarea
        ref={quickTextareaRef}
        rows={2}
        dir="auto"
        maxLength={MAX_QUICK_TRANSLATE_CHARS}
        disabled={isBlockedByPolicy}
        value={quickInput}
        onChange={(e) => onChangeInput(e.target.value)}
        onKeyDown={(e) => {
          if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') {
            e.preventDefault();
            onRunQuickTranslate();
          }
        }}
        placeholder={t('translate.quickPlaceholder')}
        aria-label={t('translate.quickPlaceholder')}
        className="aether-input w-full resize-none px-2.5 py-2 pe-7 text-caption leading-relaxed disabled:opacity-45"
      />
      {quickInput && !isBlockedByPolicy && (
        <button
          type="button"
          aria-label={t('common.clear')}
          title={t('common.clear')}
          onClick={onClearQuick}
          className="absolute top-1.5 end-1.5 p-0.5 rounded-ae-md text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] transition-colors"
        >
          <X className="w-3 h-3" />
        </button>
      )}
    </div>

    <div className="flex items-center justify-between gap-2">
      <span
        className={`font-mono text-micro tabular-nums ${
          quickInput.length >= MAX_QUICK_TRANSLATE_CHARS * 0.9
            ? 'text-[var(--aether-warning-fg)] font-semibold'
            : 'text-chrome-muted'
        }`}
      >
        {t('translate.charCount', {
          count: quickInput.length,
          max: MAX_QUICK_TRANSLATE_CHARS,
        })}
      </span>
      <button
        type="submit"
        disabled={isBlockedByPolicy || quickBusy || !quickInput.trim()}
        className="aether-btn-secondary shrink-0 px-3 py-1.5 text-micro rounded-ae-md"
      >
        {quickBusy && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
        <span>{t('translate.translateBtn')}</span>
      </button>
    </div>

    {quickError && (
      <div
        role="alert"
        className="flex items-start justify-between gap-2 px-2.5 py-2 rounded-ae-md bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-micro"
      >
        <span className="flex items-start gap-1.5 min-w-0">
          <AlertCircle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
          <span className="break-words">
            {formatTranslateError(quickError.errorCode, quickError.error, t)}
          </span>
        </span>
        {!isBlockedByPolicy && quickInput.trim() && (
          <button
            type="button"
            onClick={onRunQuickTranslate}
            className="shrink-0 underline font-semibold hover:opacity-80"
          >
            {t('translate.retry')}
          </button>
        )}
      </div>
    )}

    {quickResult && (
      <div className="rounded-ae-md bg-[var(--aether-tonal-surface)]/75 overflow-hidden">
        <div className="flex items-center justify-between gap-1 px-2 py-1 border-b border-[var(--aether-border)]/60">
          <div className="flex items-center gap-1.5 min-w-0 text-micro text-chrome-muted">
            {quickDetectedLang && (
              <span className="truncate">
                {t('translate.detectedLang', {
                  lang: getTranslateLanguageDisplayName(quickDetectedLang),
                })}
              </span>
            )}
            {quickCached && (
              <span className="px-1.5 py-0.5 rounded-full bg-tonal-tile shrink-0">
                {t('translate.quickCached')}
              </span>
            )}
            {quickProvider && quickProvider !== 'preview' && (
              <span className="truncate opacity-80">{quickProvider}</span>
            )}
          </div>
          <div className="flex items-center gap-1 shrink-0">
            <button
              type="button"
              aria-label={t('common.copy')}
              title={t('common.copy')}
              onClick={onCopyQuickResult}
              className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-ae-md hover:bg-[var(--aether-tonal-surface-high)] text-micro text-chrome-muted hover:text-chrome transition-colors"
            >
              {copiedQuick ? (
                <Check className="w-3 h-3 text-[var(--aether-tonal-teal)]" />
              ) : (
                <Copy className="w-3 h-3" />
              )}
              <span>{copiedQuick ? t('common.copied') : t('common.copy')}</span>
            </button>
            <button
              type="button"
              aria-label={t('common.clear')}
              title={t('common.clear')}
              onClick={onClearQuick}
              className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-ae-md hover:bg-[var(--aether-tonal-surface-high)] text-micro text-chrome-muted hover:text-chrome transition-colors"
            >
              <X className="w-3 h-3" />
              <span>{t('common.clear')}</span>
            </button>
          </div>
        </div>
        {quickTruncated && (
          <div className="px-2.5 py-1 bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-micro">
            {t('translate.quickTruncated')}
          </div>
        )}
        <div
          dir={isRtlTranslateLanguage(quickTargetLang) ? 'rtl' : 'auto'}
          className="p-2.5 max-h-36 overflow-y-auto text-caption text-chrome select-text whitespace-pre-wrap break-words leading-relaxed"
        >
          {quickResult}
        </div>
      </div>
    )}
  </form>
);
