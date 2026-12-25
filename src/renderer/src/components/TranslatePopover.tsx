import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowLeftRight,
  Info,
  Languages,
  Loader2,
  RotateCcw,
  X,
} from 'lucide-react';
import type { TranslateErrorCode, TranslateRenderMode } from '@shared/types';
import {
  useActiveTab,
  useApi,
  usePopoverState,
  useSettingsCore,
  useToast,
  useTranslateStates,
  useWorkspaceSummary,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import {
  createTranslateRequestId,
  deriveTranslateMode,
  deriveTranslateStatus,
  formatTranslateError,
  getTranslateLanguageDisplayName,
  isTranslatableWebUrl,
  loadPreferredTranslateLang,
  loadRecentTranslateLangs,
  matchForgetfulDomain,
  recordRecentTranslateLang,
  savePreferredTranslateLang,
} from '../utils/translate';
import { AnchoredPopover } from './AnchoredPopover';
import {
  QuickTranslateBox,
  TranslateStatusBanners,
  useQuickTranslate,
} from './QuickTranslateBox';
import { TranslateLanguagePicker } from './TranslateLanguagePicker';
import {
  ariaLabelButtonSelector,
  popoverTriggerSelector,
  usePopoverAnchorRect,
} from './popovers/usePopoverAnchor';

export const TranslatePopover: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { activePopover, setActivePopover } = usePopoverState();
  const { activeTab, activeTabId } = useActiveTab();
  const { activeWorkspace } = useWorkspaceSummary();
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
  const lastTabIdRef = useRef<string | null>(activeTabId);

  const rememberTargetLang = (code: string) => {
    savePreferredTranslateLang(code, isBlockedByPolicy);
    if (!isBlockedByPolicy) {
      setRecentLangs(recordRecentTranslateLang(code, false));
    }
  };

  const quick = useQuickTranslate({
    api,
    activeTabId,
    isOpen,
    isBlockedByPolicy,
    defaultTargetLang: loadPreferredTranslateLang(lang),
    rememberTargetLang,
    showToast,
    t,
  });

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

  const canSwapPage =
    Boolean(sourceLang !== 'auto' ? sourceLang : effectiveDetectedLang) &&
    (sourceLang !== 'auto' ? sourceLang : effectiveDetectedLang).toLowerCase() !==
      targetLang.toLowerCase();

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={() => setActivePopover('none')}
      ariaLabel={t('translate.title')}
      anchorRect={anchorRect}
      align="end"
      size="md"
      closeLabel={t('common.close')}
      icon={
        <div className="w-7 h-7 rounded-ae-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
          <Languages className="w-3.5 h-3.5" />
        </div>
      }
      title={t('translate.title')}
    >
      <div className="p-3.5 space-y-3">
        <TranslateStatusBanners
          isPrivateMode={isPrivateMode}
          matchedForgetfulDomain={matchedForgetfulDomain}
          isBlockedByPolicy={isBlockedByPolicy}
          isWebPage={isWebPage}
          isRemoteTranslating={isRemoteTranslating}
          pageStatus={pageStatus}
          progressCount={progressCount}
          progressTotal={progressTotal}
          progressRatio={progressRatio}
          detectedLangName={detectedLangName}
          activeTranslatedLangName={activeTranslatedLangName}
          provider={tabState?.provider}
          skippedCount={tabState?.skippedCount}
          displayedError={displayedError}
          canTranslatePage={canTranslatePage}
          onRetry={() => void handleTranslatePage()}
          t={t}
        />

        {/* Language Pair & Mode Selector */}
        <div className="p-3 rounded-ae-lg bg-tonal-tile shadow-ae-rest space-y-2.5">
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
                className="btn-ghost w-8 h-8 rounded-ae-md shrink-0 mb-[1px]"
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
              className="grid grid-cols-2 gap-1 p-0.5 rounded-ae-md bg-[var(--aether-tonal-surface)]"
            >
              <button
                type="button"
                aria-pressed={renderMode === 'replace'}
                disabled={modeBusy || isBusy}
                onClick={() => void handleChangeMode('replace')}
                className={`py-1 px-2 rounded-ae-md text-micro font-semibold transition-colors ${
                  renderMode === 'replace'
                    ? 'bg-tonal-tile text-chrome shadow-ae-rest'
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
                className={`py-1 px-2 rounded-ae-md text-micro font-semibold transition-colors ${
                  renderMode === 'bilingual'
                    ? 'bg-tonal-tile text-chrome shadow-ae-rest'
                    : 'text-chrome-muted hover:text-chrome'
                }`}
              >
                {t('translate.modeBilingual')}
              </button>
            </div>
            <div className="text-micro text-chrome-muted">{t('translate.modeBilingualHint')}</div>
          </div>
        </div>

        {/* Primary Action Buttons */}
        <div className="flex gap-2">
          {isRemoteTranslating ? (
            <>
              <button
                type="button"
                disabled
                className="inline-flex items-center justify-center gap-1.5 flex-1 py-2 rounded-ae-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold opacity-75"
              >
                <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
                {t('translate.translating')}
              </button>
              <button
                type="button"
                onClick={() => void handleCancelPage()}
                className="aether-btn-secondary px-3 py-2 text-caption rounded-ae-md"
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
                className="inline-flex items-center justify-center gap-1.5 flex-1 py-2 rounded-ae-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold hover:opacity-95 disabled:opacity-45"
              >
                {localBusy ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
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
                  className="aether-btn-secondary px-3 py-2 text-caption rounded-ae-md"
                >
                  <RotateCcw className="w-3.5 h-3.5 text-chrome-muted" />
                  {t('translate.showOriginal')}
                </button>
              )}
            </>
          )}
        </div>

        <QuickTranslateBox
          quickTextareaRef={quick.quickTextareaRef}
          quickSourceLang={quick.quickSourceLang}
          quickTargetLang={quick.quickTargetLang}
          quickDetectedLang={quick.quickDetectedLang}
          quickInput={quick.quickInput}
          quickResult={quick.quickResult}
          quickCached={quick.quickCached}
          quickProvider={quick.quickProvider}
          quickTruncated={quick.quickTruncated}
          quickBusy={quick.quickBusy}
          quickError={quick.quickError}
          copiedQuick={quick.copiedQuick}
          isBlockedByPolicy={isBlockedByPolicy}
          canSwapQuick={quick.canSwapQuick}
          recentLangs={recentLangs}
          onSubmit={quick.handleQuickSubmit}
          onChangeSourceLang={quick.setQuickSourceLang}
          onSwapLanguages={quick.handleSwapQuickLanguages}
          onChangeTargetLang={(code) => {
            quick.setQuickTargetLang(code);
            rememberTargetLang(code);
          }}
          onChangeInput={quick.setQuickInput}
          onRunQuickTranslate={() => void quick.runQuickTranslate()}
          onClearQuick={quick.handleClearQuick}
          onCopyQuickResult={() => void quick.handleCopyQuickResult()}
          t={t}
        />

        <div className="flex items-start gap-2 px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-micro text-chrome-muted leading-snug">
          <Info className="w-3.5 h-3.5 text-chrome-muted shrink-0 mt-0.5" />
          <span>{t('translate.externalDisclosure')}</span>
        </div>
      </div>
    </AnchoredPopover>
  );
};
