import React, { useEffect, useMemo, useRef, useState } from 'react';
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
  Languages,
  Loader2,
  RotateCcw,
  ShieldAlert,
  X,
} from 'lucide-react';
import type { TranslateErrorCode, TranslateRenderMode } from '@shared/types';
import {
  useApi,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
  useToast,
  useTranslateStates,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import {
  MAX_QUICK_TRANSLATE_CHARS,
  clearQuickTranslateDraft,
  createTranslateRequestId,
  deriveTranslateMode,
  deriveTranslateStatus,
  formatTranslateError,
  getQuickTranslateDraft,
  getTranslateLanguageDisplayName,
  isRtlTranslateLanguage,
  isTranslatableWebUrl,
  loadPreferredTranslateLang,
  loadRecentTranslateLangs,
  matchForgetfulDomain,
  recordRecentTranslateLang,
  savePreferredTranslateLang,
  setQuickTranslateDraft,
} from '../utils/translate';
import { AnchoredPopover } from './AnchoredPopover';
import { TranslateLanguagePicker } from './TranslateLanguagePicker';
import {
  ariaLabelButtonSelector,
  popoverTriggerSelector,
  usePopoverAnchorRect,
} from './popovers/usePopoverAnchor';

export const TranslatePopover: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { activePopover, setActivePopover } = useOverlayCore();
  const { activeTab, activeTabId, activeWorkspace } = useTabsCore();
  const { translateStates } = useTranslateStates();
  const { showToast } = useToast();
  const { t, lang } = useI18n();

  const isOpen = activePopover === 'translate';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    popoverTriggerSelector('translate'),
    ariaLabelButtonSelector(t('toolbar.translate')),
    '.aether-omnibox',
  ]);

  const tabState = activeTabId ? translateStates[activeTabId] : undefined;
  const tabUrl = activeTab?.url ?? '';
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const matchedForgetfulDomain = useMemo(
    () =>
      isTranslatableWebUrl(tabUrl)
        ? matchForgetfulDomain(tabUrl, settings.shield.forgetfulDomains)
        : null,
    [tabUrl, settings.shield.forgetfulDomains]
  );
  const isBlockedByPolicy = isPrivateMode || Boolean(matchedForgetfulDomain);
  const isWebPage = isTranslatableWebUrl(tabUrl);
  const canTranslatePage = isWebPage && !isBlockedByPolicy && Boolean(activeTabId);

  const pageStatus = deriveTranslateStatus(tabState);
  const isTranslated =
    Boolean(tabState?.translated) || pageStatus === 'translated' || pageStatus === 'partial';
  const isRemoteTranslating = pageStatus === 'translating';

  const [recentLangs, setRecentLangs] = useState<string[]>(() => loadRecentTranslateLangs());
  const [sourceLang, setSourceLang] = useState<string>('auto');
  const [targetLang, setTargetLang] = useState<string>(() =>
    tabState?.targetLang && tabState.translated
      ? tabState.targetLang
      : loadPreferredTranslateLang(lang)
  );
  const [renderMode, setRenderMode] = useState<TranslateRenderMode>(() =>
    deriveTranslateMode(tabState)
  );
  const [localBusy, setLocalBusy] = useState(false);
  const [localError, setLocalError] = useState<{
    errorCode?: TranslateErrorCode;
    error?: string;
  } | null>(null);
  const [modeBusy, setModeBusy] = useState(false);

  const initialDraft = isBlockedByPolicy ? null : getQuickTranslateDraft();
  const [quickSourceLang, setQuickSourceLang] = useState<string>(
    () => initialDraft?.sourceLang || 'auto'
  );
  const [quickTargetLang, setQuickTargetLang] = useState<string>(
    () => initialDraft?.targetLang || loadPreferredTranslateLang(lang)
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
  const lastTabIdRef = useRef<string | null>(activeTabId);

  // Only reset selected page language/mode when switching tabs — never clobber mid-edit on progress ticks.
  useEffect(() => {
    if (lastTabIdRef.current !== activeTabId) {
      lastTabIdRef.current = activeTabId;
      setLocalError(null);
      setSourceLang(tabState?.sourceLang || 'auto');
      setTargetLang(
        tabState?.targetLang && tabState.translated
          ? tabState.targetLang
          : loadPreferredTranslateLang(lang)
      );
      setRenderMode(deriveTranslateMode(tabState));
    }
  }, [activeTabId, tabState, lang]);

  useEffect(() => {
    if (tabState?.mode) {
      setRenderMode(tabState.mode);
    }
  }, [tabState?.mode]);

  useEffect(() => {
    if (isBlockedByPolicy) {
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

  if (!isOpen) return null;

  const isBusy = localBusy || isRemoteTranslating;
  const activeTranslatedLangCode = tabState?.targetLang || targetLang;
  const activeTranslatedLangName = getTranslateLanguageDisplayName(activeTranslatedLangCode);
  const selectedTargetName = getTranslateLanguageDisplayName(targetLang);
  const targetDiffersFromTranslated =
    isTranslated &&
    Boolean(tabState?.targetLang) &&
    tabState!.targetLang.toLowerCase() !== targetLang.toLowerCase();

  const effectiveDetectedLang = tabState?.detectedSourceLang || '';
  const detectedLangName = effectiveDetectedLang
    ? getTranslateLanguageDisplayName(effectiveDetectedLang)
    : '';
  const progressCount = tabState?.count ?? 0;
  const progressTotal = tabState?.totalCount ?? 0;
  const progressRatio =
    progressTotal > 0 ? Math.max(0.05, Math.min(1, progressCount / progressTotal)) : 0;

  const displayedError =
    localError ??
    (pageStatus === 'error'
      ? { errorCode: tabState?.errorCode, error: tabState?.error }
      : null);

  const rememberTargetLang = (code: string) => {
    savePreferredTranslateLang(code, isBlockedByPolicy);
    if (!isBlockedByPolicy) {
      setRecentLangs(recordRecentTranslateLang(code, false));
    }
  };

  const handleSelectTargetLang = (code: string) => {
    setTargetLang(code);
    rememberTargetLang(code);
  };

  const handleSwapPageLanguages = () => {
    const candidateSource = sourceLang !== 'auto' ? sourceLang : effectiveDetectedLang;
    if (!candidateSource || candidateSource.toLowerCase() === targetLang.toLowerCase()) return;
    setSourceLang(targetLang);
    handleSelectTargetLang(candidateSource);
  };

  const handleTranslatePage = async () => {
    if (!activeTabId || !canTranslatePage || isBusy) return;
    const requestedLang = targetLang;
    const requestedMode = renderMode;
    const requestedSource = sourceLang;
    const requestedLangName = getTranslateLanguageDisplayName(requestedLang);
    const requestId = createTranslateRequestId('page');

    setLocalBusy(true);
    setLocalError(null);
    rememberTargetLang(requestedLang);

    try {
      const res = await api.tabs.translateInPlace(activeTabId, requestedLang, {
        mode: requestedMode,
        sourceLang: requestedSource,
        requestId,
      });
      if (!res || res.ok === false || res.status === 'error') {
        const errorCode = res?.errorCode ?? 'unknown';
        const msg = formatTranslateError(errorCode, res?.error, t);
        if (errorCode === 'cancelled') {
          showToast(t('translate.errCancelled'), 'info');
        } else {
          setLocalError({ errorCode, error: res?.error });
          showToast(msg, 'error');
        }
        return;
      }
      if (res.status === 'partial' && res.totalCount && res.totalCount > 0) {
        showToast(
          t('translate.partialStatus', {
            count: res.count ?? 0,
            total: res.totalCount,
          }),
          'info'
        );
      } else if (res.count === 0) {
        setLocalError({ errorCode: 'empty-page' });
        showToast(t('translate.errEmptyPage'), 'info');
      } else {
        showToast(t('ctx.translatePageTo', { lang: requestedLangName }), 'success');
      }
    } catch (err) {
      const fallback = err instanceof Error ? err.message : undefined;
      setLocalError({ errorCode: 'unknown', error: fallback });
      showToast(formatTranslateError('unknown', fallback, t), 'error');
    } finally {
      setLocalBusy(false);
    }
  };

  const handleCancelPage = async () => {
    if (!activeTabId || !api.tabs.translateCancel) return;
    try {
      await api.tabs.translateCancel(activeTabId, tabState?.requestId);
    } catch (err) {
      const fallback = err instanceof Error ? err.message : undefined;
      showToast(formatTranslateError('unknown', fallback, t), 'error');
    }
  };

  const handleRestore = async () => {
    if (!activeTabId || localBusy) return;
    setLocalBusy(true);
    setLocalError(null);
    try {
      const res = await api.tabs.translateRestore(activeTabId);
      if (res && res.ok === false) {
        const msg = formatTranslateError(res.errorCode, res.error, t);
        setLocalError({ errorCode: res.errorCode, error: res.error });
        showToast(msg, 'error');
        return;
      }
      showToast(t('translate.showOriginal'), 'info');
    } catch (err) {
      const fallback = err instanceof Error ? err.message : undefined;
      setLocalError({ errorCode: 'unknown', error: fallback });
      showToast(formatTranslateError('unknown', fallback, t), 'error');
    } finally {
      setLocalBusy(false);
    }
  };

  const handleChangeMode = async (nextMode: TranslateRenderMode) => {
    if (nextMode === renderMode || modeBusy) return;
    setRenderMode(nextMode);
    if (!activeTabId || !isTranslated || !canTranslatePage) return;

    setModeBusy(true);
    setLocalError(null);
    try {
      if (api.tabs.translateSetMode) {
        const res = await api.tabs.translateSetMode(activeTabId, nextMode);
        if (res && res.ok === false) {
          setRenderMode(deriveTranslateMode(tabState));
          const msg = formatTranslateError(res.errorCode, res.error, t);
          setLocalError({ errorCode: res.errorCode, error: res.error });
          showToast(msg, 'error');
        }
      } else {
        await api.tabs.translateInPlace(activeTabId, activeTranslatedLangCode, {
          mode: nextMode,
          sourceLang,
          requestId: createTranslateRequestId('mode'),
        });
      }
    } catch (err) {
      setRenderMode(deriveTranslateMode(tabState));
      const fallback = err instanceof Error ? err.message : undefined;
      setLocalError({ errorCode: 'unknown', error: fallback });
      showToast(formatTranslateError('unknown', fallback, t), 'error');
    } finally {
      setModeBusy(false);
    }
  };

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

  const canSwapPage =
    Boolean(sourceLang !== 'auto' ? sourceLang : effectiveDetectedLang) &&
    (sourceLang !== 'auto' ? sourceLang : effectiveDetectedLang).toLowerCase() !==
      targetLang.toLowerCase();

  const canSwapQuick =
    Boolean(quickSourceLang !== 'auto' ? quickSourceLang : quickDetectedLang) &&
    (quickSourceLang !== 'auto' ? quickSourceLang : quickDetectedLang).toLowerCase() !==
      quickTargetLang.toLowerCase();

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={() => setActivePopover('none')}
      ariaLabel={t('translate.title')}
      anchorRect={anchorRect}
      align="end"
      widthClassName="w-[368px] max-w-[calc(100vw-16px)]"
      closeLabel={t('common.close')}
      icon={
        <div className="w-7 h-7 rounded-r-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
          <Languages className="w-3.5 h-3.5" />
        </div>
      }
      title={t('translate.title')}
    >
      <div className="p-3.5 space-y-3">
        {/* Proactive Privacy / Unsupported Page Banners */}
        {isPrivateMode && (
          <div
            role="status"
            className="flex items-start gap-2.5 px-3 py-2.5 rounded-r-lg bg-[var(--aether-private-bg)] border border-[var(--aether-private-border)] text-[var(--aether-private-fg)] text-[11.5px] leading-snug"
          >
            <EyeOff className="w-4 h-4 shrink-0 mt-0.5" />
            <span>{t('translate.blockedPrivate')}</span>
          </div>
        )}

        {!isPrivateMode && matchedForgetfulDomain && (
          <div
            role="status"
            className="flex items-start gap-2.5 px-3 py-2.5 rounded-r-lg bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[var(--aether-warning-fg)] text-[11.5px] leading-snug"
          >
            <ShieldAlert className="w-4 h-4 shrink-0 mt-0.5" />
            <span>
              {t('translate.blockedForgetfulDomain', { domain: matchedForgetfulDomain })}
            </span>
          </div>
        )}

        {!isBlockedByPolicy && !isWebPage && (
          <div className="flex items-start gap-2 px-3 py-2 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-[11.5px] text-chrome-muted">
            <Info className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0 mt-0.5" />
            <span>{t('translate.unsupportedPage')}</span>
          </div>
        )}

        {/* Live Progress Card */}
        {isRemoteTranslating && (
          <div
            role="status"
            aria-live="polite"
            className="p-3 rounded-r-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shadow-[var(--aether-shadow-rest)] space-y-2"
          >
            <div className="flex items-center justify-between gap-2 text-[11.5px] font-semibold">
              <span className="flex items-center gap-1.5 min-w-0">
                <Loader2 className="w-3.5 h-3.5 animate-spin shrink-0" />
                <span className="truncate tabular-nums">
                  {progressTotal > 0
                    ? t('translate.progress', { count: progressCount, total: progressTotal })
                    : t('translate.progressNoTotal', { count: progressCount })}
                </span>
              </span>
              {detectedLangName && (
                <span className="text-[11px] font-medium opacity-85 shrink-0">
                  {detectedLangName} → {activeTranslatedLangName}
                </span>
              )}
            </div>
            <div className="h-1.5 w-full rounded-full bg-[var(--aether-tonal-surface-high)]/60 overflow-hidden">
              <div
                style={{
                  transform: `scaleX(${progressTotal > 0 ? progressRatio : 0.35})`,
                }}
                className={`h-full w-full origin-left rounded-full bg-[var(--aether-tonal-teal)] transition-transform duration-150 ${
                  progressTotal === 0 ? 'animate-pulse' : ''
                }`}
              />
            </div>
          </div>
        )}

        {/* Translated / Partial Status Card */}
        {!isRemoteTranslating && (pageStatus === 'translated' || pageStatus === 'partial') && (
          <div
            role="status"
            className={`px-3 py-2.5 rounded-r-lg shadow-[var(--aether-shadow-rest)] text-[11.5px] space-y-1 ${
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
            <div className="flex flex-wrap items-center gap-1.5 text-[11px] opacity-90">
              {detectedLangName && (
                <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-surface-lowest)]/55">
                  <span>{detectedLangName}</span>
                  <ArrowRight className="w-2.5 h-2.5" />
                  <span>{activeTranslatedLangName}</span>
                </span>
              )}
              {tabState?.provider && (
                <span className="px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-surface-lowest)]/55">
                  {t('translate.providerLabel', { provider: tabState.provider })}
                </span>
              )}
              {(tabState?.skippedCount ?? 0) > 0 && (
                <span className="px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-surface-lowest)]/55 tabular-nums">
                  {t('translate.skippedNote', { count: tabState?.skippedCount ?? 0 })}
                </span>
              )}
            </div>
          </div>
        )}

        {/* Cancelled Notice */}
        {!isRemoteTranslating && pageStatus === 'cancelled' && !displayedError && (
          <div className="flex items-center gap-2 px-3 py-2 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-[11.5px] text-chrome-muted">
            <Info className="w-3.5 h-3.5 shrink-0" />
            <span>{t('translate.errCancelled')}</span>
          </div>
        )}

        {/* Error Card with Retry */}
        {!isRemoteTranslating && displayedError && (
          <div
            role="alert"
            className="p-3 rounded-r-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] space-y-2"
          >
            <div className="flex items-start gap-2 text-[11.5px] leading-snug">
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
                    onClick={() => void handleTranslatePage()}
                    className="inline-flex items-center gap-1 px-2.5 py-1 rounded-md bg-[var(--aether-tonal-surface-lowest)] text-chrome text-[11px] font-semibold hover:opacity-90 transition-opacity"
                  >
                    <RotateCcw className="w-3 h-3" />
                    <span>{t('translate.retry')}</span>
                  </button>
                </div>
              )}
          </div>
        )}

        {/* Language Pair & Mode Selector */}
        <div className="p-3 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] space-y-2.5">
          <div className="grid grid-cols-1 gap-2">
            <div className="flex items-end gap-1.5">
              <div className="flex-1 min-w-0 space-y-1">
                <label htmlFor="aether-translate-src-lang" className="aether-section-label block">
                  {t('translate.sourceLang')}
                </label>
                <TranslateLanguagePicker
                  id="aether-translate-src-lang"
                  label={t('translate.sourceLang')}
                  value={sourceLang}
                  onChange={setSourceLang}
                  allowAuto
                  detectedCode={effectiveDetectedLang}
                  disabled={!canTranslatePage && !isWebPage}
                  compact
                />
              </div>

              <button
                type="button"
                aria-label={t('translate.swapLanguages')}
                title={t('translate.swapLanguages')}
                disabled={!canSwapPage}
                onClick={handleSwapPageLanguages}
                className="btn-ghost w-8 h-8 rounded-r-md shrink-0 mb-[1px]"
              >
                <ArrowLeftRight className="w-3.5 h-3.5" />
              </button>

              <div className="flex-1 min-w-0 space-y-1">
                <label htmlFor="aether-translate-lang" className="aether-section-label block">
                  {t('translate.targetLang')}
                </label>
                <TranslateLanguagePicker
                  id="aether-translate-lang"
                  label={t('translate.targetLang')}
                  value={targetLang}
                  onChange={handleSelectTargetLang}
                  recentLangs={recentLangs}
                  compact
                />
              </div>
            </div>
          </div>

          {/* Bilingual / Replace Mode Toggle */}
          <div className="space-y-1 pt-0.5">
            <div
              role="group"
              aria-label={t('translate.modeBilingualHint')}
              className="grid grid-cols-2 gap-1 p-0.5 rounded-r-md bg-[var(--aether-tonal-surface)]"
            >
              <button
                type="button"
                aria-pressed={renderMode === 'replace'}
                disabled={modeBusy || isBusy}
                onClick={() => void handleChangeMode('replace')}
                className={`py-1 px-2 rounded-md text-[11.5px] font-semibold transition-colors ${
                  renderMode === 'replace'
                    ? 'bg-tonal-tile text-chrome shadow-[var(--aether-shadow-rest)]'
                    : 'text-chrome-muted hover:text-chrome'
                }`}
              >
                {t('translate.modeReplace')}
              </button>
              <button
                type="button"
                aria-pressed={renderMode === 'bilingual'}
                disabled={modeBusy || isBusy}
                onClick={() => void handleChangeMode('bilingual')}
                className={`py-1 px-2 rounded-md text-[11.5px] font-semibold transition-colors ${
                  renderMode === 'bilingual'
                    ? 'bg-tonal-tile text-chrome shadow-[var(--aether-shadow-rest)]'
                    : 'text-chrome-muted hover:text-chrome'
                }`}
              >
                {t('translate.modeBilingual')}
              </button>
            </div>
            <div className="text-[11px] text-chrome-muted">{t('translate.modeBilingualHint')}</div>
          </div>
        </div>

        {/* Primary Action Buttons */}
        <div className="flex gap-2">
          {isRemoteTranslating ? (
            <>
              <button
                type="button"
                disabled
                className="inline-flex items-center justify-center gap-1.5 flex-1 py-2 rounded-r-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold opacity-75"
              >
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
                {t('translate.translating')}
              </button>
              <button
                type="button"
                onClick={() => void handleCancelPage()}
                className="aether-btn-secondary px-3 py-2 text-[12px] rounded-r-md"
              >
                <X className="w-3.5 h-3.5 text-chrome-muted" />
                {t('translate.cancel')}
              </button>
            </>
          ) : (
            <>
              <button
                type="button"
                disabled={!canTranslatePage || localBusy}
                onClick={() => void handleTranslatePage()}
                className="inline-flex items-center justify-center gap-1.5 flex-1 py-2 rounded-r-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-45"
              >
                {localBusy ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <Languages className="w-3.5 h-3.5" />
                )}
                {localBusy
                  ? t('translate.translating')
                  : targetDiffersFromTranslated
                    ? t('translate.retranslate', { lang: selectedTargetName })
                    : t('translate.translatePage')}
              </button>

              {isTranslated && (
                <button
                  type="button"
                  disabled={localBusy}
                  onClick={() => void handleRestore()}
                  className="aether-btn-secondary px-3 py-2 text-[12px] rounded-r-md"
                >
                  <RotateCcw className="w-3.5 h-3.5 text-chrome-muted" />
                  {t('translate.showOriginal')}
                </button>
              )}
            </>
          )}
        </div>

        {/* Upgraded Quick Text Translation Box */}
        <form
          onSubmit={handleQuickSubmit}
          className="p-3 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] space-y-2"
        >
          <div className="flex items-center justify-between gap-2">
            <div className="aether-section-label">{t('translate.quickBoxTitle')}</div>
            <span className="text-[11px] text-chrome-muted">{t('translate.ctrlEnterHint')}</span>
          </div>

          <div className="flex items-center gap-1.5">
            <TranslateLanguagePicker
              id="aether-quick-src-lang"
              label={`${t('translate.quickBoxTitle')} — ${t('translate.sourceLang')}`}
              value={quickSourceLang}
              onChange={setQuickSourceLang}
              allowAuto
              detectedCode={quickDetectedLang}
              disabled={isBlockedByPolicy}
              compact
            />
            <button
              type="button"
              aria-label={t('translate.swapLanguages')}
              title={t('translate.swapLanguages')}
              disabled={isBlockedByPolicy || !canSwapQuick}
              onClick={handleSwapQuickLanguages}
              className="btn-ghost w-7 h-7 rounded-r-md shrink-0"
            >
              <ArrowLeftRight className="w-3.5 h-3.5" />
            </button>
            <TranslateLanguagePicker
              id="aether-quick-dst-lang"
              label={`${t('translate.quickBoxTitle')} — ${t('translate.targetLang')}`}
              value={quickTargetLang}
              onChange={(code) => {
                setQuickTargetLang(code);
                rememberTargetLang(code);
              }}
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
              onChange={(e) => setQuickInput(e.target.value)}
              onKeyDown={(e) => {
                if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') {
                  e.preventDefault();
                  void runQuickTranslate();
                }
              }}
              placeholder={t('translate.quickPlaceholder')}
              aria-label={t('translate.quickPlaceholder')}
              className="aether-input w-full resize-none px-2.5 py-2 pe-7 text-[12px] leading-relaxed disabled:opacity-45"
            />
            {quickInput && !isBlockedByPolicy && (
              <button
                type="button"
                aria-label={t('common.clear')}
                title={t('common.clear')}
                onClick={handleClearQuick}
                className="absolute top-1.5 end-1.5 p-0.5 rounded-md text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] transition-colors"
              >
                <X className="w-3 h-3" />
              </button>
            )}
          </div>

          <div className="flex items-center justify-between gap-2">
            <span
              className={`font-mono text-[11px] tabular-nums ${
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
              className="aether-btn-secondary shrink-0 px-3 py-1.5 text-[11.5px] rounded-r-md"
            >
              {quickBusy && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
              <span>{t('translate.translateBtn')}</span>
            </button>
          </div>

          {quickError && (
            <div
              role="alert"
              className="flex items-start justify-between gap-2 px-2.5 py-2 rounded-r-md bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[11.5px]"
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
                  onClick={() => void runQuickTranslate()}
                  className="shrink-0 underline font-semibold hover:opacity-80"
                >
                  {t('translate.retry')}
                </button>
              )}
            </div>
          )}

          {quickResult && (
            <div className="rounded-r-md bg-[var(--aether-tonal-surface)]/75 overflow-hidden">
              <div className="flex items-center justify-between gap-1 px-2 py-1 border-b border-[var(--aether-border)]/60">
                <div className="flex items-center gap-1.5 min-w-0 text-[11px] text-chrome-muted">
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
                    onClick={() => void handleCopyQuickResult()}
                    className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md hover:bg-[var(--aether-tonal-surface-high)] text-[11px] text-chrome-muted hover:text-chrome transition-colors"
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
                    onClick={handleClearQuick}
                    className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md hover:bg-[var(--aether-tonal-surface-high)] text-[11px] text-chrome-muted hover:text-chrome transition-colors"
                  >
                    <X className="w-3 h-3" />
                    <span>{t('common.clear')}</span>
                  </button>
                </div>
              </div>
              {quickTruncated && (
                <div className="px-2.5 py-1 bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-[11px]">
                  {t('translate.quickTruncated')}
                </div>
              )}
              <div
                dir={isRtlTranslateLanguage(quickTargetLang) ? 'rtl' : 'auto'}
                className="p-2.5 max-h-36 overflow-y-auto text-[12px] text-chrome select-text whitespace-pre-wrap break-words leading-relaxed"
              >
                {quickResult}
              </div>
            </div>
          )}
        </form>

        <div className="flex items-start gap-2 px-3 py-2 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-[11px] text-chrome-muted leading-snug">
          <Info className="w-3.5 h-3.5 text-chrome-muted shrink-0 mt-0.5" />
          <span>{t('translate.externalDisclosure')}</span>
        </div>
      </div>
    </AnchoredPopover>
  );
};
