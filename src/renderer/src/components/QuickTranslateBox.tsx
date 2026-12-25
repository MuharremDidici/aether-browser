import React, { useEffect, useRef, useState } from 'react';
import {
  AlertCircle,
  AlertTriangle,
  ArrowLeftRight,
  ArrowRight,
  Check,
  CheckCircle2,
  Copy,
  EyeOff,
  Info,
  Loader2,
  RotateCcw,
  ShieldAlert,
  X,
} from 'lucide-react';
import type { AetherAPI } from '@shared/ipc';
import type { TranslateErrorCode } from '@shared/types';
import {
  MAX_QUICK_TRANSLATE_CHARS,
  clearQuickTranslateDraft,
  createTranslateRequestId,
  formatTranslateError,
  getQuickTranslateDraft,
  getTranslateLanguageDisplayName,
  isRtlTranslateLanguage,
  setQuickTranslateDraft,
} from '../utils/translate';
import { TranslateLanguagePicker } from './TranslateLanguagePicker';

interface UseQuickTranslateOptions {
  api: AetherAPI;
  activeTabId: string | null;
  isOpen: boolean;
  isBlockedByPolicy: boolean;
  defaultTargetLang: string;
  rememberTargetLang: (code: string) => void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export function useQuickTranslate({
  api,
  activeTabId,
  isOpen,
  isBlockedByPolicy,
  defaultTargetLang,
  rememberTargetLang,
  showToast,
  t,
}: UseQuickTranslateOptions) {
  const initialDraft = isBlockedByPolicy ? null : getQuickTranslateDraft();
  const [quickSourceLang, setQuickSourceLang] = useState<string>(
    () => initialDraft?.sourceLang || 'auto'
  );
  const [quickTargetLang, setQuickTargetLang] = useState<string>(
    () => initialDraft?.targetLang || defaultTargetLang
  );
  const [quickInput, setQuickInput] = useState(() => initialDraft?.input || '');
  const [quickResult, setQuickResult] = useState(() => initialDraft?.result || '');
  const [quickDetectedLang, setQuickDetectedLang] = useState(
    () => initialDraft?.detectedSourceLang || ''
  );
  const [quickProvider, setQuickProvider] = useState(() => initialDraft?.provider || '');
  const [quickCached, setQuickCached] = useState(false);
  const [quickTruncated, setQuickTruncated] = useState(false);
  const [quickError, setQuickError] = useState<{
    errorCode?: TranslateErrorCode;
    error?: string;
  } | null>(() =>
    initialDraft?.error || initialDraft?.errorCode
      ? { errorCode: initialDraft.errorCode, error: initialDraft.error }
      : null
  );
  const [quickBusy, setQuickBusy] = useState(false);
  const [copiedQuick, setCopiedQuick] = useState(false);

  const copyTimerRef = useRef<number | null>(null);
  const quickTextareaRef = useRef<HTMLTextAreaElement>(null);
  const quickReqSeqRef = useRef(0);

  useEffect(() => {
    if (isBlockedByPolicy) {
      quickReqSeqRef.current += 1;
      setQuickBusy(false);
      setQuickInput('');
      setQuickResult('');
      setQuickDetectedLang('');
      setQuickProvider('');
      setQuickCached(false);
      setQuickTruncated(false);
      setQuickError(null);
      setCopiedQuick(false);
      clearQuickTranslateDraft();
    } else {
      setQuickTranslateDraft({
        input: quickInput,
        sourceLang: quickSourceLang,
        targetLang: quickTargetLang,
        result: quickResult,
        detectedSourceLang: quickDetectedLang,
        provider: quickProvider,
        error: quickError?.error ?? '',
        errorCode: quickError?.errorCode,
      });
    }
  }, [
    isBlockedByPolicy,
    quickInput,
    quickSourceLang,
    quickTargetLang,
    quickResult,
    quickDetectedLang,
    quickProvider,
    quickError,
  ]);

  useEffect(() => {
    const el = quickTextareaRef.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${Math.min(el.scrollHeight, 112)}px`;
  }, [quickInput, isOpen]);

  useEffect(() => {
    return () => {
      quickReqSeqRef.current += 1;
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  const runQuickTranslate = async () => {
    const text = quickInput.trim();
    if (!text || quickBusy || isBlockedByPolicy) return;
    const seq = ++quickReqSeqRef.current;
    const reqTarget = quickTargetLang;
    const reqSource = quickSourceLang;
    setQuickBusy(true);
    setQuickError(null);
    setCopiedQuick(false);
    setQuickTruncated(false);
    setQuickCached(false);
    rememberTargetLang(reqTarget);

    try {
      const res = await api.tabs.translateText(text, reqTarget, {
        sourceLang: reqSource,
        tabId: activeTabId ?? undefined,
        requestId: createTranslateRequestId('txt'),
      });
      if (quickReqSeqRef.current !== seq) return;
      if (!res || res.ok === false || res.errorCode || (res.error && !res.translatedText)) {
        const errCode = res?.errorCode ?? 'unknown';
        setQuickError({ errorCode: errCode, error: res?.error });
        setQuickResult('');
        return;
      }
      setQuickResult(res.translatedText ?? '');
      setQuickDetectedLang(res.detectedSourceLang ?? '');
      setQuickProvider(res.provider ?? '');
      setQuickCached(Boolean(res.cached));
      setQuickTruncated(Boolean(res.truncated));
    } catch (err) {
      if (quickReqSeqRef.current !== seq) return;
      const fallback = err instanceof Error ? err.message : undefined;
      setQuickError({ errorCode: 'unknown', error: fallback });
      setQuickResult('');
    } finally {
      if (quickReqSeqRef.current === seq) {
        setQuickBusy(false);
      }
    }
  };

  const handleQuickSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    void runQuickTranslate();
  };

  const handleSwapQuickLanguages = () => {
    const candidateSource =
      quickSourceLang !== 'auto' ? quickSourceLang : quickDetectedLang;
    if (!candidateSource || candidateSource.toLowerCase() === quickTargetLang.toLowerCase()) {
      return;
    }
    const prevTarget = quickTargetLang;
    setQuickSourceLang(prevTarget);
    setQuickTargetLang(candidateSource);
    rememberTargetLang(candidateSource);
    if (quickResult.trim()) {
      setQuickInput(quickResult.slice(0, MAX_QUICK_TRANSLATE_CHARS));
      setQuickResult('');
      setQuickDetectedLang('');
      setQuickError(null);
      setQuickTruncated(false);
      setQuickCached(false);
    }
  };

  const handleCopyQuickResult = async () => {
    if (!quickResult) return;
    try {
      await navigator.clipboard.writeText(quickResult);
      setCopiedQuick(true);
      showToast(t('common.copied'), 'success');
      if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
      copyTimerRef.current = window.setTimeout(() => {
        copyTimerRef.current = null;
        setCopiedQuick(false);
      }, 1500);
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleClearQuick = () => {
    quickReqSeqRef.current += 1;
    setQuickBusy(false);
    setQuickInput('');
    setQuickResult('');
    setQuickDetectedLang('');
    setQuickProvider('');
    setQuickCached(false);
    setQuickTruncated(false);
    setQuickError(null);
    setCopiedQuick(false);
    clearQuickTranslateDraft();
  };

  const canSwapQuick =
    Boolean(quickSourceLang !== 'auto' ? quickSourceLang : quickDetectedLang) &&
    (quickSourceLang !== 'auto' ? quickSourceLang : quickDetectedLang).toLowerCase() !==
      quickTargetLang.toLowerCase();

  return {
    quickTextareaRef,
    quickSourceLang,
    setQuickSourceLang,
    quickTargetLang,
    setQuickTargetLang,
    quickDetectedLang,
    quickInput,
    setQuickInput,
    quickResult,
    quickCached,
    quickProvider,
    quickTruncated,
    quickBusy,
    quickError,
    copiedQuick,
    canSwapQuick,
    runQuickTranslate,
    handleQuickSubmit,
    handleSwapQuickLanguages,
    handleCopyQuickResult,
    handleClearQuick,
  };
}

export const TranslateStatusBanners: React.FC<{
  isPrivateMode: boolean;
  matchedForgetfulDomain: string | null;
  isBlockedByPolicy: boolean;
  isWebPage: boolean;
  isRemoteTranslating: boolean;
  pageStatus: string;
  progressCount: number;
  progressTotal: number;
  progressRatio: number;
  detectedLangName: string;
  activeTranslatedLangName: string;
  provider?: string;
  skippedCount?: number;
  displayedError: { errorCode?: TranslateErrorCode; error?: string } | null;
  canTranslatePage: boolean;
  onRetry: () => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}> = ({
  isPrivateMode,
  matchedForgetfulDomain,
  isBlockedByPolicy,
  isWebPage,
  isRemoteTranslating,
  pageStatus,
  progressCount,
  progressTotal,
  progressRatio,
  detectedLangName,
  activeTranslatedLangName,
  provider,
  skippedCount = 0,
  displayedError,
  canTranslatePage,
  onRetry,
  t,
}) => (
  <>
    {isPrivateMode && (
      <div
        role="status"
        className="flex items-start gap-2.5 px-3 py-2.5 rounded-ae-lg bg-[var(--aether-private-bg)] border border-[var(--aether-private-border)] text-[var(--aether-private-fg)] text-caption leading-snug"
      >
        <EyeOff className="w-4 h-4 shrink-0 mt-0.5" />
        <span>{t('translate.blockedPrivate')}</span>
      </div>
    )}

    {!isPrivateMode && matchedForgetfulDomain && (
      <div
        role="status"
        className="flex items-start gap-2.5 px-3 py-2.5 rounded-ae-lg bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[var(--aether-warning-fg)] text-caption leading-snug"
      >
        <ShieldAlert className="w-4 h-4 shrink-0 mt-0.5" />
        <span>
          {t('translate.blockedForgetfulDomain', { domain: matchedForgetfulDomain })}
        </span>
      </div>
    )}

    {!isBlockedByPolicy && !isWebPage && (
      <div className="flex items-start gap-2 px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-caption text-chrome-muted">
        <Info className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0 mt-0.5" />
        <span>{t('translate.unsupportedPage')}</span>
      </div>
    )}

    {isRemoteTranslating && (
      <div
        role="status"
        aria-live="polite"
        className="p-3 rounded-ae-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shadow-ae-rest space-y-2"
      >
        <div className="flex items-center justify-between gap-2 text-caption font-semibold">
          <span className="flex items-center gap-1.5 min-w-0">
            <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none shrink-0" />
            <span className="truncate tabular-nums">
              {progressTotal > 0
                ? t('translate.progress', { count: progressCount, total: progressTotal })
                : t('translate.progressNoTotal', { count: progressCount })}
            </span>
          </span>
          {detectedLangName && (
            <span className="text-micro font-medium opacity-85 shrink-0">
              {detectedLangName} → {activeTranslatedLangName}
            </span>
          )}
        </div>
        <div className="h-1.5 w-full rounded-full bg-[color-mix(in_srgb,var(--aether-tonal-surface-high)_60%,transparent)] overflow-hidden">
          <div
            style={{
              transform: `scaleX(${progressTotal > 0 ? progressRatio : 0.35})`,
            }}
            className={`h-full w-full origin-left rtl:origin-right rounded-full bg-[var(--aether-tonal-teal)] transition-transform duration-ae-micro ease-ae-out ${
              progressTotal === 0 ? 'animate-pulse motion-reduce:animate-none' : ''
            }`}
          />
        </div>
      </div>
    )}

    {!isRemoteTranslating && (pageStatus === 'translated' || pageStatus === 'partial') && (
      <div
        role="status"
        className={`px-3 py-2.5 rounded-ae-lg shadow-ae-rest text-caption space-y-1 ${
          pageStatus === 'partial'
            ? 'bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[var(--aether-warning-fg)]'
            : 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
        }`}
      >
        <div className="flex items-center gap-2 font-semibold">
          {pageStatus === 'partial' ? (
            <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
          ) : (
            <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
          )}
          <span className="tabular-nums">
            {pageStatus === 'partial'
              ? t('translate.partialStatus', {
                  count: progressCount,
                  total: progressTotal || progressCount,
                })
              : t('translate.translatedStatus', {
                  lang: activeTranslatedLangName,
                  count: progressCount,
                })}
          </span>
        </div>
        <div className="flex flex-wrap items-center gap-1.5 text-micro opacity-90">
          {detectedLangName && (
            <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full bg-[color-mix(in_srgb,var(--aether-tonal-surface-lowest)_55%,transparent)]">
              <span>{detectedLangName}</span>
              <ArrowRight className="w-2.5 h-2.5 rtl:rotate-180" />
              <span>{activeTranslatedLangName}</span>
            </span>
          )}
          {provider && (
            <span className="px-1.5 py-0.5 rounded-full bg-[color-mix(in_srgb,var(--aether-tonal-surface-lowest)_55%,transparent)]">
              {t('translate.providerLabel', { provider })}
            </span>
          )}
          {skippedCount > 0 && (
            <span className="px-1.5 py-0.5 rounded-full bg-[color-mix(in_srgb,var(--aether-tonal-surface-lowest)_55%,transparent)] tabular-nums">
              {t('translate.skippedNote', { count: skippedCount })}
            </span>
          )}
        </div>
      </div>
    )}

    {!isRemoteTranslating && pageStatus === 'cancelled' && !displayedError && (
      <div className="flex items-center gap-2 px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-caption text-chrome-muted">
        <Info className="w-3.5 h-3.5 shrink-0" />
        <span>{t('translate.errCancelled')}</span>
      </div>
    )}

    {!isRemoteTranslating && displayedError && (
      <div
        role="alert"
        className="p-3 rounded-ae-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] space-y-2"
      >
        <div className="flex items-start gap-2 text-caption leading-snug">
          <AlertCircle className="w-4 h-4 shrink-0 mt-0.5" />
          <div className="min-w-0 flex-1 space-y-0.5">
            <div className="font-semibold">{t('translate.errorTitle')}</div>
            <div>
              {formatTranslateError(displayedError.errorCode, displayedError.error, t)}
            </div>
          </div>
        </div>
        {canTranslatePage &&
          displayedError.errorCode !== 'blocked-private' &&
          displayedError.errorCode !== 'blocked-forgetful' &&
          displayedError.errorCode !== 'unsupported-url' && (
            <div className="flex justify-end">
              <button
                type="button"
                onClick={onRetry}
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-ae-md bg-[var(--aether-tonal-surface-lowest)] text-chrome text-caption font-semibold hover:opacity-90 transition-opacity"
              >
                <RotateCcw className="w-3 h-3" />
                <span>{t('translate.retry')}</span>
              </button>
            </div>
          )}
      </div>
    )}
  </>
);

interface QuickTranslateBoxProps {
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
          className="absolute top-1 end-1 min-w-6 min-h-6 w-6 h-6 inline-flex items-center justify-center rounded-ae-md text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] transition-colors"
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
        className="aether-btn-secondary shrink-0 px-3 py-1.5 text-caption rounded-ae-md"
      >
        {quickBusy && <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />}
        <span>{t('translate.translateBtn')}</span>
      </button>
    </div>

    {quickError && (
      <div
        role="alert"
        className="flex items-start justify-between gap-2 px-2.5 py-2 rounded-ae-md bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-caption"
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
      <div className="rounded-ae-md bg-[color-mix(in_srgb,var(--aether-tonal-surface)_75%,transparent)] overflow-hidden">
        <div className="flex items-center justify-between gap-1 px-2 py-1 border-b border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)]">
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
              className="inline-flex items-center gap-1 min-w-6 min-h-6 px-1.5 py-0.5 rounded-ae-md hover:bg-[var(--aether-tonal-surface-high)] text-caption text-chrome-muted hover:text-chrome transition-colors"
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
              className="inline-flex items-center gap-1 min-w-6 min-h-6 px-1.5 py-0.5 rounded-ae-md hover:bg-[var(--aether-tonal-surface-high)] text-caption text-chrome-muted hover:text-chrome transition-colors"
            >
              <X className="w-3 h-3" />
              <span>{t('common.clear')}</span>
            </button>
          </div>
        </div>
        {quickTruncated && (
          <div className="px-2.5 py-1 bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-caption">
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
