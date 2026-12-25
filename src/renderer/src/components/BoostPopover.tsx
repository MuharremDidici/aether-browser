import React, { useEffect, useRef, useState } from 'react';
import { Contrast, EyeOff, Info, Moon, RotateCcw, Sun, Type, Wand2 } from 'lucide-react';
import {
  isCapabilityEnabled,
  useActiveTab,
  useApi,
  useBoosts,
  useCapabilities,
  usePopoverState,
  useToast,
} from '../store/useBrowserStore';
import {
  DEFAULT_BOOST_CONFIG,
  normalizeBoostConfig,
  sanitizeBoostFontFamily,
  sanitizeBoostSelector,
  type SiteBoostConfig,
} from '../services/aetherClient';
import { useI18n } from '../i18n';
import { useLatestRef } from '../hooks/useLatestRef';
import { fireAndForgetIpc } from '../utils/ipcHelpers';
import { logIgnoredError } from '../utils/logIgnoredError';
import { AnchoredPopover } from './AnchoredPopover';
import { BoostAiAndCssSections, BoostZapperSection } from './BoostPopoverSections';
import { ToggleSwitch } from './ToggleSwitch';
import { ariaLabelButtonSelector, usePopoverAnchorRect } from './popovers/usePopoverAnchor';

const MAX_BOOST_IMPORT_BYTES = 256 * 1024;

const BOOST_FONT_OPTIONS: ReadonlyArray<{ value: string; label?: string; labelKey?: string }> = [
  { value: '', labelKey: 'boost.fontDefault' },
  { value: 'Inter, system-ui, sans-serif', label: 'Inter / System Sans' },
  { value: 'Georgia, Cambria, serif', label: 'Georgia / Serif' },
  { value: '"JetBrains Mono", ui-monospace, monospace', label: 'JetBrains Mono' },
  { value: '"OpenDyslexic", "Comic Sans MS", sans-serif', label: 'OpenDyslexic' },
];

function getOriginSafe(url?: string): string {
  if (!url || url.startsWith('aether://')) return '';
  try {
    return new URL(url).origin;
  } catch {
    return '';
  }
}

export const BoostPopover: React.FC = () => {
  const api = useApi();
  const { boosts, updateSiteBoost, resetSiteBoost } = useBoosts();
  const { activeTab, activeTabId } = useActiveTab();
  const { activePopover, setActivePopover } = usePopoverState();
  const capabilities = useCapabilities();
  const { showToast } = useToast();
  const { t } = useI18n();

  const isOpen = activePopover === 'boost';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    ariaLabelButtonSelector(t('boost.title')),
    '.aether-omnibox',
  ]);

  const origin = getOriginSafe(activeTab?.url);
  const current: SiteBoostConfig = (origin && boosts[origin]) || DEFAULT_BOOST_CONFIG;
  const aiBoostEnabled = isCapabilityEnabled(capabilities, 'aiAssist');

  const [cssDraft, setCssDraft] = useState(current.customCss);
  const [zapperActive, setZapperActive] = useState(false);
  const [selectorInput, setSelectorInput] = useState('');
  const [aiPrompt, setAiPrompt] = useState('');
  const [generatingAi, setGeneratingAi] = useState(false);
  const cssTimerRef = useRef<number | null>(null);
  const cssTextareaRef = useRef<HTMLTextAreaElement>(null);
  const importInputRef = useRef<HTMLInputElement>(null);
  const prevOriginRef = useRef(origin);
  const prevTabIdRef = useRef(activeTabId);
  const pendingCssRef = useRef<{
    origin: string;
    config: SiteBoostConfig;
    tabId: string | null;
  } | null>(null);
  const updateSiteBoostRef = useLatestRef(updateSiteBoost);
  const currentRef = useLatestRef(current);
  const zapperActiveRef = useLatestRef(zapperActive);
  const activeTabIdRef = useLatestRef(activeTabId);

  useEffect(() => {
    const unsub = api.on.zapperSelected?.((payload) => {
      if (payload.stopped) {
        setZapperActive(false);
      }
      if (payload.origin && payload.origin === origin && payload.selector) {
        const cur = currentRef.current;
        const existing = cur.hiddenSelectors ?? [];
        if (!existing.includes(payload.selector)) {
          const nextSelectors = payload.config?.hiddenSelectors
            ? Array.from(new Set([...existing, ...payload.config.hiddenSelectors]))
            : [...existing, payload.selector];
          fireAndForgetIpc(
            updateSiteBoostRef.current(
              origin,
              {
                ...cur,
                ...(payload.config ?? {}),
                enabled: true,
                hiddenSelectors: nextSelectors,
              },
              activeTabId
            ),
            { label: 'BoostPopover.zapperSelected' }
          );
        }
      }
    });
    return () => {
      unsub?.();
    };
  }, [api, origin, activeTabId, currentRef, updateSiteBoostRef]);

  useEffect(() => {
    const originChanged = prevOriginRef.current !== origin;
    const prevTabId = prevTabIdRef.current;
    prevOriginRef.current = origin;
    prevTabIdRef.current = activeTabId;
    if (originChanged && zapperActiveRef.current) {
      fireAndForgetIpc(api.boosts.stopZapper?.(prevTabId ?? undefined), {
        label: 'BoostPopover.stopZapperOriginChange',
      });
      setZapperActive(false);
    }
    if (!originChanged) {
      if (
        cssTimerRef.current !== null ||
        pendingCssRef.current !== null ||
        (cssTextareaRef.current && document.activeElement === cssTextareaRef.current)
      ) {
        return;
      }
    }
    setCssDraft(current.customCss);
  }, [api, origin, activeTabId, current.customCss, zapperActiveRef]);

  useEffect(() => {
    return () => {
      if (zapperActiveRef.current) {
        fireAndForgetIpc(api.boosts.stopZapper?.(activeTabIdRef.current ?? undefined), {
          label: 'BoostPopover.stopZapperUnmount',
        });
      }
      if (cssTimerRef.current !== null) {
        window.clearTimeout(cssTimerRef.current);
        cssTimerRef.current = null;
      }
      if (pendingCssRef.current) {
        const pending = pendingCssRef.current;
        pendingCssRef.current = null;
        void updateSiteBoostRef
          .current(pending.origin, pending.config, pending.tabId)
          .catch((err) => logIgnoredError('BoostPopover.flushPendingCss', err));
      }
    };
  }, [api, zapperActiveRef, activeTabIdRef, updateSiteBoostRef]);

  if (!isOpen) return null;

  const isDisabled = !origin;

  const patchBoost = (patch: Partial<SiteBoostConfig>) => {
    if (!origin) return;
    if (cssTimerRef.current !== null) {
      window.clearTimeout(cssTimerRef.current);
      cssTimerRef.current = null;
    }
    pendingCssRef.current = null;
    fireAndForgetIpc(
      updateSiteBoost(origin, { ...current, customCss: cssDraft, ...patch }, activeTabId),
      { label: 'BoostPopover.patchBoost' }
    );
  };

  const applyPreset = (preset: 'dark' | 'warm' | 'focus') => {
    if (!origin) return;
    if (preset === 'dark') {
      patchBoost({ forceDark: true, sepiaTint: false, grayscale: false });
    } else if (preset === 'warm') {
      patchBoost({ forceDark: false, sepiaTint: true, grayscale: false, fontScale: 110 });
    } else {
      patchBoost({ grayscale: true, hideImages: true, fontScale: 115 });
    }
  };

  const handleCssChange = (nextCss: string) => {
    setCssDraft(nextCss);
    if (!origin) return;
    const nextConfig: SiteBoostConfig = { ...current, customCss: nextCss };
    pendingCssRef.current = { origin, config: nextConfig, tabId: activeTabId };
    if (cssTimerRef.current !== null) window.clearTimeout(cssTimerRef.current);
    cssTimerRef.current = window.setTimeout(() => {
      cssTimerRef.current = null;
      pendingCssRef.current = null;
      fireAndForgetIpc(updateSiteBoost(origin, nextConfig, activeTabId), {
        label: 'BoostPopover.updateCssDraft',
      });
    }, 200);
  };

  const handleReset = async () => {
    if (!origin) return;
    if (cssTimerRef.current !== null) {
      window.clearTimeout(cssTimerRef.current);
      cssTimerRef.current = null;
    }
    pendingCssRef.current = null;
    try {
      await resetSiteBoost(origin, activeTabId);
      setCssDraft('');
      setZapperActive(false);
      showToast(t('boost.reset'), 'info');
    } catch {
      // store already handles error toast & rollback
    }
  };

  const hiddenSelectors = current.hiddenSelectors ?? [];

  const handleToggleZapper = () => {
    if (!origin) return;
    const next = !zapperActive;
    setZapperActive(next);
    if (next) {
      fireAndForgetIpc(api.boosts.startZapper?.(activeTabId ?? undefined), {
        label: 'BoostPopover.startZapper',
        onError: () => setZapperActive(false),
        notify: (msg, tone) => showToast(msg, tone),
        errorMessage: t('common.actionFailed'),
      });
    } else {
      fireAndForgetIpc(api.boosts.stopZapper?.(activeTabId ?? undefined), {
        label: 'BoostPopover.stopZapper',
      });
    }
    if (typeof window !== 'undefined') {
      window.dispatchEvent(
        new CustomEvent('aether:boost-zapper-toggle', {
          detail: { origin, tabId: activeTabId, active: next },
        })
      );
    }
  };

  const handleAddHiddenSelector = (rawSelector: string) => {
    if (!origin) return;
    const clean = sanitizeBoostSelector(rawSelector);
    if (!clean) {
      showToast(t('common.actionFailed'), 'error');
      return;
    }
    if (hiddenSelectors.includes(clean)) {
      setSelectorInput('');
      return;
    }
    patchBoost({ hiddenSelectors: [...hiddenSelectors, clean] });
    setSelectorInput('');
  };

  const handleRemoveHiddenSelector = (selector: string) => {
    if (!origin) return;
    patchBoost({ hiddenSelectors: hiddenSelectors.filter((s) => s !== selector) });
  };

  const handleClearHiddenSelectors = () => {
    if (!origin) return;
    patchBoost({ hiddenSelectors: [] });
  };

  const handleFontFamilyChange = (rawFont: string) => {
    if (!origin) return;
    const clean = sanitizeBoostFontFamily(rawFont);
    patchBoost({ fontFamily: clean || null });
  };

  const handleExportBoost = () => {
    if (!origin) return;
    const payload = {
      version: 2,
      ...normalizeBoostConfig(origin, { ...current, customCss: cssDraft }),
    };
    const blob = new Blob([JSON.stringify(payload, null, 2)], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    let hostSlug = 'site';
    try {
      hostSlug = new URL(origin).hostname.replace(/[^a-z0-9.-]/gi, '_');
    } catch {
      hostSlug = 'site';
    }
    a.href = url;
    a.download = `${hostSlug}.aetherboost`;
    a.click();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  };

  const handleImportBoostFile = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file || !origin) return;
    if (file.size > MAX_BOOST_IMPORT_BYTES) {
      showToast(t('common.actionFailed'), 'error');
      return;
    }
    try {
      const text = await file.text();
      if (text.length > MAX_BOOST_IMPORT_BYTES) {
        showToast(t('common.actionFailed'), 'error');
        return;
      }
      const parsed: unknown = JSON.parse(text);
      if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
        throw new Error('Invalid .aetherboost');
      }
      const normalized = normalizeBoostConfig(origin, parsed as Partial<SiteBoostConfig>);
      setCssDraft(normalized.customCss);
      await updateSiteBoost(origin, normalized, activeTabId);
      showToast(t('common.save'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleGenerateAiBoost = async () => {
    if (!origin || !aiBoostEnabled || generatingAi || !aiPrompt.trim()) return;
    if (typeof api.pilot?.generateBoost !== 'function') return;
    setGeneratingAi(true);
    try {
      const res = await api.pilot.generateBoost(origin, aiPrompt.trim());
      if (res.ok && res.css) {
        const combinedCss = cssDraft.trim() ? `${cssDraft.trim()}\n${res.css}` : res.css;
        setCssDraft(combinedCss);
        patchBoost({ customCss: combinedCss });
        setAiPrompt('');
      } else {
        showToast(res.error || t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setGeneratingAi(false);
    }
  };

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={() => setActivePopover('none')}
      ariaLabel={t('boost.title')}
      anchorRect={anchorRect}
      align="end"
      size="sm"
      closeLabel={t('common.close')}
      icon={
        <div className="w-7 h-7 rounded-ae-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
          <Wand2 className="w-3.5 h-3.5" />
        </div>
      }
      title={t('boost.title')}
      subtitle={<span className="font-mono">{origin || 'aether://'}</span>}
      footer={
        <button
          type="button"
          disabled={isDisabled}
          onClick={() => void handleReset()}
          className="aether-btn-secondary w-full py-1.5 text-caption rounded-ae-md"
        >
          <RotateCcw className="w-3.5 h-3.5 text-chrome-muted" />
          {t('boost.reset')}
        </button>
      }
    >
      <div className="p-3.5 space-y-2.5">
        {isDisabled && (
          <div className="flex items-center gap-2 px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-caption text-chrome-muted">
            <Info className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
            <span>{t('siteInfo.internal')}</span>
          </div>
        )}

        <div className={`space-y-1.5 ${isDisabled ? 'opacity-45 pointer-events-none' : ''}`}>
          <div className="aether-section-label">{t('boost.presets')}</div>
          <div className="grid grid-cols-3 gap-1.5">
            <button
              type="button"
              disabled={isDisabled}
              onClick={() => applyPreset('dark')}
              className={`min-w-0 flex items-center justify-center gap-1.5 py-2 px-2 rounded-ae-lg shadow-ae-rest text-caption font-semibold transition-colors ${
                current.forceDark && !current.sepiaTint
                  ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                  : 'bg-tonal-tile text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
              }`}
            >
              <Moon className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{t('boost.presetDark')}</span>
            </button>
            <button
              type="button"
              disabled={isDisabled}
              onClick={() => applyPreset('warm')}
              className={`min-w-0 flex items-center justify-center gap-1.5 py-2 px-2 rounded-ae-lg shadow-ae-rest text-caption font-semibold transition-colors ${
                current.sepiaTint && !current.forceDark
                  ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                  : 'bg-tonal-tile text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
              }`}
            >
              <Sun className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{t('boost.presetWarm')}</span>
            </button>
            <button
              type="button"
              disabled={isDisabled}
              onClick={() => applyPreset('focus')}
              className={`min-w-0 flex items-center justify-center gap-1.5 py-2 px-2 rounded-ae-lg shadow-ae-rest text-caption font-semibold transition-colors ${
                current.grayscale && current.hideImages
                  ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                  : 'bg-tonal-tile text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
              }`}
            >
              <EyeOff className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{t('boost.presetFocus')}</span>
            </button>
          </div>
        </div>

        <div
          className={`rounded-ae-lg bg-tonal-tile shadow-ae-rest p-3 space-y-2.5 text-caption transition-opacity ${
            isDisabled ? 'opacity-45 pointer-events-none' : ''
          }`}
        >
          <div className="flex items-center justify-between gap-2">
            <span className="flex items-center gap-2 text-chrome-secondary">
              <Moon className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)]" />
              {t('boost.forceDark')}
            </span>
            <ToggleSwitch
              size="sm"
              ariaLabel={t('boost.forceDark')}
              checked={current.forceDark}
              disabled={isDisabled}
              onChange={(v) => patchBoost({ forceDark: v })}
            />
          </div>

          <div className="flex items-center justify-between gap-2">
            <span className="flex items-center gap-2 text-chrome-secondary">
              <Sun className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />
              {t('boost.sepia')}
            </span>
            <ToggleSwitch
              size="sm"
              ariaLabel={t('boost.sepia')}
              checked={current.sepiaTint}
              disabled={isDisabled}
              onChange={(v) => patchBoost({ sepiaTint: v })}
            />
          </div>

          <div className="flex items-center justify-between gap-2">
            <span className="flex items-center gap-2 text-chrome-secondary">
              <Contrast className="w-3.5 h-3.5 text-chrome-muted" />
              {t('boost.grayscale')}
            </span>
            <ToggleSwitch
              size="sm"
              ariaLabel={t('boost.grayscale')}
              checked={current.grayscale}
              disabled={isDisabled}
              onChange={(v) => patchBoost({ grayscale: v })}
            />
          </div>

          <div className="flex items-center justify-between gap-2">
            <span className="flex items-center gap-2 text-chrome-secondary">
              <EyeOff className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
              {t('boost.hideImages')}
            </span>
            <ToggleSwitch
              size="sm"
              ariaLabel={t('boost.hideImages')}
              checked={current.hideImages}
              disabled={isDisabled}
              onChange={(v) => patchBoost({ hideImages: v })}
            />
          </div>
        </div>

        <div
          className={`rounded-ae-lg bg-tonal-tile shadow-ae-rest p-3 space-y-2.5 ${
            isDisabled ? 'opacity-45 pointer-events-none' : ''
          }`}
        >
          <div className="flex items-center justify-between text-caption">
            <span className="flex items-center gap-1.5 text-chrome-secondary font-medium">
              <Type className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
              {t('boost.fontScale')}
            </span>
            <button
              type="button"
              disabled={isDisabled || current.fontScale === 100}
              onClick={() => patchBoost({ fontScale: 100 })}
              title={t('common.reset')}
              className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono tabular-nums hover:opacity-90 disabled:opacity-75"
            >
              {current.fontScale}%
            </button>
          </div>
          <input
            type="range"
            min={85}
            max={140}
            step={5}
            disabled={isDisabled}
            aria-label={t('boost.fontScale')}
            value={current.fontScale}
            onChange={(e) => patchBoost({ fontScale: Number(e.target.value) })}
            className="w-full accent-[var(--aether-accent)] h-1.5 cursor-pointer"
          />
          <label className="block space-y-1 pt-1 border-t border-[var(--aether-border)]">
            <span className="text-caption font-medium text-chrome-secondary block">
              {t('boost.fontFamily')}
            </span>
            <select
              aria-label={t('boost.fontFamily')}
              disabled={isDisabled}
              value={current.fontFamily ?? ''}
              onChange={(e) => handleFontFamilyChange(e.target.value)}
              className="aether-input w-full px-2.5 py-1.5 text-caption"
            >
              {BOOST_FONT_OPTIONS.map((opt) => (
                <option key={opt.value || 'default'} value={opt.value}>
                  {opt.labelKey ? t(opt.labelKey) : opt.label}
                </option>
              ))}
            </select>
          </label>
        </div>

        <BoostZapperSection
          isDisabled={isDisabled}
          zapperActive={zapperActive}
          selectorInput={selectorInput}
          hiddenSelectors={hiddenSelectors}
          onToggleZapper={handleToggleZapper}
          onChangeSelectorInput={setSelectorInput}
          onAddHiddenSelector={handleAddHiddenSelector}
          onRemoveHiddenSelector={handleRemoveHiddenSelector}
          onClearHiddenSelectors={handleClearHiddenSelectors}
          t={t}
        />

        <BoostAiAndCssSections
          aiBoostEnabled={aiBoostEnabled}
          isDisabled={isDisabled}
          generatingAi={generatingAi}
          aiPrompt={aiPrompt}
          cssDraft={cssDraft}
          importInputRef={importInputRef}
          cssTextareaRef={cssTextareaRef}
          onChangeAiPrompt={setAiPrompt}
          onGenerateAi={() => void handleGenerateAiBoost()}
          onImportBoostFile={(e) => void handleImportBoostFile(e)}
          onExportBoost={handleExportBoost}
          onChangeCss={handleCssChange}
          t={t}
        />
      </div>
    </AnchoredPopover>
  );
};
