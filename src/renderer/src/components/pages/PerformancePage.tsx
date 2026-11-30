import React from 'react';
import {
  Activity,
  Cpu,
  Flame,
  Gauge,
  Leaf,
  MemoryStick,
  Moon,
  Sun,
  XCircle,
  Zap,
} from 'lucide-react';
import type { EcoMode } from '@shared/types';
import { useBrowser } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { formatKB, formatMB } from '../../utils/format';
import { ToggleSwitch } from '../popovers/ShieldPopover';

export const PerformancePage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const { api, tabs, settings, metrics, showToast } = useBrowser();
  const { t } = useI18n();

  const ecoModes: { mode: EcoMode; label: string; desc: string; icon: React.ReactNode }[] = [
    { mode: 'performance', label: t('eco.performance'), desc: t('eco.performanceDesc'), icon: <Flame className="w-4 h-4 text-indigo-400" /> },
    { mode: 'balanced', label: t('eco.balanced'), desc: t('eco.balancedDesc'), icon: <Gauge className="w-4 h-4 text-cyan-400" /> },
    { mode: 'eco', label: t('eco.eco'), desc: t('eco.ecoDesc'), icon: <Leaf className="w-4 h-4 text-emerald-400" /> },
    { mode: 'ultra-eco', label: t('eco.ultraEco'), desc: t('eco.ultraEcoDesc'), icon: <Zap className="w-4 h-4 text-amber-400" /> },
  ];

  const handleHibernateAll = async () => {
    const count = await api.tabs.hibernateInactive();
    showToast(count > 0 ? `Hibernated ${count} inactive tab(s)` : 'No eligible tabs to hibernate');
  };

  return (
    <div className={`h-full overflow-y-auto bg-chrome-bg text-chrome ${compact ? 'p-4' : 'p-8'}`}>
      <div className={`${compact ? '' : 'max-w-5xl mx-auto'} space-y-6`}>
        {/* Header */}
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h1 className="text-xl font-bold flex items-center gap-2">
              <Activity className="w-5 h-5 text-emerald-400" />
              {t('perf.title')}
            </h1>
            <p className="text-[12px] text-chrome-muted">{t('perf.subtitle')}</p>
          </div>
          <button
            type="button"
            onClick={handleHibernateAll}
            className="flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-accent text-white text-[12px] font-semibold hover:opacity-90"
          >
            <Moon className="w-3.5 h-3.5" />
            {t('eco.hibernateNow')}
          </button>
        </div>

        {/* Metric Cards */}
        <div className={`grid gap-3 ${compact ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-4'}`}>
          <MetricCard
            icon={<Cpu className="w-4 h-4 text-accent" />}
            label={t('perf.totalCpu')}
            value={metrics ? `${metrics.totalCpuPercent.toFixed(1)}%` : '0.0%'}
            sub={metrics ? `GPU: ${metrics.gpuCpuPercent.toFixed(1)}%` : 'Idle'}
          />
          <MetricCard
            icon={<MemoryStick className="w-4 h-4 text-cyan-400" />}
            label={t('perf.totalRam')}
            value={metrics ? formatMB(metrics.totalMemoryMB) : '—'}
            sub={metrics ? `GPU: ${formatMB(metrics.gpuMemoryMB)}` : '—'}
          />
          <MetricCard
            icon={<Moon className="w-4 h-4 text-amber-400" />}
            label={t('perf.ramSaved')}
            value={metrics ? formatMB(metrics.estimatedMemorySavedMB) : '0 MB'}
            sub={`${metrics?.hibernatedTabCount ?? 0} ${t('eco.sleeping')}`}
          />
          <MetricCard
            icon={<Leaf className="w-4 h-4 text-emerald-400" />}
            label={t('perf.ecoProfile')}
            value={settings.eco.mode.toUpperCase()}
            sub={`BG Cap: ${settings.eco.backgroundFrameRate} FPS`}
          />
        </div>

        {/* Eco Profile Switcher */}
        <div className="rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-4">
          <h2 className="text-[13px] font-semibold">Eco Mode Policy</h2>
          <div className={`grid gap-2 ${compact ? 'grid-cols-2' : 'grid-cols-4'}`}>
            {ecoModes.map((m) => (
              <button
                key={m.mode}
                type="button"
                onClick={() => api.performance.setEcoMode(m.mode)}
                className={`p-3 rounded-xl border text-left transition-colors ${
                  settings.eco.mode === m.mode
                    ? 'border-accent bg-accent-soft'
                    : 'border-chrome bg-chrome-bg hover:bg-chrome-hover'
                }`}
              >
                <div className="flex items-center gap-2 font-semibold text-[12px]">
                  {m.icon}
                  {m.label}
                </div>
                <div className="text-[11px] text-chrome-muted mt-1">{m.desc}</div>
              </button>
            ))}
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-2 border-t border-chrome text-[12px]">
            <div className="flex items-center justify-between">
              <span>Auto-Hibernate Idle Timeout (min)</span>
              <select
                value={settings.eco.hibernateAfterMinutes}
                onChange={(e) =>
                  api.performance.updateEcoPolicy({
                    hibernateAfterMinutes: Number(e.target.value),
                  })
                }
                className="px-2 py-1 rounded bg-chrome-bg border border-chrome text-[12px]"
              >
                <option value={0}>Disabled</option>
                <option value={2}>2 min</option>
                <option value={5}>5 min</option>
                <option value={15}>15 min</option>
                <option value={30}>30 min</option>
                <option value={60}>60 min</option>
              </select>
            </div>
            <div className="flex items-center justify-between">
              <span>Throttle Background Tabs</span>
              <ToggleSwitch
                checked={settings.eco.throttleBackgroundTabs}
                onChange={(v) => api.performance.updateEcoPolicy({ throttleBackgroundTabs: v })}
              />
            </div>
            <div className="flex items-center justify-between">
              <span>Block Heavy Autoplay Media</span>
              <ToggleSwitch
                checked={settings.eco.blockHeavyMedia}
                onChange={(v) => api.performance.updateEcoPolicy({ blockHeavyMedia: v })}
              />
            </div>
            <div className="flex items-center justify-between">
              <span>Aggressive Memory GC</span>
              <ToggleSwitch
                checked={settings.eco.aggressiveGc}
                onChange={(v) => api.performance.updateEcoPolicy({ aggressiveGc: v })}
              />
            </div>
          </div>
        </div>

        {/* Live Task Manager Table */}
        <div className="rounded-2xl bg-chrome-surface border border-chrome overflow-hidden">
          <div className="px-4 py-3 border-b border-chrome flex items-center justify-between">
            <h2 className="text-[13px] font-semibold">Tabs & Browser Processes</h2>
            <span className="text-[11px] text-chrome-muted">
              {(metrics?.processes.length ?? 0)} processes • {tabs.length} tabs
            </span>
          </div>
          <div className="overflow-x-auto">
            <table className="w-full text-left text-[12px]">
              <thead className="bg-chrome-elevated text-chrome-muted text-[11px] uppercase">
                <tr>
                  <th className="px-4 py-2">Task / Process</th>
                  <th className="px-3 py-2">Type</th>
                  <th className="px-3 py-2 text-right">CPU</th>
                  <th className="px-3 py-2 text-right">Memory</th>
                  <th className="px-4 py-2 text-right">Actions</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-[var(--aether-border)]">
                {/* System / GPU / Main processes */}
                {(metrics?.processes ?? [])
                  .filter((p) => !p.tabId)
                  .map((proc) => (
                    <tr key={`proc-${proc.pid}`} className="hover:bg-chrome-hover/50">
                      <td className="px-4 py-2.5 font-medium truncate max-w-[260px]">
                        {proc.name} <span className="text-[10px] text-chrome-muted">PID {proc.pid}</span>
                      </td>
                      <td className="px-3 py-2.5">
                        <span className="px-2 py-0.5 rounded bg-chrome-elevated text-[10px]">
                          {proc.type}
                        </span>
                      </td>
                      <td className="px-3 py-2.5 text-right tabular-nums">
                        {proc.cpuPercent.toFixed(1)}%
                      </td>
                      <td className="px-3 py-2.5 text-right tabular-nums">
                        {formatKB(proc.memoryKB)}
                      </td>
                      <td className="px-4 py-2.5 text-right text-chrome-muted text-[11px]">
                        Core
                      </td>
                    </tr>
                  ))}

                {/* All Tabs */}
                {tabs.map((tab) => (
                  <tr key={tab.id} className="hover:bg-chrome-hover/50">
                    <td className="px-4 py-2.5 max-w-[260px]">
                      <div className="font-medium truncate flex items-center gap-1.5">
                        {tab.isHibernated && <Moon className="w-3.5 h-3.5 text-amber-400 shrink-0" />}
                        <span className="truncate">{tab.title || tab.url}</span>
                      </div>
                    </td>
                    <td className="px-3 py-2.5">
                      {tab.isHibernated ? (
                        <span className="px-2 py-0.5 rounded bg-amber-500/15 text-amber-400 text-[10px] font-medium">
                          Hibernated
                        </span>
                      ) : (
                        <span className="px-2 py-0.5 rounded bg-emerald-500/15 text-emerald-400 text-[10px] font-medium">
                          Active Tab
                        </span>
                      )}
                    </td>
                    <td className="px-3 py-2.5 text-right tabular-nums">
                      {tab.isHibernated ? '0.0%' : `${tab.cpuPercent.toFixed(1)}%`}
                    </td>
                    <td className="px-3 py-2.5 text-right tabular-nums">
                      {tab.isHibernated ? '< 1 MB' : formatKB(tab.memoryKB)}
                    </td>
                    <td className="px-4 py-2.5 text-right">
                      <div className="inline-flex items-center gap-1">
                        <button
                          type="button"
                          title={tab.isHibernated ? 'Wake tab' : 'Hibernate tab'}
                          onClick={() =>
                            tab.isHibernated ? api.tabs.wake(tab.id) : api.tabs.hibernate(tab.id)
                          }
                          className="p-1 rounded hover:bg-chrome-elevated text-amber-400"
                        >
                          {tab.isHibernated ? (
                            <Sun className="w-3.5 h-3.5" />
                          ) : (
                            <Moon className="w-3.5 h-3.5" />
                          )}
                        </button>
                        {!tab.isPinned && (
                          <button
                            type="button"
                            title="Kill / Close tab"
                            onClick={() => api.tabs.close(tab.id)}
                            className="p-1 rounded hover:bg-rose-500/20 text-rose-400"
                          >
                            <XCircle className="w-3.5 h-3.5" />
                          </button>
                        )}
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      </div>
    </div>
  );
};

const MetricCard: React.FC<{
  icon: React.ReactNode;
  label: string;
  value: string;
  sub: string;
}> = ({ icon, label, value, sub }) => (
  <div className="p-4 rounded-2xl bg-chrome-surface border border-chrome space-y-1">
    <div className="flex items-center justify-between text-[11px] text-chrome-muted">
      <span>{label}</span>
      {icon}
    </div>
    <div className="text-xl font-bold tabular-nums">{value}</div>
    <div className="text-[11px] text-chrome-muted">{sub}</div>
  </div>
);
