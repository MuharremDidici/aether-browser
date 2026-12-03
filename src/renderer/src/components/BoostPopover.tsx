import React, { useRef } from 'react';
import { EyeOff, Moon, RotateCcw, Sparkles, Sun, Type, X } from 'lucide-react';
import {
  useOverlay,
  useSettings,
  useTabsCore,
  useToast,
} from '../store/useBrowserStore';
import { DEFAULT_BOOST_CONFIG, type SiteBoostConfig } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { ToggleSwitch } from './ToggleSwitch';

function getOriginSafe(url?: string): string {
  if (!url || url.startsWith('aether://')) return '';
  try {
    return new URL(url).origin;
  } catch {
    return '';
  }
}

export const BoostPopover: React.FC = () => {
  const { boosts, updateSiteBoost, resetSiteBoost } = useSettings();
  const { activeTab, activeTabId } = useTabsCore();
  const { activePopover, setActivePopover } = useOverlay();
  const { showToast } = useToast();
  const { t } = useI18n();
  const dialogRef = useRef<HTMLDivElement>(null);

  useFocusTrap(activePopover === 'boost', dialogRef, {
    onEscape: () => setActivePopover('none'),
  });

  if (activePopover !== 'boost') return null;

  const origin = getOriginSafe(activeTab?.url);
  const current: SiteBoostConfig = (origin && boosts[origin]) || DEFAULT_BOOST_CONFIG;

  const patchBoost = (patch: Partial<SiteBoostConfig>) => {
    if (!origin) return;
    updateSiteBoost(origin, { ...current, ...patch }, activeTabId);
  };

  return (
    <div className="fixed inset-0 z-50" onClick={() => setActivePopover('none')}>
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('boost.title')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover fixed top-[calc(var(--aether-chrome-top)+2px)] right-2 sm:right-24 w-80 max-w-[calc(100vw-16px)] rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3.5"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2 min-w-0">
            <Sparkles className="w-4 h-4 text-accent shrink-0" />
            <div className="min-w-0">
              <div className="text-[14px] font-semibold leading-tight">{t('boost.title')}</div>
              <div className="text-[10px] text-chrome-muted truncate">{origin || 'aether://'}</div>
            </div>
          </div>
          <button
            type="button"
            aria-label={t('common.close')}
            onClick={() => setActivePopover('none')}
            className="btn-ghost w-7 h-7"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>

        {/* Toggles */}
        <div className="space-y-2.5 text-[12px]">
          <div className="flex items-center justify-between">
            <span className="flex items-center gap-2">
              <Moon className="w-3.5 h-3.5 text-[var(--aether-info-fg)]" />
              {t('boost.forceDark')}
            </span>
            <ToggleSwitch
              ariaLabel={t('boost.forceDark')}
              checked={current.forceDark}
              onChange={(v) => patchBoost({ forceDark: v })}
            />
          </div>

          <div className="flex items-center justify-between">
            <span className="flex items-center gap-2">
              <Sun className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />
              {t('boost.sepia')}
            </span>
            <ToggleSwitch
              ariaLabel={t('boost.sepia')}
              checked={current.sepiaTint}
              onChange={(v) => patchBoost({ sepiaTint: v })}
            />
          </div>

          <div className="flex items-center justify-between">
            <span className="flex items-center gap-2">
              <Sparkles className="w-3.5 h-3.5 text-chrome-muted" />
              {t('boost.grayscale')}
            </span>
            <ToggleSwitch
              ariaLabel={t('boost.grayscale')}
              checked={current.grayscale}
              onChange={(v) => patchBoost({ grayscale: v })}
            />
          </div>

          <div className="flex items-center justify-between">
            <span className="flex items-center gap-2">
              <EyeOff className="w-3.5 h-3.5 text-accent" />
              {t('boost.hideImages')}
            </span>
            <ToggleSwitch
              ariaLabel={t('boost.hideImages')}
              checked={current.hideImages}
              onChange={(v) => patchBoost({ hideImages: v })}
            />
          </div>
        </div>

        {/* Font Size Scale Slider */}
        <div className="space-y-1.5 pt-2 border-t border-chrome">
          <div className="flex items-center justify-between text-[12px]">
            <span className="flex items-center gap-1.5">
              <Type className="w-3.5 h-3.5 text-accent" />
              {t('boost.fontScale')}
            </span>
            <span className="font-mono text-[11px] text-accent tabular-nums">
              {current.fontScale}%
            </span>
          </div>
          <input
            type="range"
            min={85}
            max={140}
            step={5}
            value={current.fontScale}
            onChange={(e) => patchBoost({ fontScale: Number(e.target.value) })}
            className="w-full accent-[var(--aether-accent)]"
          />
        </div>

        {/* Custom CSS Mini-Editor */}
        <div className="space-y-1.5 pt-2 border-t border-chrome">
          <label className="text-[11px] font-semibold uppercase tracking-wider text-chrome-muted">
            {t('boost.customCss')}
          </label>
          <textarea
            rows={3}
            value={current.customCss}
            onChange={(e) => patchBoost({ customCss: e.target.value })}
            placeholder="body { max-width: 900px; margin: auto; }"
            className="w-full rounded-xl bg-chrome-bg border border-chrome p-2 text-[11px] font-mono text-chrome outline-none focus:border-accent resize-none select-text"
          />
        </div>

        {/* Reset Button */}
        <button
          type="button"
          disabled={!origin}
          onClick={async () => {
            if (!origin) return;
            await resetSiteBoost(origin, activeTabId);
            showToast(t('boost.reset'), 'info');
          }}
          className="w-full flex items-center justify-center gap-1.5 py-2 rounded-xl bg-chrome-elevated hover:bg-chrome-hover border border-chrome text-[12px] font-medium disabled:opacity-40"
        >
          <RotateCcw className="w-3.5 h-3.5" />
          {t('boost.reset')}
        </button>
      </div>
    </div>
  );
};
