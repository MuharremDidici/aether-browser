import React from 'react';
import { Activity, Cpu, Flame, Gauge, Leaf, Moon, Zap } from 'lucide-react';
import type { EcoMode } from '@shared/types';
import { useBrowser } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { formatMB } from '../../utils/format';

const ECO_PROFILES: {
  mode: EcoMode;
  label: string;
  desc: string;
  icon: React.ReactNode;
  accent: string;
}[] = [
  {
    mode: 'performance',
    label: 'Performance',
    desc: '60 FPS background • No auto-sleep',
    icon: <Flame className="w-4 h-4 text-indigo-400" />,
    accent: 'border-indigo-500/50 bg-indigo-500/10',
  },
  {
    mode: 'balanced',
    label: 'Balanced',
    desc: '15 FPS background • Sleep after 15m',
    icon: <Gauge className="w-4 h-4 text-cyan-400" />,
    accent: 'border-cyan-500/50 bg-cyan-500/10',
  },
  {
    mode: 'eco',
    label: 'Eco',
    desc: '5 FPS background • Sleep after 5m',
    icon: <Leaf className="w-4 h-4 text-emerald-400" />,
    accent: 'border-emerald-500/50 bg-emerald-500/10',
  },
  {
    mode: 'ultra-eco',
    label: 'Ultra-Eco',
    desc: '1 FPS • Sleep 2m • Block heavy media',
    icon: <Zap className="w-4 h-4 text-amber-400" />,
    accent: 'border-amber-500/50 bg-amber-500/10',
  },
];

export const EcoPopover: React.FC = () => {
  const {
    api,
    activePopover,
    setActivePopover,
    settings,
    metrics,
    openInternalPage,
    showToast,
  } = useBrowser();
  const { t } = useI18n();

  if (activePopover !== 'eco') return null;

  const ecoLabels: Record<EcoMode, { label: string; desc: string }> = {
    performance: { label: t('eco.performance'), desc: t('eco.performanceDesc') },
    balanced: { label: t('eco.balanced'), desc: t('eco.balancedDesc') },
    eco: { label: t('eco.eco'), desc: t('eco.ecoDesc') },
    'ultra-eco': { label: t('eco.ultraEco'), desc: t('eco.ultraEcoDesc') },
  };

  return (
    <div className="fixed inset-0 z-50" onClick={() => setActivePopover('none')}>
      <div
        className="surface-popover fixed top-[84px] right-16 w-80 rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Cpu className="w-4 h-4 text-emerald-400" />
            <span className="text-[14px] font-semibold">{t('eco.title')}</span>
          </div>
          <span className="text-[11px] font-mono text-emerald-400">
            {metrics ? `${metrics.totalCpuPercent.toFixed(1)}% CPU` : '—'}
          </span>
        </div>

        {/* Live telemetry bar */}
        <div className="grid grid-cols-3 gap-1.5 text-center">
          <div className="rounded-xl bg-chrome-bg border border-chrome p-2">
            <div className="text-[13px] font-bold tabular-nums">
              {metrics ? formatMB(metrics.totalMemoryMB) : '—'}
            </div>
            <div className="text-[10px] text-chrome-muted">{t('eco.ramUsed')}</div>
          </div>
          <div className="rounded-xl bg-chrome-bg border border-chrome p-2">
            <div className="text-[13px] font-bold text-emerald-400 tabular-nums">
              {metrics ? formatMB(metrics.estimatedMemorySavedMB) : '0 MB'}
            </div>
            <div className="text-[10px] text-chrome-muted">{t('eco.ramSaved')}</div>
          </div>
          <div className="rounded-xl bg-chrome-bg border border-chrome p-2">
            <div className="text-[13px] font-bold text-amber-400 tabular-nums">
              {metrics?.hibernatedTabCount ?? 0}
            </div>
            <div className="text-[10px] text-chrome-muted">{t('eco.sleeping')}</div>
          </div>
        </div>

        {/* 4 Eco Mode profile cards */}
        <div className="space-y-1.5">
          {ECO_PROFILES.map((p) => {
            const active = settings.eco.mode === p.mode;
            return (
              <button
                key={p.mode}
                type="button"
                onClick={() => api.performance.setEcoMode(p.mode)}
                className={`w-full flex items-center gap-2.5 px-3 py-2 rounded-xl border text-left transition-colors ${
                  active
                    ? p.accent
                    : 'border-chrome bg-chrome-bg hover:bg-chrome-hover'
                }`}
              >
                {p.icon}
                <div className="flex-1 min-w-0">
                  <div className="text-[12px] font-semibold">{ecoLabels[p.mode].label}</div>
                  <div className="text-[10px] text-chrome-muted">{ecoLabels[p.mode].desc}</div>
                </div>
                {active && (
                  <span className="text-[10px] font-semibold text-accent">{t('common.active')}</span>
                )}
              </button>
            );
          })}
        </div>

        {/* Hibernate Inactive Tabs Now */}
        <button
          type="button"
          onClick={async () => {
            const count = await api.tabs.hibernateInactive();
            showToast(
              count > 0
                ? `${count} ${t('tabs.hibernated')}`
                : t('eco.hibernateNow'),
              'success'
            );
            setActivePopover('none');
          }}
          className="w-full flex items-center justify-center gap-1.5 py-2 rounded-xl bg-accent text-white text-[12px] font-semibold hover:opacity-90"
        >
          <Moon className="w-3.5 h-3.5" />
          {t('eco.hibernateNow')}
        </button>

        <button
          type="button"
          onClick={() => openInternalPage('performance')}
          className="w-full flex items-center justify-center gap-1.5 py-1.5 rounded-lg bg-chrome-elevated hover:bg-chrome-hover text-[12px] text-chrome"
        >
          <Activity className="w-3.5 h-3.5" />
          {t('eco.openTaskManager')}
        </button>
      </div>
    </div>
  );
};
