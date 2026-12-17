import React, { useEffect, useRef, useState } from 'react';
import { Contrast, EyeOff, Info, Moon, RotateCcw, Sun, Type, Wand2 } from 'lucide-react';
import {
  useBoosts,
  useOverlayCore,
  useTabsCore,
  useToast,
} from '../store/useBrowserStore';
import { DEFAULT_BOOST_CONFIG, type SiteBoostConfig } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { AnchoredPopover } from './AnchoredPopover';
import { ToggleSwitch } from './ToggleSwitch';
import { ariaLabelButtonSelector, usePopoverAnchorRect } from './popovers/usePopoverAnchor';

function getOriginSafe(url?: string): string {
  if (!url || url.startsWith('aether://')) return '';
  try {
    return new URL(url).origin;
  } catch {
    return '';
  }
}

export const BoostPopover: React.FC = () => {
  const { boosts, updateSiteBoost, resetSiteBoost } = useBoosts();
  const { activeTab, activeTabId } = useTabsCore();
  const { activePopover, setActivePopover } = useOverlayCore();
  const { showToast } = useToast();
  const { t } = useI18n();

  const isOpen = activePopover === 'boost';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    ariaLabelButtonSelector(t('boost.title')),
    '.aether-omnibox',
  ]);

  const origin = getOriginSafe(activeTab?.url);
  const current: SiteBoostConfig = (origin && boosts[origin]) || DEFAULT_BOOST_CONFIG;

  const [cssDraft, setCssDraft] = useState(current.customCss);
  const cssTimerRef = useRef<number | null>(null);
  const cssTextareaRef = useRef<HTMLTextAreaElement>(null);
  const prevOriginRef = useRef(origin);
  const pendingCssRef = useRef<{ origin: string; config: SiteBoostConfig; tabId: string | null } | null>(null);
  const updateSiteBoostRef = useRef(updateSiteBoost);
  updateSiteBoostRef.current = updateSiteBoost;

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
      showToast(t('boost.reset'), 'info');
    } catch {
      // store already handles error toast & rollback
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
        <div className="w-7 h-7 rounded-lg bg-accent-soft text-accent flex items-center justify-center">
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
          className="aether-btn-secondary w-full py-1.5 text-[11.5px]"
        >
          <RotateCcw className="w-3.5 h-3.5 text-chrome-muted" />
          {t('boost.reset')}
        </button>
      }
    >
      <div className="p-3.5 space-y-3">
        {isDisabled && (
          <div className="flex items-center gap-2 px-3 py-2 rounded-xl bg-chrome-bg border border-chrome text-[11.5px] text-chrome-muted">
            <Info className="w-4 h-4 text-accent shrink-0" />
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
              className={`min-w-0 flex items-center justify-center gap-1.5 py-1.5 px-2 rounded-xl border text-[11px] font-semibold transition-colors ${
                current.forceDark && !current.sepiaTint
                  ? 'border-accent bg-accent-soft text-accent'
                  : 'border-chrome bg-chrome-bg text-chrome-secondary hover:text-chrome hover:border-chrome-strong'
              }`}
            >
              <Moon className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{t('boost.presetDark')}</span>
            </button>
            <button
              type="button"
              disabled={isDisabled}
              onClick={() => applyPreset('warm')}
              className={`min-w-0 flex items-center justify-center gap-1.5 py-1.5 px-2 rounded-xl border text-[11px] font-semibold transition-colors ${
                current.sepiaTint && !current.forceDark
                  ? 'border-accent bg-accent-soft text-accent'
                  : 'border-chrome bg-chrome-bg text-chrome-secondary hover:text-chrome hover:border-chrome-strong'
              }`}
            >
              <Sun className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{t('boost.presetWarm')}</span>
            </button>
            <button
              type="button"
              disabled={isDisabled}
              onClick={() => applyPreset('focus')}
              className={`min-w-0 flex items-center justify-center gap-1.5 py-1.5 px-2 rounded-xl border text-[11px] font-semibold transition-colors ${
                current.grayscale && current.hideImages
                  ? 'border-accent bg-accent-soft text-accent'
                  : 'border-chrome bg-chrome-bg text-chrome-secondary hover:text-chrome hover:border-chrome-strong'
              }`}
            >
              <EyeOff className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{t('boost.presetFocus')}</span>
            </button>
          </div>
        </div>

        {/* Visual Toggles */}
        <div
          className={`rounded-xl bg-chrome-bg border border-chrome p-3 space-y-2.5 text-[12px] transition-opacity ${
            isDisabled ? 'opacity-45 pointer-events-none' : ''
          }`}
        >
          <div className="flex items-center justify-between gap-2">
            <span className="flex items-center gap-2 text-chrome-secondary">
              <Moon className="w-3.5 h-3.5 text-[var(--aether-info-fg)]" />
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
              <EyeOff className="w-3.5 h-3.5 text-accent" />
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

        {/* Font Size Scale Slider */}
        <div
          className={`rounded-xl bg-chrome-bg border border-chrome p-3 space-y-2 ${
            isDisabled ? 'opacity-45 pointer-events-none' : ''
          }`}
        >
          <div className="flex items-center justify-between text-[12px]">
            <span className="flex items-center gap-1.5 text-chrome-secondary font-medium">
              <Type className="w-3.5 h-3.5 text-accent" />
              {t('boost.fontScale')}
            </span>
            <button
              type="button"
              disabled={isDisabled || current.fontScale === 100}
              onClick={() => patchBoost({ fontScale: 100 })}
              title={t('common.reset')}
              className="aether-badge bg-chrome-surface border border-chrome text-accent font-mono hover:border-accent disabled:opacity-75"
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
        </div>

        {/* Custom CSS Mini-Editor (200ms debounced) */}
        <div
          className={`space-y-1.5 ${
            isDisabled ? 'opacity-45 pointer-events-none' : ''
          }`}
        >
          <label className="aether-section-label block">{t('boost.customCss')}</label>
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
