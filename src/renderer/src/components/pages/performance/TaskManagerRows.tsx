import React from 'react';
import { Moon, Square, Sun, XCircle } from 'lucide-react';
import { useI18n } from '../../../i18n';
import { formatKB } from '../../../utils/format';

export const CoreProcessRow: React.FC<{
  proc: { pid: number; name: string; type: string; cpuPercent: number; memoryKB: number };
  compact: boolean;
}> = React.memo(({ proc, compact }) => {
  const { t } = useI18n();
  return (
    <tr className="hover:bg-chrome-hover/50">
      <td className="px-4 py-2.5 font-medium truncate max-w-[200px] sm:max-w-[260px]">
        {proc.name}{' '}
        <span className="text-[11px] text-chrome-muted font-mono">
          {t('perf.pidLabel', { pid: proc.pid })}
        </span>
      </td>
      {!compact && (
        <td className="px-3 py-2.5">
          <span className="px-2 py-0.5 rounded bg-chrome-elevated text-[11px]">{proc.type}</span>
        </td>
      )}
      <td className="px-3 py-2.5 text-end tabular-nums">{proc.cpuPercent.toFixed(1)}%</td>
      <td className="px-3 py-2.5 text-end tabular-nums">{formatKB(proc.memoryKB)}</td>
      <td className="px-4 py-2.5 text-end text-chrome-muted text-[11px]">{t('perf.core')}</td>
    </tr>
  );
});
CoreProcessRow.displayName = 'CoreProcessRow';

export const TabTaskRow: React.FC<{
  tabId: string;
  isHibernated: boolean;
  isSuspended: boolean;
  isPinned: boolean;
  pid?: number;
  cpuVal: number;
  memKB: number;
  maxTaskMemKB: number;
  tabLabel: string;
  compact: boolean;
  confirmingKill: boolean;
  onActivate: (tabId: string) => void;
  onToggleHibernate: (tabId: string, isHibernated: boolean) => void;
  onRequestKill: (tabId: string) => void;
  onCancelKill: () => void;
  onConfirmKill: (tabId: string, title: string) => void;
  onCloseTab: (tabId: string) => void;
}> = React.memo(
  ({
    tabId,
    isHibernated,
    isSuspended,
    isPinned,
    pid,
    cpuVal,
    memKB,
    maxTaskMemKB,
    tabLabel,
    compact,
    confirmingKill,
    onActivate,
    onToggleHibernate,
    onRequestKill,
    onCancelKill,
    onConfirmKill,
    onCloseTab,
  }) => {
    const { t } = useI18n();
    return (
      <tr className="hover:bg-chrome-hover/50">
        <td className="px-4 py-2.5 max-w-[200px] sm:max-w-[260px]">
          <button
            type="button"
            onClick={() => onActivate(tabId)}
            className="w-full text-start cursor-pointer hover:text-accent focus-visible:outline-none focus-visible:underline"
          >
            <div className="font-medium truncate flex items-center gap-1.5">
              {isHibernated && (
                <Moon className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0" />
              )}
              <span className="truncate">{tabLabel}</span>
            </div>
            {pid !== undefined && (
              <div className="text-[11px] text-chrome-muted font-mono">
                {t('perf.pidLabel', { pid })}
              </div>
            )}
          </button>
        </td>
        {!compact && (
          <td className="px-3 py-2.5">
            {isHibernated ? (
              <span className="px-2 py-0.5 rounded bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-[11px] font-medium">
                {t('tabs.hibernated')}
              </span>
            ) : isSuspended ? (
              <span className="px-2 py-0.5 rounded bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)] text-[11px] font-medium">
                {t('eco.sleeping')}
              </span>
            ) : (
              <span className="px-2 py-0.5 rounded bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] text-[11px] font-medium">
                {t('perf.activeTab')}
              </span>
            )}
          </td>
        )}
        <td className="px-3 py-2.5 text-end tabular-nums">{cpuVal.toFixed(1)}%</td>
        <td className="px-3 py-2.5 text-end tabular-nums">
          <div className="inline-flex flex-col items-end gap-1">
            <span>{isHibernated ? t('common.lessThanOneMb') : formatKB(memKB)}</span>
            {!isHibernated && memKB > 0 && (
              <div className="w-16 h-1 rounded-full bg-chrome-bg overflow-hidden">
                <div
                  className="h-full bg-accent rounded-full"
                  style={{
                    width: `${Math.min(100, Math.max(6, Math.round((memKB / maxTaskMemKB) * 100)))}%`,
                  }}
                />
              </div>
            )}
          </div>
        </td>
        <td className="px-4 py-2.5 text-end">
          <div className="inline-flex items-center gap-1">
            <button
              type="button"
              aria-label={`${isHibernated ? t('tabs.wake') : t('tabs.hibernate')}: ${tabLabel}`}
              title={isHibernated ? t('tabs.wake') : t('tabs.hibernate')}
              onClick={() => onToggleHibernate(tabId, isHibernated)}
              className="p-1 rounded hover:bg-chrome-elevated text-[var(--aether-warning-fg)]"
            >
              {isHibernated ? <Sun className="w-3.5 h-3.5" /> : <Moon className="w-3.5 h-3.5" />}
            </button>
            {!isHibernated &&
              (confirmingKill ? (
                <div className="inline-flex items-center gap-1">
                  <button
                    type="button"
                    aria-label={`${t('common.confirm')} ${t('limiter.killTab')}: ${tabLabel}`}
                    onClick={() => onConfirmKill(tabId, tabLabel)}
                    className="px-1.5 py-0.5 rounded bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[11px] font-semibold"
                  >
                    {t('common.confirm')}
                  </button>
                  <button
                    type="button"
                    aria-label={t('common.cancel')}
                    onClick={onCancelKill}
                    className="px-1.5 py-0.5 rounded bg-chrome-surface border border-chrome text-[11px]"
                  >
                    {t('common.cancel')}
                  </button>
                </div>
              ) : (
                <button
                  type="button"
                  aria-label={`${t('limiter.killTab')}: ${tabLabel}`}
                  title={t('limiter.killTab')}
                  onClick={() => onRequestKill(tabId)}
                  className="p-1 rounded hover:bg-[var(--aether-warning-bg)] text-chrome-muted hover:text-[var(--aether-warning-fg)]"
                >
                  <Square className="w-3.5 h-3.5" />
                </button>
              ))}
            {!isPinned && (
              <button
                type="button"
                aria-label={`${t('tabs.closeTab')}: ${tabLabel}`}
                title={t('tabs.closeTab')}
                onClick={() => onCloseTab(tabId)}
                className="p-1 rounded hover:bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]"
              >
                <XCircle className="w-3.5 h-3.5" />
              </button>
            )}
          </div>
        </td>
      </tr>
    );
  }
);
TabTaskRow.displayName = 'TabTaskRow';
