import React from 'react';
import { Activity } from 'lucide-react';
import type { EcoMode } from '@shared/types';
import { useApi, useSettingsCore, useTabsCore } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { ToggleSwitch } from '../../ToggleSwitch';
import { SectionTitle, SettingCard, SettingRow } from '../../settings/SettingsPrimitives';

export const PerformanceSettingsSection: React.FC<{
  compact: boolean;
  onRunUpdate: (action: () => Promise<unknown>) => Promise<void>;
}> = ({ compact, onRunUpdate }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { openInternalPage } = useTabsCore();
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
          <div className="text-[12px] text-chrome-muted">{t('limiter.subtitle')}</div>
          <button
            type="button"
            onClick={() => void openInternalPage('performance')}
            className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 transition-opacity"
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
              className={`py-2.5 px-3 rounded-r-lg text-[12px] font-medium shadow-[var(--aether-shadow-rest)] transition-colors ${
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
              className="px-2.5 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] text-chrome"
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
          <div className="flex items-center justify-between gap-4 py-2.5 text-[13px]">
            <span className="flex items-center gap-2 flex-wrap">
              <span className="font-medium">{t('settings.hwAccel')}</span>
              <span className="px-1.5 py-0.5 rounded bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-[11px] font-semibold">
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
        </div>
      </SettingCard>
    </>
  );
};
