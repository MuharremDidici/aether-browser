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
  const accentBar = active ? 'bg-[var(--aether-tonal-indigo)]' : 'bg-chrome-muted/50';
  const surfaceTone = active
    ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]'
    : 'bg-[var(--aether-tonal-surface-low)]';

  if (mode === 'island') {
    return (
      <div className="w-14 h-10 rounded-lg bg-[var(--aether-tonal-surface)] p-1 flex flex-col gap-1 shrink-0">
        <div className="h-2.5 rounded-md bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] px-1 flex items-center gap-0.5">
          <span className={`w-3.5 h-1 rounded-full ${accentBar}`} />
          <span className="w-2.5 h-1 rounded-full bg-chrome-muted/35" />
          <span className="w-2 h-1 rounded-full bg-chrome-muted/25 ml-auto" />
        </div>
        <div className={`flex-1 rounded-md ${surfaceTone}`} />
      </div>
    );
  }

  if (mode === 'spatial') {
    return (
      <div className="w-14 h-10 rounded-lg bg-[var(--aether-tonal-surface)] p-1 flex flex-col gap-1 shrink-0">
        <div className="h-2 rounded-md bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] px-1 flex items-center justify-center">
          <span className="w-6 h-1 rounded-full bg-chrome-muted/40" />
        </div>
        <div className="flex-1 flex gap-1 min-h-0">
          <div className="w-3.5 rounded-md bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] p-0.5 flex flex-col justify-between">
            <span className={`w-full h-1 rounded-full ${accentBar}`} />
            <span className="w-1.5 h-1.5 rounded-full bg-[var(--aether-tonal-teal)] mx-auto" />
          </div>
          <div className={`flex-1 rounded-md ${surfaceTone}`} />
        </div>
      </div>
    );
  }

  return (
    <div className="w-14 h-10 rounded-lg bg-[var(--aether-tonal-surface)] p-1 flex flex-col gap-0.5 shrink-0">
      <div className="h-1.5 flex items-center gap-0.5 px-0.5">
        <span className={`w-3.5 h-1 rounded-t-sm ${accentBar}`} />
        <span className="w-3 h-1 rounded-t-sm bg-chrome-muted/35" />
      </div>
      <div className="h-2 rounded-sm bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] px-1 flex items-center">
        <span className="w-7 h-1 rounded-full bg-chrome-muted/40" />
      </div>
      <div className={`flex-1 rounded-md ${surfaceTone}`} />
    </div>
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
          className={`app-no-drag btn-ghost w-8 h-8 rounded-lg shrink-0 hover:bg-[var(--aether-tonal-surface-high)] ${
            open ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]' : 'text-chrome-secondary hover:text-chrome'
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
              className="w-full flex items-center justify-between px-3 py-2 rounded-xl bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] hover:bg-[var(--aether-tonal-surface-high)] text-[12px] font-medium text-chrome transition-colors"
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
                    className={`w-full flex items-center gap-3 p-2.5 rounded-xl text-left transition-colors ${
                      active
                        ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] ring-1 ring-[var(--aether-tonal-indigo)]/30 text-chrome'
                        : 'bg-[var(--aether-tonal-surface)]/60 hover:bg-[var(--aether-tonal-surface-high)]'
                    }`}
                  >
                    <ShellMiniPreview mode={opt.id} active={active} />
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5">
                        <span
                          className={`text-[12.5px] font-semibold truncate ${
                            active ? 'text-[var(--aether-tonal-indigo)]' : 'text-chrome'
                          }`}
                        >
                          {t(opt.titleKey)}
                        </span>
                        {active && <Check className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />}
                      </div>
                      <p className="text-[11px] text-chrome-muted leading-snug line-clamp-2 mt-0.5">
                        {t(opt.descKey)}
                      </p>
                    </div>
                  </button>
                );
              })}
            </div>

            <div className="pt-2.5 border-t border-[var(--aether-tonal-surface-high)] flex items-center justify-between gap-3 px-1">
              <div className="min-w-0">
                <div className="text-[12px] font-semibold text-chrome">
                  {t('shell.framedCanvas')}
                </div>
                <p className="text-[10.5px] text-chrome-muted leading-snug">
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
