import React from 'react';
import { Moon, Settings, ShieldCheck, ShieldOff } from 'lucide-react';
import {
  useApi,
  useSettingsCore,
  useShieldStats,
  useToast,
} from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';

interface VerticalRailFooterProps {
  verticalTabsCollapsed: boolean;
  isNarrowWidth: boolean;
  hibernatedCount: number;
  activePopover: string;
  onToggleShield: () => void;
  onOpenSettings: () => void;
}

export const VerticalRailFooter: React.FC<VerticalRailFooterProps> = React.memo(
  ({
    verticalTabsCollapsed,
    isNarrowWidth,
    hibernatedCount,
    activePopover,
    onToggleShield,
    onOpenSettings,
  }) => {
    const api = useApi();
    const { settings } = useSettingsCore();
    const { shieldStats } = useShieldStats();
    const { showToast } = useToast();
    const { t } = useI18n();

    const shieldEnabled = settings.shield?.enabled ?? true;
    const totalBlocked = shieldStats?.totalBlocked ?? 0;
    const shieldOpen = activePopover === 'shield';
    const shieldTooltip = `${t('shield.title')} · ${
      shieldEnabled ? t('shell.shieldActive') : t('shield.paused')
    } · ${t('shell.blockedCount', { count: String(totalBlocked) })}`;
    const sleepLabel =
      hibernatedCount > 0
        ? `${t('tabs.sleepIdle')} (${hibernatedCount} ${t('tabs.hibernated')})`
        : t('tabs.sleepIdle');
    const sleepTitle =
      hibernatedCount > 0
        ? `${t('eco.hibernateNow')} · ${hibernatedCount} ${t('tabs.hibernated')}`
        : t('eco.hibernateNow');

    const handleSleepIdle = async () => {
      try {
        const count = await api.tabs.hibernateInactive();
        showToast(
          count > 0 ? `${count} ${t('tabs.hibernated')}` : t('eco.hibernateNow'),
          'success'
        );
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    };

    if (verticalTabsCollapsed) {
      return (
        <div className="border-t border-chrome px-1.5 py-1.5 flex flex-col items-center gap-1 shrink-0">
          <button
            type="button"
            data-popover-trigger="shield"
            aria-label={shieldTooltip}
            aria-expanded={shieldOpen}
            title={shieldTooltip}
            onClick={onToggleShield}
            className={`relative btn-ghost w-9 h-7 rounded-ae-md shrink-0 transition-[background-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.94] ${
              shieldOpen
                ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
                : shieldEnabled
                  ? 'text-tonal-teal hover:bg-tonal-teal-soft'
                  : 'text-status-danger-fg hover:bg-status-danger-bg'
            }`}
          >
            {shieldEnabled ? (
              <ShieldCheck className="w-3.5 h-3.5" strokeWidth={1.75} />
            ) : (
              <ShieldOff className="w-3.5 h-3.5" strokeWidth={1.75} />
            )}
          </button>

          <button
            type="button"
            onClick={() => void handleSleepIdle()}
            aria-label={sleepLabel}
            title={sleepTitle}
            className="relative btn-ghost w-9 h-7 rounded-ae-md shrink-0 text-chrome-secondary hover:text-chrome active:scale-[0.94] transition-[background-color,color,transform] duration-ae-micro ease-ae-out"
          >
            <Moon className="w-3.5 h-3.5 text-status-warning-fg" strokeWidth={1.75} />
            {hibernatedCount > 0 && (
              <span
                aria-hidden="true"
                className="absolute top-1 end-1 w-1.5 h-1.5 rounded-full bg-[var(--aether-warning-fg)]"
              />
            )}
          </button>

          <button
            type="button"
            aria-label={t('menu.settings')}
            title={t('menu.settings')}
            onClick={onOpenSettings}
            className="btn-ghost w-9 h-7 rounded-ae-md shrink-0 text-chrome-secondary hover:text-chrome active:scale-[0.94] transition-[background-color,color,transform] duration-ae-micro ease-ae-out"
          >
            <Settings className="w-3.5 h-3.5" strokeWidth={1.75} />
          </button>
        </div>
      );
    }

    return (
      <div
        className={`border-t border-chrome py-1.5 flex items-center justify-between gap-1 shrink-0 min-w-0 ${
          isNarrowWidth ? 'px-1.5' : 'px-2.5'
        }`}
      >
        <div className="flex items-center gap-1 min-w-0 flex-1 overflow-hidden">
          <button
            type="button"
            data-popover-trigger="shield"
            aria-label={shieldTooltip}
            aria-expanded={shieldOpen}
            title={shieldTooltip}
            onClick={onToggleShield}
            className={`aether-sidebar-pill h-7 rounded-ae-md inline-flex items-center gap-1 shrink-0 px-1.5 text-micro font-semibold tabular-nums whitespace-nowrap transition-[background-color,border-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.96] focus-visible:outline-none focus-visible:outline-offset-[-2px] focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent ${
              shieldOpen
                ? 'bg-tonal-teal-soft border-[color-mix(in_srgb,var(--aether-tonal-teal)_50%,transparent)] text-tonal-on-teal-soft'
                : shieldEnabled
                  ? 'text-tonal-teal'
                  : 'text-status-danger-fg bg-[color-mix(in_srgb,var(--aether-danger-bg)_75%,transparent)]'
            }`}
          >
            {shieldEnabled ? (
              <ShieldCheck className="w-3.5 h-3.5 shrink-0" strokeWidth={1.75} />
            ) : (
              <ShieldOff className="w-3.5 h-3.5 shrink-0" strokeWidth={1.75} />
            )}
            <span className="font-mono tabular-nums">{totalBlocked}</span>
            {!isNarrowWidth && (
              <span className="font-sans font-medium opacity-85">
                {t('shield.blockedShort')}
              </span>
            )}
          </button>

          <button
            type="button"
            onClick={() => void handleSleepIdle()}
            aria-label={sleepLabel}
            title={sleepTitle}
            className={`aether-sidebar-pill h-7 rounded-ae-md inline-flex items-center gap-1 min-w-0 px-1.5 text-caption font-medium text-chrome-secondary hover:text-chrome overflow-hidden transition-[background-color,border-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.96] focus-visible:outline-none focus-visible:outline-offset-[-2px] focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent ${
              isNarrowWidth ? 'shrink-0' : 'flex-1 max-w-fit'
            }`}
          >
            <Moon
              className="w-3.5 h-3.5 text-status-warning-fg shrink-0"
              strokeWidth={1.75}
            />
            {isNarrowWidth ? (
              hibernatedCount > 0 ? (
                <span className="font-mono tabular-nums text-micro text-chrome-muted">
                  {hibernatedCount}
                </span>
              ) : (
                <span className="sr-only">{t('tabs.sleepIdle')}</span>
              )
            ) : (
              <>
                <span className="truncate min-w-0">{t('tabs.sleepShort')}</span>
                {hibernatedCount > 0 && (
                  <span className="font-mono tabular-nums text-micro px-1 rounded-ae-xs bg-tonal-surface text-chrome-muted shrink-0">
                    {hibernatedCount}
                  </span>
                )}
              </>
            )}
          </button>
        </div>

        <button
          type="button"
          aria-label={t('menu.settings')}
          title={t('menu.settings')}
          onClick={onOpenSettings}
          className="btn-ghost w-7 h-7 rounded-ae-md shrink-0 text-chrome-secondary hover:text-chrome active:scale-[0.94] transition-[background-color,color,transform] duration-ae-micro ease-ae-out"
        >
          <Settings className="w-3.5 h-3.5" strokeWidth={1.75} />
        </button>
      </div>
    );
  }
);
VerticalRailFooter.displayName = 'VerticalRailFooter';
