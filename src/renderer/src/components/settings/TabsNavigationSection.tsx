import React from 'react';
import { Layers } from 'lucide-react';
import { useApi, useSettingsCore, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { ToggleSwitch } from '../ToggleSwitch';
import { SectionTitle, SettingCard, SettingRow } from './SettingsPrimitives';
import { MouseGesturesCard } from './MouseGesturesCard';

export const TabsNavigationSection: React.FC<{
  compact?: boolean;
  onSettingSaved?: () => void;
}> = ({ compact = false, onSettingSaved }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { t } = useI18n();

  const runSettingUpdate = async (action: () => Promise<unknown>) => {
    try {
      await action();
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  return (
    <>
      <SectionTitle
        title={t('settings.tabsNavigation')}
        desc={t('settings.tabsNavigationDesc')}
      />

      <SettingCard title={t('islands.title')}>
        <SettingRow label={t('islands.autoGroup')}>
          <ToggleSwitch
            ariaLabel={t('islands.autoGroup')}
            checked={Boolean(settings.autoTabIslands)}
            onChange={(v) =>
              void runSettingUpdate(() => api.settings.update({ autoTabIslands: v }))
            }
          />
        </SettingRow>
        <p className="text-caption text-chrome-muted flex items-center gap-1.5">
          <Layers className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
          {t('islands.autoGroupDesc')}
        </p>
      </SettingCard>

      <MouseGesturesCard compact={compact} onSettingSaved={onSettingSaved} />
    </>
  );
};
