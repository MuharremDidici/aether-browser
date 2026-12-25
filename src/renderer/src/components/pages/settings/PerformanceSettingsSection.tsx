import React from 'react';
import { Activity } from 'lucide-react';
import type { EcoMode } from '@shared/types';
import { useApi, useSettingsCore, useTabsActions } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { ToggleSwitch } from '../../ToggleSwitch';
import { SectionTitle, SettingCard, SettingRow } from '../../settings/SettingsPrimitives';

export const PerformanceSettingsSection: React.FC<{
  compact: boolean;
  onRunUpdate: (action: () => Promise<unknown>) => Promise<void>;
}> = ({ compact, onRunUpdate }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { openInternalPage } = useTabsActions();
  const { t } = useI18n();

  const ecoModeLabels: Record<EcoMode, string> = {
    performance: t('eco.performance'),
    balanced: t('eco.balanced'),
    eco: t('eco.eco'),
    'ultra-eco': t('eco.ultraEco'),
  };

  return (
    <>
      <SectionTitle title={t('settings.performance')} desc={t('settings.perfDesc')} />

      <SettingCard title={t('limiter.title')}>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="text-caption text-chrome-muted">{t('limiter.subtitle')}</div>
          <button
            type="button"
            onClick={() => void openInternalPage('performance')}
            className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold hover:opacity-95 transition-opacity"
          >
            <Activity className="w-3.5 h-3.5" />
            {t('eco.openTaskManager')}
          </button>
        </div>
      </SettingCard>

      <SettingCard title={t('settings.activeEcoProfile')}>
        <div className={`grid gap-2.5 ${compact ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-4'}`}>
          {(['performance', 'balanced', 'eco', 'ultra-eco'] as EcoMode[]).map((m) => (
            <button
              key={m}
              type="button"
              aria-pressed={settings.eco.mode === m}
              onClick={() => void onRunUpdate(() => api.performance.setEcoMode(m))}
              className={`py-2.5 px-3 rounded-ae-lg text-caption font-medium shadow-ae-rest transition-colors ${
                settings.eco.mode === m
                  ? 'bg-tonal-tile ring-2 ring-[var(--aether-tonal-indigo)] text-chrome font-semibold'
                  : 'bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary'
              }`}
            >
              {ecoModeLabels[m]}
            </button>
          ))}
        </div>
      </SettingCard>

      <SettingCard title={t('settings.fineGovernance')}>
        <div className="divide-y divide-[var(--aether-border)]">
          <SettingRow label={t('settings.hibernateAfter')}>
            <select
              aria-label={t('settings.hibernateAfter')}
              value={settings.eco.hibernateAfterMinutes}
              onChange={(e) =>
                void onRunUpdate(() =>
                  api.performance.updateEcoPolicy({
                    hibernateAfterMinutes: Number(e.target.value),
                  })
                )
              }
              className="px-2.5 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption text-chrome"
            >
              <option value={0}>{t('common.never')}</option>
              <option value={2}>2 {t('common.min')}</option>
              <option value={5}>5 {t('common.min')}</option>
              <option value={15}>15 {t('common.min')}</option>
              <option value={30}>30 {t('common.min')}</option>
              <option value={60}>60 {t('common.min')}</option>
            </select>
          </SettingRow>
          <SettingRow label={t('perf.throttleBg')}>
            <ToggleSwitch
              ariaLabel={t('perf.throttleBg')}
              checked={settings.eco.throttleBackgroundTabs}
              onChange={(v) =>
                void onRunUpdate(() =>
                  api.performance.updateEcoPolicy({ throttleBackgroundTabs: v })
                )
              }
            />
          </SettingRow>
          <SettingRow label={t('perf.blockHeavyMedia')}>
            <ToggleSwitch
              ariaLabel={t('perf.blockHeavyMedia')}
              checked={settings.eco.blockHeavyMedia}
              onChange={(v) =>
                void onRunUpdate(() => api.performance.updateEcoPolicy({ blockHeavyMedia: v }))
              }
            />
          </SettingRow>
          <SettingRow label={t('perf.aggressiveGc')}>
            <ToggleSwitch
              ariaLabel={t('perf.aggressiveGc')}
              checked={settings.eco.aggressiveGc}
              onChange={(v) =>
                void onRunUpdate(() => api.performance.updateEcoPolicy({ aggressiveGc: v }))
              }
            />
          </SettingRow>
          <div className="flex items-center justify-between gap-4 py-2.5 text-body">
            <span className="flex items-center gap-2 flex-wrap">
              <span className="font-medium">{t('settings.hwAccel')}</span>
              <span className="px-1.5 py-0.5 rounded-ae-xs bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-micro font-semibold">
                {t('settings.restartRequired')}
              </span>
            </span>
            <ToggleSwitch
              ariaLabel={t('settings.hwAccel')}
              checked={settings.eco.hardwareAcceleration}
              onChange={(v) =>
                void onRunUpdate(() =>
                  api.performance.updateEcoPolicy({ hardwareAcceleration: v })
                )
              }
            />
          </div>
          <SettingRow label={t('settings.suspendMedia')}>
            <ToggleSwitch
              ariaLabel={t('settings.suspendMedia')}
              checked={settings.eco.suspendAudiolessBackgroundMedia}
              onChange={(v) =>
                void onRunUpdate(() =>
                  api.performance.updateEcoPolicy({
                    suspendAudiolessBackgroundMedia: v,
                  })
                )
              }
            />
          </SettingRow>
          <SettingRow
            label={t('perf.reduceMotion')}
            description={t('perf.reduceMotionDesc')}
          >
            <ToggleSwitch
              ariaLabel={t('perf.reduceMotion')}
              checked={Boolean(settings.eco.reduceMotion)}
              onChange={(v) =>
                void onRunUpdate(() =>
                  api.performance.updateEcoPolicy({ reduceMotion: v })
                )
              }
            />
          </SettingRow>
          <SettingRow label={t('perf.trySuspendDelay')}>
            <select
              aria-label={t('perf.trySuspendDelay')}
              value={settings.eco.trySuspendDelaySecs ?? 30}
              onChange={(e) =>
                void onRunUpdate(() =>
                  api.performance.updateEcoPolicy({
                    trySuspendDelaySecs: Number(e.target.value),
                  })
                )
              }
              className="px-2.5 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption font-mono tabular-nums text-chrome"
            >
              {[0, 5, 10, 30, 60, 120, 300, 600].map((secs) => (
                <option key={secs} value={secs}>
                  {secs} {t('common.unitSecShort')}
                </option>
              ))}
            </select>
          </SettingRow>
          <SettingRow label={t('perf.memoryTrimEnabled')}>
            <ToggleSwitch
              ariaLabel={t('perf.memoryTrimEnabled')}
              checked={Boolean(settings.eco.memoryTrimEnabled)}
              onChange={(v) =>
                void onRunUpdate(() =>
                  api.performance.updateEcoPolicy({ memoryTrimEnabled: v })
                )
              }
            />
          </SettingRow>
          <SettingRow label={t('perf.memoryUsageTargetLow')}>
            <ToggleSwitch
              ariaLabel={t('perf.memoryUsageTargetLow')}
              checked={Boolean(settings.eco.memoryUsageTargetLow)}
              onChange={(v) =>
                void onRunUpdate(() =>
                  api.performance.updateEcoPolicy({ memoryUsageTargetLow: v })
                )
              }
            />
          </SettingRow>
        </div>
      </SettingCard>
    </>
  );
};
