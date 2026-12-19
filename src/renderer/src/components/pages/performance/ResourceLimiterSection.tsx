import React from 'react';
import { Cpu, MemoryStick, Network, Sliders } from 'lucide-react';
import type { ResourceLimiterConfig } from '@shared/types';
import { useI18n } from '../../../i18n';
import { formatMB } from '../../../utils/format';
import { ToggleSwitch } from '../../ToggleSwitch';

export const ResourceLimiterSection: React.FC<{
  compact: boolean;
  limiter: ResourceLimiterConfig;
  onCommit: (patch: Partial<ResourceLimiterConfig>) => Promise<void>;
  onSchedule: (patch: Partial<ResourceLimiterConfig>) => void;
}> = React.memo(({ compact, limiter, onCommit, onSchedule }) => {
  const { t } = useI18n();
  const anyLimiterActive =
    limiter.cpuLimitEnabled || limiter.ramLimitEnabled || limiter.networkLimitEnabled;

  return (
    <div className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] p-5 space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h2 className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)] flex items-center gap-2">
            <Sliders className="w-3.5 h-3.5" />
            {t('limiter.title')}
            {anyLimiterActive && (
              <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-semibold normal-case">
                {t('limiter.activeBadge')}
              </span>
            )}
          </h2>
          <p className="text-[11.5px] text-chrome-muted mt-0.5">{t('limiter.subtitle')}</p>
        </div>
      </div>

      <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 md:grid-cols-3'}`}>
        {/* CPU Limiter */}
        <div
          className={`rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] p-3.5 space-y-3 ${
            limiter.cpuLimitEnabled ? 'ring-2 ring-[var(--aether-tonal-indigo)]' : ''
          }`}
        >
          <div className="flex items-center justify-between gap-2">
            <span className="text-[12px] font-semibold flex items-center gap-1.5">
              <Cpu className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)]" />
              {t('limiter.cpuLimit')}
            </span>
            <ToggleSwitch
              ariaLabel={t('limiter.cpuLimit')}
              checked={limiter.cpuLimitEnabled}
              onChange={(v) => void onCommit({ cpuLimitEnabled: v })}
            />
          </div>
          <div className="space-y-1.5">
            <div className="flex items-center justify-between text-[11px] text-chrome-muted">
              <span>{t('limiter.cpuCap', { percent: limiter.cpuLimitPercent })}</span>
              <span className="font-mono tabular-nums text-[var(--aether-tonal-teal)] font-semibold">
                {limiter.cpuLimitPercent}%
              </span>
            </div>
            <input
              type="range"
              min={10}
              max={100}
              step={5}
              aria-label={t('limiter.cpuLimit')}
              disabled={!limiter.cpuLimitEnabled}
              value={limiter.cpuLimitPercent}
              onChange={(e) => onSchedule({ cpuLimitPercent: Number(e.target.value) })}
              className="w-full accent-[var(--aether-accent)] disabled:opacity-40"
            />
            <div className="flex justify-between font-mono text-[11px] text-chrome-muted tabular-nums">
              <span>10%</span>
              <span>50%</span>
              <span>100%</span>
            </div>
          </div>
        </div>

        {/* RAM Limiter */}
        <div
          className={`rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] p-3.5 space-y-3 ${
            limiter.ramLimitEnabled ? 'ring-2 ring-[var(--aether-tonal-indigo)]' : ''
          }`}
        >
          <div className="flex items-center justify-between gap-2">
            <span className="text-[12px] font-semibold flex items-center gap-1.5">
              <MemoryStick className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
              {t('limiter.ramLimit')}
            </span>
            <ToggleSwitch
              ariaLabel={t('limiter.ramLimit')}
              checked={limiter.ramLimitEnabled}
              onChange={(v) => void onCommit({ ramLimitEnabled: v })}
            />
          </div>
          <div className="space-y-1.5">
            <div className="flex items-center justify-between text-[11px] text-chrome-muted">
              <span>{t('limiter.ramCap', { mb: limiter.ramLimitMb })}</span>
              <span className="font-mono tabular-nums text-[var(--aether-tonal-teal)] font-semibold">
                {formatMB(limiter.ramLimitMb)}
              </span>
            </div>
            <input
              type="range"
              min={256}
              max={16384}
              step={256}
              aria-label={t('limiter.ramLimit')}
              disabled={!limiter.ramLimitEnabled}
              value={limiter.ramLimitMb}
              onChange={(e) => onSchedule({ ramLimitMb: Number(e.target.value) })}
              className="w-full accent-[var(--aether-accent)] disabled:opacity-40"
            />
            <div className="flex items-center justify-between gap-2 pt-1 text-[11px] text-chrome-muted">
              <span className="leading-snug">{t('limiter.ramHardLimit')}</span>
              <ToggleSwitch
                ariaLabel={t('limiter.ramHardLimit')}
                checked={limiter.ramHardLimit}
                disabled={!limiter.ramLimitEnabled}
                onChange={(v) => void onCommit({ ramHardLimit: v })}
              />
            </div>
          </div>
        </div>

        {/* Network Limiter */}
        <div
          className={`rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] p-3.5 space-y-3 ${
            limiter.networkLimitEnabled ? 'ring-2 ring-[var(--aether-tonal-indigo)]' : ''
          }`}
        >
          <div className="flex items-center justify-between gap-2">
            <span className="text-[12px] font-semibold flex items-center gap-1.5">
              <Network className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
              {t('limiter.networkLimit')}
            </span>
            <ToggleSwitch
              ariaLabel={t('limiter.networkLimit')}
              checked={limiter.networkLimitEnabled}
              onChange={(v) => void onCommit({ networkLimitEnabled: v })}
            />
          </div>
          <div className="grid grid-cols-2 gap-2 text-[11px]">
            <label className="space-y-1">
              <span className="text-chrome-muted block truncate">{t('limiter.downloadCap')}</span>
              <div className="flex items-center gap-1">
                <input
                  type="number"
                  min={0}
                  step={64}
                  disabled={!limiter.networkLimitEnabled}
                  value={limiter.networkDownloadKbps > 0 ? limiter.networkDownloadKbps : ''}
                  placeholder={t('limiter.unlimited')}
                  onChange={(e) => {
                    const raw = e.target.value.trim();
                    onSchedule({
                      networkDownloadKbps:
                        raw === '' ? 0 : Math.max(0, Math.floor(Number(raw) || 0)),
                    });
                  }}
                  className="w-full min-w-0 px-2 py-1 rounded-r-md bg-[var(--aether-tonal-surface)] border border-transparent focus:border-accent text-[12px] font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 disabled:opacity-40"
                />
                <span className="text-[11px] text-chrome-muted shrink-0">
                  {t('perf.kbpsUnit')}
                </span>
              </div>
            </label>
            <label className="space-y-1">
              <span className="text-chrome-muted block truncate">{t('limiter.uploadCap')}</span>
              <div className="flex items-center gap-1">
                <input
                  type="number"
                  min={0}
                  step={64}
                  disabled={!limiter.networkLimitEnabled}
                  value={limiter.networkUploadKbps > 0 ? limiter.networkUploadKbps : ''}
                  placeholder={t('limiter.unlimited')}
                  onChange={(e) => {
                    const raw = e.target.value.trim();
                    onSchedule({
                      networkUploadKbps:
                        raw === '' ? 0 : Math.max(0, Math.floor(Number(raw) || 0)),
                    });
                  }}
                  className="w-full min-w-0 px-2 py-1 rounded-r-md bg-[var(--aether-tonal-surface)] border border-transparent focus:border-accent text-[12px] font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 disabled:opacity-40"
                />
                <span className="text-[11px] text-chrome-muted shrink-0">
                  {t('perf.kbpsUnit')}
                </span>
              </div>
            </label>
          </div>
          <div className="flex flex-wrap gap-1">
            {[
              { label: '512 KB/s', down: 512, up: 256 },
              { label: '2 MB/s', down: 2048, up: 1024 },
              { label: '10 MB/s', down: 10240, up: 5120 },
              { label: t('limiter.unlimited'), down: 0, up: 0 },
            ].map((preset) => (
              <button
                key={preset.label}
                type="button"
                disabled={!limiter.networkLimitEnabled}
                onClick={() =>
                  void onCommit({
                    networkDownloadKbps: preset.down,
                    networkUploadKbps: preset.up,
                  })
                }
                className="px-2 py-0.5 rounded-[8px] bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-[11px] font-mono text-chrome-muted hover:text-chrome disabled:opacity-40"
              >
                {preset.label}
              </button>
            ))}
          </div>
        </div>
      </div>
    </div>
  );
});
ResourceLimiterSection.displayName = 'ResourceLimiterSection';
