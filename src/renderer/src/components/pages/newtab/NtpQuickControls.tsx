import React from 'react';
import { Cpu, Eraser, GlobeLock, Moon } from 'lucide-react';
import { useI18n } from '../../../i18n';
import { useApi, useOverlayCore, useToast, useTunnel } from '../../../store/useBrowserStore';

export const NtpQuickControls: React.FC = React.memo(() => {
  const api = useApi();
  const { showToast } = useToast();
  const { tunnelStatus } = useTunnel();
  const { setActivePopover } = useOverlayCore();
  const { t } = useI18n();

  return (
    <section className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] px-4 py-3 flex flex-wrap items-center justify-between gap-3">
      <div className="flex flex-wrap items-center gap-3 text-[11.5px]">
        <span className="inline-flex items-center gap-1.5 font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
          <Cpu className="w-3.5 h-3.5" />
          {t('newtab.quickControls')}
        </span>
      </div>

      <div className="flex flex-wrap items-center gap-2">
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
          className="inline-flex items-center gap-1.5 text-[11.5px] font-medium py-1.5 px-3 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-chrome transition-colors"
        >
          <Moon className="w-3 h-3 text-[var(--aether-tonal-indigo)]" />
          <span>{t('eco.hibernateNow')}</span>
        </button>
        <button
          type="button"
          onClick={async () => {
            try {
              const res = await api.performance.trimMemory();
              showToast(
                t('limiter.memoryTrimmed', { mb: Math.round(res?.freedMB ?? 0) }),
                'success'
              );
            } catch {
              showToast(t('common.actionFailed'), 'error');
            }
          }}
          className="inline-flex items-center gap-1.5 text-[11.5px] font-medium py-1.5 px-3 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-chrome transition-colors"
        >
          <Eraser className="w-3 h-3 text-[var(--aether-tonal-teal)]" />
          <span>{t('limiter.trimMemory')}</span>
        </button>
        <button
          type="button"
          onClick={() => setActivePopover('tunnel')}
          className="inline-flex items-center gap-1.5 text-[11.5px] font-medium py-1.5 px-3 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-chrome transition-colors"
        >
          <GlobeLock className="w-3 h-3 text-[var(--aether-tonal-teal)]" />
          <span>
            {t('tunnel.title')} ·{' '}
            <span className="font-mono text-[var(--aether-tonal-teal)]">
              {tunnelStatus.mode.toUpperCase()}
            </span>
          </span>
        </button>
      </div>
    </section>
  );
});
NtpQuickControls.displayName = 'NtpQuickControls';
