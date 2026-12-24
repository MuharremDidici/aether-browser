import React, { useEffect, useRef, useState } from 'react';
import { Check, LayoutGrid, Maximize2 } from 'lucide-react';
import type { ChromeStyleMode } from '@shared/types';
import { useApi, useOverlayCore, useSettingsCore, useToast } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { AnchoredPopover } from './AnchoredPopover';
import { ToggleSwitch } from './ToggleSwitch';

interface ShellOption {
  id: ChromeStyleMode;
  titleKey: string;
  descKey: string;
  tabLayout: 'horizontal' | 'vertical';
}

const SHELL_OPTIONS: ShellOption[] = [
  {
    id: 'island',
    titleKey: 'shell.island',
    descKey: 'shell.islandDesc',
    tabLayout: 'horizontal',
  },
  {
    id: 'spatial',
    titleKey: 'shell.spatial',
    descKey: 'shell.spatialDesc',
    tabLayout: 'vertical',
  },
  {
    id: 'classic',
    titleKey: 'shell.classic',
    descKey: 'shell.classicDesc',
    tabLayout: 'horizontal',
  },
];

const ShellMiniPreview: React.FC<{ mode: ChromeStyleMode; active: boolean }> = ({
  mode,
  active,
}) => {
  const accentFill = active ? 'var(--aether-tonal-indigo)' : 'var(--aether-border-strong)';
  const tileFill = active ? 'var(--aether-tonal-tile)' : 'var(--aether-tonal-surface-low)';

  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 56 40"
      className="w-14 h-10 shrink-0 rounded-ae-md"
    >
      <rect width="56" height="40" rx="8" fill="var(--aether-tonal-surface)" />
      {mode === 'island' && (
        <>
          <rect x="4" y="4" width="48" height="10" rx="4" fill="var(--aether-tonal-tile)" />
          <rect x="8" y="7" width="14" height="4" rx="2" fill={accentFill} />
          <rect x="24" y="7" width="10" height="4" rx="2" fill="var(--aether-border-strong)" opacity="0.5" />
          <rect x="40" y="7" width="8" height="4" rx="2" fill="var(--aether-border-strong)" opacity="0.35" />
          <rect x="4" y="18" width="48" height="18" rx="4" fill={tileFill} />
        </>
      )}
      {mode === 'spatial' && (
        <>
          <rect x="4" y="4" width="48" height="8" rx="3" fill="var(--aether-tonal-tile)" />
          <rect x="16" y="6.5" width="24" height="3" rx="1.5" fill="var(--aether-border-strong)" opacity="0.55" />
          <rect x="4" y="16" width="14" height="20" rx="4" fill="var(--aether-tonal-tile)" />
          <rect x="6" y="19" width="10" height="3.5" rx="1.75" fill={accentFill} />
          <circle cx="11" cy="31" r="2.5" fill="var(--aether-tonal-teal)" />
          <rect x="22" y="16" width="30" height="20" rx="4" fill={tileFill} />
        </>
      )}
      {mode === 'classic' && (
        <>
          <rect x="6" y="4" width="14" height="5" rx="2" fill={accentFill} />
          <rect x="22" y="4" width="12" height="5" rx="2" fill="var(--aether-border-strong)" opacity="0.45" />
          <rect x="4" y="10" width="48" height="8" rx="3" fill="var(--aether-tonal-tile)" />
          <rect x="8" y="12.5" width="26" height="3" rx="1.5" fill="var(--aether-border-strong)" opacity="0.5" />
          <rect x="4" y="21" width="48" height="15" rx="4" fill={tileFill} />
        </>
      )}
    </svg>
  );
};

export const StudioLayoutButton: React.FC<{ className?: string }> = React.memo(
  ({ className = '' }) => {
    const api = useApi();
    const { settings } = useSettingsCore();
    const { setZenMode, registerDismissHandler } = useOverlayCore();
    const { showToast } = useToast();
    const { t } = useI18n();
    const [open, setOpen] = useState(false);
    const btnRef = useRef<HTMLButtonElement>(null);

    useEffect(() => {
      if (!registerDismissHandler) return;
      return registerDismissHandler(() => setOpen(false));
    }, [registerDismissHandler]);

    const currentMode: ChromeStyleMode =
      settings.tabLayout === 'vertical'
        ? 'spatial'
        : settings.chromeStyle === 'classic'
          ? 'classic'
          : 'island';
    const framedCanvas = settings.framedCanvas ?? true;

    const selectMode = (opt: ShellOption) => {
      setOpen(false);
      void api.settings
        .update({
          chromeStyle: opt.id,
          tabLayout: opt.tabLayout,
        })
        .catch(() => showToast(t('common.actionFailed'), 'error'));
    };

    const toggleFramed = (next: boolean) => {
      void api.settings
        .update({ framedCanvas: next })
        .catch(() => showToast(t('common.actionFailed'), 'error'));
    };

    return (
      <>
        <button
          ref={btnRef}
          type="button"
          aria-label={t('shell.quickSwitch')}
          aria-expanded={open}
          title={t('shell.quickSwitch')}
          onClick={() => setOpen((v) => !v)}
          className={`app-no-drag btn-ghost w-8 h-8 rounded-ae-md shrink-0 hover:bg-tonal-surface-high transition-colors duration-ae-micro ease-ae-out ${
            open ? 'bg-tonal-teal-soft text-tonal-on-teal-soft' : 'text-chrome-secondary hover:text-chrome'
          } ${className}`}
        >
          <LayoutGrid className="w-4 h-4" />
        </button>

        <AnchoredPopover
          isOpen={open}
          onClose={() => setOpen(false)}
          anchorRef={btnRef}
          align="end"
          widthClassName="w-80 max-w-[calc(100vw-16px)]"
          ariaLabel={t('shell.quickSwitch')}
          title={t('shell.title')}
          subtitle={t('shell.desc')}
          icon={<LayoutGrid className="w-4 h-4 text-accent" />}
          closeLabel={t('common.close')}
          footer={
            <button
              type="button"
              onClick={() => {
                setOpen(false);
                setZenMode(true);
              }}
              className="w-full flex items-center justify-between px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest hover:bg-tonal-surface-high text-caption font-medium text-chrome transition-colors duration-ae-micro ease-ae-out"
            >
              <span className="flex items-center gap-2">
                <Maximize2 className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)]" />
                <span>{t('zen.enter')}</span>
              </span>
              <kbd className="aether-kbd font-mono">Alt+Z</kbd>
            </button>
          }
        >
          <div className="p-3 space-y-2.5">
            <div className="space-y-1.5">
              {SHELL_OPTIONS.map((opt) => {
                const active = currentMode === opt.id;
                return (
                  <button
                    key={opt.id}
                    type="button"
                    aria-pressed={active}
                    onClick={() => selectMode(opt)}
                    className={`w-full flex items-center gap-3 p-2.5 rounded-ae-xl text-left transition-colors duration-ae-micro ease-ae-out ${
                      active
                        ? 'bg-tonal-tile shadow-ae-rest ring-1 ring-[var(--aether-tonal-indigo)]/30 text-chrome'
                        : 'bg-tonal-surface/60 hover:bg-tonal-surface-high'
                    }`}
                  >
                    <ShellMiniPreview mode={opt.id} active={active} />
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5">
                        <span
                          className={`text-caption font-semibold truncate ${
                            active ? 'text-[var(--aether-tonal-indigo)]' : 'text-chrome'
                          }`}
                        >
                          {t(opt.titleKey)}
                        </span>
                        {active && <Check className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />}
                      </div>
                      <p className="text-micro text-chrome-muted leading-snug line-clamp-2 mt-0.5">
                        {t(opt.descKey)}
                      </p>
                    </div>
                  </button>
                );
              })}
            </div>

            <div className="pt-2.5 border-t border-[var(--aether-tonal-surface-high)] flex items-center justify-between gap-3 px-1">
              <div className="min-w-0">
                <div className="text-caption font-semibold text-chrome">
                  {t('shell.framedCanvas')}
                </div>
                <p className="text-micro text-chrome-muted leading-snug">
                  {t('shell.framedCanvasDesc')}
                </p>
              </div>
              <ToggleSwitch
                ariaLabel={t('shell.framedCanvas')}
                checked={framedCanvas}
                onChange={toggleFramed}
              />
            </div>
          </div>
        </AnchoredPopover>
      </>
    );
  }
);

StudioLayoutButton.displayName = 'StudioLayoutButton';
