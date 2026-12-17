import React, { useEffect, useRef, useState } from 'react';
import {
  Check,
  CheckCircle2,
  Copy,
  Info,
  Languages,
  Loader2,
  RotateCcw,
  X,
} from 'lucide-react';
import {
  useApi,
  useOverlayCore,
  useTabsCore,
  useToast,
  useTranslateStates,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { TRANSLATE_TARGET_LANGUAGES } from '../i18n/types';
import { isInternalUrl } from '../utils/format';
import { AnchoredPopover } from './AnchoredPopover';
import { ariaLabelButtonSelector, usePopoverAnchorRect } from './popovers/usePopoverAnchor';

export const TranslatePopover: React.FC = () => {
  const api = useApi();
  const { activePopover, setActivePopover } = useOverlayCore();
  const { activeTab, activeTabId } = useTabsCore();
  const { translateStates } = useTranslateStates();
  const { showToast } = useToast();
  const { t, lang } = useI18n();

  const isOpen = activePopover === 'translate';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    ariaLabelButtonSelector(t('toolbar.translate')),
    '.aether-omnibox',
  ]);

  const tabState = activeTabId ? translateStates[activeTabId] : undefined;
  const [targetLang, setTargetLang] = useState<string>(() => tabState?.targetLang || lang);
  const [busy, setBusy] = useState(false);
  const [quickInput, setQuickInput] = useState('');
  const [quickResult, setQuickResult] = useState('');
  const [quickBusy, setQuickBusy] = useState(false);
  const [copiedQuick, setCopiedQuick] = useState(false);
  const copyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    setTargetLang(tabState?.targetLang || lang);
  }, [activeTabId, tabState?.targetLang, lang]);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  if (!isOpen) return null;

  const isTranslated = Boolean(tabState?.translated);
  const isWebPage = Boolean(activeTab && !isInternalUrl(activeTab.url));

  const getLangName = (code: string) =>
    TRANSLATE_TARGET_LANGUAGES.find((l) => l.code === code)?.name ?? code;

  const activeTranslatedLangName = getLangName(tabState?.targetLang || targetLang);

  const handleTranslatePage = async () => {
    if (!activeTabId || !isWebPage || busy) return;
    const requestedLang = targetLang;
    const requestedLangName = getLangName(requestedLang);
    setBusy(true);
    try {
      const res = await api.tabs.translateInPlace(activeTabId, requestedLang);
      if (res && res.ok === false) {
        showToast(t('common.actionFailed'), 'error');
        return;
      }
      showToast(t('ctx.translatePageTo', { lang: requestedLangName }), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const handleRestore = async () => {
    if (!activeTabId || busy) return;
    setBusy(true);
    try {
      await api.tabs.translateRestore(activeTabId);
      showToast(t('translate.showOriginal'), 'info');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const handleQuickTranslate = async (e: React.FormEvent) => {
    e.preventDefault();
    const text = quickInput.trim();
    if (!text || quickBusy) return;
    setQuickBusy(true);
    setCopiedQuick(false);
    try {
      const res = await api.tabs.translateText(text, targetLang);
      setQuickResult(res.translatedText ?? '');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setQuickBusy(false);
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

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={() => setActivePopover('none')}
      ariaLabel={t('translate.title')}
      anchorRect={anchorRect}
      align="end"
      widthClassName="w-[336px] max-w-[calc(100vw-16px)]"
      closeLabel={t('common.close')}
      icon={
        <div className="w-7 h-7 rounded-[10px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
          <Languages className="w-3.5 h-3.5" />
        </div>
      }
      title={t('translate.title')}
    >
      <div className="p-3.5 space-y-3">
        {!isWebPage && (
          <div className="flex items-center gap-2 px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11.5px] text-chrome-muted">
            <Info className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
            <span>{t('siteInfo.internal')}</span>
          </div>
        )}

        {/* Status badge when translated */}
        {isTranslated && (
          <div className="flex items-center gap-2 px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shadow-[var(--aether-shadow-rest)] text-[11.5px] font-semibold">
            <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
            <span>
              {t('translate.translatedStatus', {
                lang: activeTranslatedLangName,
                count: tabState?.count ?? 0,
              })}
            </span>
          </div>
        )}

        {/* Target Language Selector (12 languages) */}
        <div className="p-3 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] space-y-1.5">
          <label htmlFor="aether-translate-lang" className="aether-section-label block">
            {t('translate.targetLang')}
          </label>
          <select
            id="aether-translate-lang"
            value={targetLang}
            onChange={(e) => setTargetLang(e.target.value)}
            className="aether-input w-full px-3 py-2 text-[12px]"
          >
            {TRANSLATE_TARGET_LANGUAGES.map((l) => (
              <option key={l.code} value={l.code}>
                {l.name} ({l.code})
              </option>
            ))}
          </select>
        </div>

        {/* Primary Action Buttons */}
        <div className="flex gap-2">
          <button
            type="button"
            disabled={!isWebPage || busy}
            onClick={() => void handleTranslatePage()}
            className="inline-flex items-center justify-center gap-1.5 flex-1 py-2 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-45"
          >
            {busy ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Languages className="w-3.5 h-3.5" />
            )}
            {busy ? t('translate.translating') : t('translate.translatePage')}
          </button>

          {isTranslated && (
            <button
              type="button"
              disabled={busy}
              onClick={() => void handleRestore()}
              className="aether-btn-secondary px-3 py-2 text-[12px] rounded-[10px]"
            >
              <RotateCcw className="w-3.5 h-3.5 text-chrome-muted" />
              {t('translate.showOriginal')}
            </button>
          )}
        </div>

        {/* Quick Single-Text Translation Box */}
        <form
          onSubmit={(e) => void handleQuickTranslate(e)}
          className="p-3 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] space-y-2"
        >
          <div className="aether-section-label">{t('translate.quickBoxTitle')}</div>
          <div className="flex gap-1.5">
            <input
              value={quickInput}
              onChange={(e) => setQuickInput(e.target.value)}
              placeholder={t('translate.quickPlaceholder')}
              aria-label={t('translate.quickPlaceholder')}
              className="aether-input flex-1 min-w-0 px-2.5 py-1.5 text-[12px]"
            />
            <button
              type="submit"
              disabled={quickBusy || !quickInput.trim()}
              className="aether-btn-secondary shrink-0 px-3 py-1.5 text-[11.5px] rounded-[10px]"
            >
              {quickBusy && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
              <span>{t('translate.translateBtn')}</span>
            </button>
          </div>
          {quickResult && (
            <div className="rounded-[10px] bg-[var(--aether-tonal-surface)]/75 overflow-hidden">
              <div className="flex items-center justify-end gap-1 px-2 py-1 border-b border-[var(--aether-border)]/60">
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
                  onClick={() => {
                    setQuickResult('');
                    setQuickInput('');
                  }}
                  className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md hover:bg-[var(--aether-tonal-surface-high)] text-[11px] text-chrome-muted hover:text-chrome transition-colors"
                >
                  <X className="w-3 h-3" />
                  <span>{t('common.clear')}</span>
                </button>
              </div>
              <div className="p-2.5 max-h-32 overflow-y-auto text-[12px] text-chrome select-text whitespace-pre-wrap break-words leading-relaxed">
                {quickResult}
              </div>
            </div>
          )}
        </form>

        <div className="flex items-start gap-2 px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[10.5px] text-chrome-muted leading-snug">
          <Info className="w-3.5 h-3.5 text-chrome-muted shrink-0 mt-0.5" />
          <span>{t('translate.externalDisclosure')}</span>
        </div>
      </div>
    </AnchoredPopover>
  );
};
