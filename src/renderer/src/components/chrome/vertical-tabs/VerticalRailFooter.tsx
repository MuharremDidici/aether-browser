import React from 'react';
import { Moon, Settings, Shield } from 'lucide-react';
import { useApi, useShieldStats, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';

export const VerticalRailShieldStrip: React.FC = React.memo(() => {
  const { shieldStats } = useShieldStats();
  const { t } = useI18n();
  const totalBlocked = shieldStats?.totalBlocked ?? 0;
  return (
    <div className="mx-2 mb-1.5 px-2.5 py-1.5 rounded-lg bg-[var(--aether-tonal-surface)] flex items-center justify-between gap-2 text-[11px] shrink-0">
      <div className="flex items-center gap-1.5 min-w-0">
        <Shield className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
        <span className="truncate font-medium text-chrome">{t('shell.shieldActive')}</span>
      </div>
      <span className="font-mono text-[11px] tabular-nums text-[var(--aether-tonal-teal)] shrink-0">
        {t('shell.blockedCount', { count: String(totalBlocked) })}
      </span>
    </div>
  );
});
VerticalRailShieldStrip.displayName = 'VerticalRailShieldStrip';

interface VerticalRailFooterProps {
  verticalTabsCollapsed: boolean;
  isNarrowWidth: boolean;
  hibernatedCount: number;
  onOpenSettings: () => void;
}

export const VerticalRailFooter: React.FC<VerticalRailFooterProps> = React.memo(
  ({ verticalTabsCollapsed, isNarrowWidth, hibernatedCount, onOpenSettings }) => {
    const api = useApi();
    const { showToast } = useToast();
    const { t } = useI18n();

    return (
      <div className="h-[36px] px-2 border-t border-chrome flex items-center justify-between gap-1 shrink-0">
        <button
          type="button"
          onClick={async () => {
            try {
              const count = await api.tabs.hibernateInactive();
              showToast(
                count > 0 ? `${count} ${t('tabs.hibernated')}` : t('eco.hibernateNow'),
                'success'
              );
            } catch {
              showToast(t('common.actionFailed'), 'error');
            }
          }}
          aria-label={t('tabs.sleepIdle')}
          title={t('eco.hibernateNow')}
          className={`btn-ghost h-7 gap-1.5 text-[11px] shrink-0 ${
            verticalTabsCollapsed ? 'w-9 mx-auto' : isNarrowWidth ? 'w-7 px-0' : 'px-2 min-w-0'
          }`}
        >
          <Moon className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0" />
          {!verticalTabsCollapsed && (
            <span className={isNarrowWidth ? 'sr-only' : 'truncate'}>
              {hibernatedCount > 0
                ? `${t('tabs.sleepIdle')} (${hibernatedCount})`
                : t('tabs.sleepIdle')}
            </span>
          )}
        </button>

        {!verticalTabsCollapsed && (
          <button
            type="button"
            aria-label={t('menu.settings')}
            title={t('menu.settings')}
            onClick={onOpenSettings}
            className="btn-ghost w-7 h-7 shrink-0"
          >
            <Settings className="w-3.5 h-3.5" />
          </button>
        )}
      </div>
    );
  }
);
VerticalRailFooter.displayName = 'VerticalRailFooter';
