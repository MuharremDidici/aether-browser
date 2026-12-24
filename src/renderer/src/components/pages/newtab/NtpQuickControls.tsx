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
    <section className="rounded-ae-2xl bg-tonal-surface-low px-4 py-3 flex flex-wrap items-center justify-between gap-3">
      <div className="flex flex-wrap items-center gap-3 text-micro">
        <span className="inline-flex items-center gap-1.5 text-caption font-semibold text-chrome-secondary">
          <Cpu className="w-3.5 h-3.5 text-tonal-teal" />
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
          className="inline-flex items-center gap-1.5 text-micro font-medium py-1.5 px-3 rounded-ae-md bg-tonal-surface hover:bg-tonal-surface-high text-chrome transition-colors"
        >
          <Moon className="w-3 h-3 text-tonal-indigo" />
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
          className="inline-flex items-center gap-1.5 text-micro font-medium py-1.5 px-3 rounded-ae-md bg-tonal-surface hover:bg-tonal-surface-high text-chrome transition-colors"
        >
          <Eraser className="w-3 h-3 text-tonal-teal" />
          <span>{t('limiter.trimMemory')}</span>
        </button>
        <button
          type="button"
          onClick={() => setActivePopover('tunnel')}
          className="inline-flex items-center gap-1.5 text-micro font-medium py-1.5 px-3 rounded-ae-md bg-tonal-surface hover:bg-tonal-surface-high text-chrome transition-colors"
        >
          <GlobeLock className="w-3 h-3 text-tonal-teal" />
          <span>
            {t('tunnel.title')} ·{' '}
            <span className="font-mono text-tonal-teal">
              {tunnelStatus.mode.toUpperCase()}
            </span>
          </span>
        </button>
      </div>
    </section>
  );
});
NtpQuickControls.displayName = 'NtpQuickControls';
