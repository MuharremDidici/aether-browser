import React, { useRef, useState } from 'react';
import { CheckCircle2, Languages, Loader2, RotateCcw, X } from 'lucide-react';
import { useOverlay, useTabsCore, useToast, useTranslateStates } from '../store/useBrowserStore';
import { aetherExtras } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { TRANSLATE_TARGET_LANGUAGES } from '../i18n/types';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { isInternalUrl } from '../utils/format';

export const TranslatePopover: React.FC = () => {
  const { activePopover, setActivePopover } = useOverlay();
  const { activeTab, activeTabId } = useTabsCore();
  const { translateStates } = useTranslateStates();
  const { showToast } = useToast();
  const { t, lang } = useI18n();
  const dialogRef = useRef<HTMLDivElement>(null);

  const [targetLang, setTargetLang] = useState<string>(lang);
  const [busy, setBusy] = useState(false);
  const [quickInput, setQuickInput] = useState('');
  const [quickResult, setQuickResult] = useState('');
  const [quickBusy, setQuickBusy] = useState(false);

  useFocusTrap(activePopover === 'translate', dialogRef, {
    onEscape: () => setActivePopover('none'),
  });

  if (activePopover !== 'translate') return null;

  const tabState = activeTabId ? translateStates[activeTabId] : undefined;
  const isTranslated = Boolean(tabState?.translated);
  const isWebPage = Boolean(activeTab && !isInternalUrl(activeTab.url));

  const targetLangName =
    TRANSLATE_TARGET_LANGUAGES.find((l) => l.code === (tabState?.targetLang || targetLang))
      ?.name ?? targetLang;

  const handleTranslatePage = async () => {
    if (!activeTabId || !isWebPage) return;
    setBusy(true);
    try {
      await aetherExtras.translateInPlace(activeTabId, targetLang);
      showToast(t('ctx.translatePageTo', { lang: targetLangName }), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const handleRestore = async () => {
    if (!activeTabId) return;
    setBusy(true);
    try {
      await aetherExtras.translateRestore(activeTabId);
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
    if (!text) return;
    setQuickBusy(true);
    try {
      const res = await aetherExtras.translateText(text, targetLang);
      setQuickResult(res.translatedText ?? '');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setQuickBusy(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50" onClick={() => setActivePopover('none')}>
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('translate.title')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover fixed top-[calc(var(--aether-chrome-top)+2px)] right-2 sm:right-20 w-80 max-w-[calc(100vw-16px)] rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3.5"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Languages className="w-4 h-4 text-accent" />
            <span className="text-[14px] font-semibold">{t('translate.title')}</span>
          </div>
          <button
            type="button"
            aria-label={t('common.close')}
            onClick={() => setActivePopover('none')}
            className="p-1 rounded hover:bg-chrome-hover text-chrome-muted"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>

        {/* Status badge when translated */}
        {isTranslated && (
          <div className="flex items-center gap-2 px-3 py-2 rounded-xl bg-[var(--aether-success-bg)] border border-emerald-500/40 text-[var(--aether-success-fg)] text-[11px] font-medium">
            <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
            <span>
              {t('translate.translatedStatus', {
                lang: targetLangName,
                count: tabState?.count ?? 0,
              })}
            </span>
          </div>
        )}

        {/* Target Language Selector (12 languages) */}
        <div className="space-y-1.5">
          <label className="text-[11px] font-medium text-chrome-muted">
            {t('translate.targetLang')}
          </label>
          <select
            value={targetLang}
            onChange={(e) => setTargetLang(e.target.value)}
            className="w-full px-3 py-2 rounded-xl bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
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
            onClick={handleTranslatePage}
            className="flex-1 flex items-center justify-center gap-1.5 py-2 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90 disabled:opacity-40"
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
              onClick={handleRestore}
              className="flex items-center justify-center gap-1 px-3 py-2 rounded-xl bg-chrome-elevated border border-chrome hover:bg-chrome-hover text-[12px] font-medium"
            >
              <RotateCcw className="w-3.5 h-3.5" />
              {t('translate.showOriginal')}
            </button>
          )}
        </div>

        {/* Quick Single-Text Translation Box */}
        <form onSubmit={handleQuickTranslate} className="pt-2.5 border-t border-chrome space-y-2">
          <div className="text-[11px] font-semibold uppercase tracking-wider text-chrome-muted">
            {t('translate.quickBoxTitle')}
          </div>
          <div className="flex gap-1.5">
            <input
              value={quickInput}
              onChange={(e) => setQuickInput(e.target.value)}
              placeholder={t('translate.quickPlaceholder')}
              className="flex-1 min-w-0 px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
            />
            <button
              type="submit"
              disabled={quickBusy || !quickInput.trim()}
              className="shrink-0 px-3 py-1.5 rounded-lg bg-chrome-elevated hover:bg-chrome-hover border border-chrome text-[11px] font-medium disabled:opacity-40"
            >
              {t('translate.translateBtn')}
            </button>
          </div>
          {quickResult && (
            <div className="p-2.5 rounded-xl bg-chrome-bg border border-chrome text-[12px] text-chrome select-text">
              {quickResult}
            </div>
          )}
        </form>
      </div>
    </div>
  );
};
