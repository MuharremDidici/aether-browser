import React, { useEffect, useRef, useState } from 'react';
import {
  Contrast,
  Crosshair,
  Download,
  EyeOff,
  Info,
  Loader2,
  Moon,
  Plus,
  RotateCcw,
  Sun,
  Type,
  Undo2,
  Upload,
  Wand2,
} from 'lucide-react';
import {
  isCapabilityEnabled,
  useApi,
  useBoosts,
  useCapabilities,
  useOverlayCore,
  useTabsCore,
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
import { AnchoredPopover } from './AnchoredPopover';
import { ToggleSwitch } from './ToggleSwitch';
import { ariaLabelButtonSelector, usePopoverAnchorRect } from './popovers/usePopoverAnchor';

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
  const { activeTab, activeTabId } = useTabsCore();
  const { activePopover, setActivePopover } = useOverlayCore();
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
  const pendingCssRef = useRef<{ origin: string; config: SiteBoostConfig; tabId: string | null } | null>(null);
  const updateSiteBoostRef = useRef(updateSiteBoost);
  updateSiteBoostRef.current = updateSiteBoost;
  const currentRef = useRef(current);
  currentRef.current = current;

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
          void updateSiteBoostRef
            .current(
              origin,
              {
                ...cur,
                ...(payload.config ?? {}),
                enabled: true,
                hiddenSelectors: nextSelectors,
              },
              activeTabId
            )
            .catch(() => {});
        }
      }
    });
    return () => {
      unsub?.();
    };
  }, [api, origin, activeTabId]);

  useEffect(() => {
    const originChanged = prevOriginRef.current !== origin;
    prevOriginRef.current = origin;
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
  }, [origin, current.customCss]);

  useEffect(() => {
    return () => {
      if (cssTimerRef.current !== null) {
        window.clearTimeout(cssTimerRef.current);
        cssTimerRef.current = null;
      }
      if (pendingCssRef.current) {
        const pending = pendingCssRef.current;
        pendingCssRef.current = null;
        void updateSiteBoostRef.current(pending.origin, pending.config, pending.tabId).catch(() => {});
      }
    };
  }, []);

  if (!isOpen) return null;

  const isDisabled = !origin;

  const patchBoost = (patch: Partial<SiteBoostConfig>) => {
    if (!origin) return;
    if (cssTimerRef.current !== null) {
      window.clearTimeout(cssTimerRef.current);
      cssTimerRef.current = null;
    }
    pendingCssRef.current = null;
    void updateSiteBoost(origin, { ...current, customCss: cssDraft, ...patch }, activeTabId).catch(
      () => {}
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
      void updateSiteBoost(origin, nextConfig, activeTabId).catch(() => {});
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
      void api.boosts.startZapper?.(activeTabId ?? undefined).catch(() => {
        setZapperActive(false);
        showToast(t('common.actionFailed'), 'error');
      });
    } else {
      void api.boosts.stopZapper?.(activeTabId ?? undefined).catch(() => {});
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
    patchBoost({
      hiddenSelectors: hiddenSelectors.filter((s) => s !== selector),
    });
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
    try {
      const text = await file.text();
      const parsed = JSON.parse(text) as Partial<SiteBoostConfig>;
      if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
        throw new Error('Invalid .aetherboost');
      }
      const normalized = normalizeBoostConfig(origin, parsed);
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
      widthClassName="w-[336px] max-w-[calc(100vw-16px)]"
      closeLabel={t('common.close')}
      icon={
        <div className="w-7 h-7 rounded-[10px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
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
          className="aether-btn-secondary w-full py-1.5 text-[11.5px] rounded-[10px]"
        >
          <RotateCcw className="w-3.5 h-3.5 text-chrome-muted" />
          {t('boost.reset')}
        </button>
      }
    >
      <div className="p-3.5 space-y-2.5">
        {isDisabled && (
          <div className="flex items-center gap-2 px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11.5px] text-chrome-muted">
            <Info className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
            <span>{t('siteInfo.internal')}</span>
          </div>
        )}

        {/* Quick One-Click Presets */}
        <div className={`space-y-1.5 ${isDisabled ? 'opacity-45 pointer-events-none' : ''}`}>
          <div className="aether-section-label">{t('boost.presets')}</div>
          <div className="grid grid-cols-3 gap-1.5">
            <button
              type="button"
              disabled={isDisabled}
              onClick={() => applyPreset('dark')}
              className={`min-w-0 flex items-center justify-center gap-1.5 py-2 px-2 rounded-[12px] shadow-[var(--aether-shadow-rest)] text-[11px] font-semibold transition-colors ${
                current.forceDark && !current.sepiaTint
                  ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                  : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
              }`}
            >
              <Moon className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{t('boost.presetDark')}</span>
            </button>
            <button
              type="button"
              disabled={isDisabled}
              onClick={() => applyPreset('warm')}
              className={`min-w-0 flex items-center justify-center gap-1.5 py-2 px-2 rounded-[12px] shadow-[var(--aether-shadow-rest)] text-[11px] font-semibold transition-colors ${
                current.sepiaTint && !current.forceDark
                  ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                  : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
              }`}
            >
              <Sun className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{t('boost.presetWarm')}</span>
            </button>
            <button
              type="button"
              disabled={isDisabled}
              onClick={() => applyPreset('focus')}
              className={`min-w-0 flex items-center justify-center gap-1.5 py-2 px-2 rounded-[12px] shadow-[var(--aether-shadow-rest)] text-[11px] font-semibold transition-colors ${
                current.grayscale && current.hideImages
                  ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                  : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
              }`}
            >
              <EyeOff className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{t('boost.presetFocus')}</span>
            </button>
          </div>
        </div>

        {/* Visual Toggles */}
        <div
          className={`rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-3 space-y-2.5 text-[12px] transition-opacity ${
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

        {/* Font Size Scale & Font Family */}
        <div
          className={`rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-3 space-y-2.5 ${
            isDisabled ? 'opacity-45 pointer-events-none' : ''
          }`}
        >
          <div className="flex items-center justify-between text-[12px]">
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
            <span className="text-[11px] font-medium text-chrome-secondary block">
              {t('boost.fontFamily')}
            </span>
            <select
              aria-label={t('boost.fontFamily')}
              disabled={isDisabled}
              value={current.fontFamily ?? ''}
              onChange={(e) => handleFontFamilyChange(e.target.value)}
              className="aether-input w-full px-2.5 py-1.5 text-[11.5px]"
            >
              {BOOST_FONT_OPTIONS.map((opt) => (
                <option key={opt.value || 'default'} value={opt.value}>
                  {opt.labelKey ? t(opt.labelKey) : opt.label}
                </option>
              ))}
            </select>
          </label>
        </div>

        {/* Element Zapper & Hidden Selectors */}
        <div
          className={`rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-3 space-y-2 ${
            isDisabled ? 'opacity-45 pointer-events-none' : ''
          }`}
        >
          <div className="flex items-center justify-between gap-2">
            <button
              type="button"
              disabled={isDisabled}
              aria-pressed={zapperActive}
              onClick={handleToggleZapper}
              className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-[10px] text-[11.5px] font-semibold transition-colors ${
                zapperActive
                  ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                  : 'bg-[var(--aether-tonal-surface)] text-chrome hover:bg-[var(--aether-tonal-surface-high)]'
              }`}
            >
              <Crosshair className="w-3.5 h-3.5 shrink-0" />
              <span>{t('boost.elementZapper')}</span>
            </button>
            <span className="text-[10.5px] font-mono text-chrome-muted">
              {t('boost.hiddenElementsCount', { count: hiddenSelectors.length })}
            </span>
          </div>

          {zapperActive && (
            <div className="space-y-1.5">
              <p className="text-[10.5px] text-[var(--aether-tonal-teal)]">
                {t('boost.elementZapperActive')}
              </p>
              <div className="flex items-center gap-1.5">
                <input
                  type="text"
                  aria-label={t('boost.elementZapper')}
                  value={selectorInput}
                  onChange={(e) => setSelectorInput(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') {
                      e.preventDefault();
                      handleAddHiddenSelector(selectorInput);
                    }
                  }}
                  placeholder=".ad-banner, #cookie-wall"
                  className="aether-input flex-1 min-w-0 px-2 py-1 text-[11px] font-mono"
                />
                <button
                  type="button"
                  disabled={!selectorInput.trim()}
                  aria-label={t('common.add')}
                  onClick={() => handleAddHiddenSelector(selectorInput)}
                  className="px-2 py-1 rounded-[8px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11px] font-semibold disabled:opacity-45"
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
                    className="flex items-center justify-between gap-2 px-2 py-1 rounded-[8px] bg-[var(--aether-tonal-surface)] text-[11px]"
                  >
                    <code className="font-mono text-chrome-secondary truncate flex-1 min-w-0">
                      {sel}
                    </code>
                    <button
                      type="button"
                      aria-label={`${t('common.undo')}: ${sel}`}
                      onClick={() => handleRemoveHiddenSelector(sel)}
                      className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-[6px] bg-[var(--aether-tonal-surface-lowest)] hover:bg-[var(--aether-tonal-surface-high)] text-[10.5px] text-chrome font-medium shrink-0"
                    >
                      <Undo2 className="w-3 h-3" />
                      <span>{t('common.undo')}</span>
                    </button>
                  </div>
                ))}
              </div>
              <button
                type="button"
                onClick={handleClearHiddenSelectors}
                className="text-[10.5px] font-medium text-[var(--aether-tonal-indigo)] hover:underline"
              >
                {t('boost.clearZapped')}
              </button>
            </div>
          )}
        </div>

        {/* Gated AI Boost Generator (hidden when aiPosture === 'pure') */}
        {aiBoostEnabled && (
          <div
            className={`rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-3 space-y-1.5 ${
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
                onChange={(e) => setAiPrompt(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') {
                    e.preventDefault();
                    void handleGenerateAiBoost();
                  }
                }}
                placeholder={t('boost.aiPromptPlaceholder')}
                className="aether-input flex-1 min-w-0 px-2.5 py-1.5 text-[11px]"
              />
              <button
                type="button"
                disabled={isDisabled || generatingAi || !aiPrompt.trim()}
                aria-label={t('boost.generateAi')}
                onClick={() => void handleGenerateAiBoost()}
                className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11px] font-semibold disabled:opacity-45 shrink-0"
              >
                {generatingAi ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <Wand2 className="w-3.5 h-3.5" />
                )}
                <span>{t('boost.generateAi')}</span>
              </button>
            </div>
          </div>
        )}

        {/* Custom CSS Mini-Editor (200ms debounced) + .aetherboost Export/Import */}
        <div
          className={`space-y-1.5 ${
            isDisabled ? 'opacity-45 pointer-events-none' : ''
          }`}
        >
          <div className="flex items-center justify-between gap-2">
            <label className="aether-section-label block">{t('boost.customCss')}</label>
            <div className="flex items-center gap-1">
              <input
                ref={importInputRef}
                type="file"
                accept=".aetherboost,.json,application/json"
                aria-label="Import .aetherboost"
                onChange={(e) => void handleImportBoostFile(e)}
                className="hidden"
              />
              <button
                type="button"
                disabled={isDisabled}
                title="Export .aetherboost"
                aria-label="Export .aetherboost"
                onClick={handleExportBoost}
                className="inline-flex items-center gap-1 px-2 py-0.5 rounded-[8px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[10.5px] font-mono text-chrome-secondary"
              >
                <Download className="w-3 h-3" />
                <span>.aetherboost</span>
              </button>
              <button
                type="button"
                disabled={isDisabled}
                title="Import .aetherboost"
                aria-label="Import .aetherboost"
                onClick={() => importInputRef.current?.click()}
                className="inline-flex items-center gap-1 px-2 py-0.5 rounded-[8px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[10.5px] font-mono text-chrome-secondary"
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
            onChange={(e) => handleCssChange(e.target.value)}
            placeholder="body { max-width: 900px; margin: auto; }"
            className="aether-input w-full p-2.5 text-[11.5px] font-mono resize-none select-text disabled:cursor-not-allowed"
          />
        </div>
      </div>
    </AnchoredPopover>
  );
};
