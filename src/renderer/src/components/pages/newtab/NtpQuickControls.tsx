import React from 'react';
import { Cpu, GlobeLock, Moon, Sparkles } from 'lucide-react';
import { useI18n } from '../../../i18n';
import { useApi, useOverlayCore, useToast, useTunnel } from '../../../store/useBrowserStore';

export const NtpQuickControls: React.FC = React.memo(() => {
  const api = useApi();
  const { showToast } = useToast();
  const { tunnelStatus } = useTunnel();
  const { setActivePopover } = useOverlayCore();
  const { t } = useI18n();

  return (
    <section className="aether-ntp-surface rounded-2xl border border-chrome px-4 py-2.5 flex flex-wrap items-center justify-between gap-3">
      <div className="flex flex-wrap items-center gap-3 text-[11.5px]">
        <span className="inline-flex items-center gap-1.5 font-semibold text-chrome">
          <Cpu className="w-3.5 h-3.5 text-accent" />
          {t('newtab.quickControls')}
        </span>
      </div>

      <div className="flex flex-wrap items-center gap-1.5">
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
          className="aether-btn-secondary text-[11px] py-1 px-2.5 rounded-xl"
        >
          <Moon className="w-3 h-3 text-[var(--aether-warning-fg)]" />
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
          className="aether-btn-secondary text-[11px] py-1 px-2.5 rounded-xl"
        >
          <Sparkles className="w-3 h-3 text-[var(--aether-success-fg)]" />
          <span>{t('limiter.trimMemory')}</span>
        </button>
        <button
          type="button"
          onClick={() => setActivePopover('tunnel')}
          className="aether-btn-secondary text-[11px] py-1 px-2.5 rounded-xl"
        >
          <GlobeLock className="w-3 h-3 text-accent" />
          <span>
            {t('tunnel.title')} · {tunnelStatus.mode.toUpperCase()}
          </span>
        </button>
      </div>
    </section>
  );
});
NtpQuickControls.displayName = 'NtpQuickControls';
