import React, { useContext } from 'react';
import { Puzzle } from 'lucide-react';
import { INTERNAL_EXTENSIONS_URL } from '@shared/constants';
import type { UserAgentPreset } from '@shared/types';
import { TabsCoreContext, useApi, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { ToggleSwitch } from '../../ToggleSwitch';
import { SettingCard, SettingRow } from '../SettingsPrimitives';

interface ExtensionsAndUaCardsProps {
  compact: boolean;
  extensionsEnabled: boolean;
  userAgentPreset: UserAgentPreset;
  onSettingSaved?: () => void;
}

export const ExtensionsAndUaCards: React.FC<ExtensionsAndUaCardsProps> = ({
  compact,
  extensionsEnabled,
  userAgentPreset,
  onSettingSaved,
}) => {
  const api = useApi();
  const tabsCore = useContext(TabsCoreContext);
  const { showToast } = useToast();
  const { t } = useI18n();

  const uaOptions: Array<{ id: UserAgentPreset; label: string }> = [
    { id: 'default', label: t('settings.uaDefault') },
    { id: 'chrome-win', label: t('settings.uaChromeWin') },
    { id: 'chrome-mac', label: t('settings.uaChromeMac') },
    { id: 'mobile-ios', label: t('settings.uaMobileIos') },
  ];

  return (
    <>
      <SettingCard title={t('settings.extensionsSection')}>
        <SettingRow
          label={t('extensions.globalToggle')}
          description={t('extensions.globalToggleDesc')}
        >
          <ToggleSwitch
            ariaLabel={t('extensions.globalToggle')}
            checked={extensionsEnabled}
            onChange={async (v) => {
              try {
                await api.settings.update({ extensionsEnabled: v });
                onSettingSaved?.();
                showToast(t('settings.savedToast'), 'shield');
              } catch (err) {
                showToast(
                  err instanceof Error ? err.message : t('common.actionFailed'),
                  'error'
                );
              }
            }}
          />
        </SettingRow>
        <div className="pt-2 border-t border-[var(--aether-border)] flex items-center justify-between gap-3">
          <span className="text-[11.5px] text-chrome-muted">{t('extensions.subtitle')}</span>
          <button
            type="button"
            onClick={() => {
              if (tabsCore?.openInternalPage) {
                void tabsCore.openInternalPage('extensions');
              } else {
                void api.tabs.create({ url: INTERNAL_EXTENSIONS_URL, activate: true });
              }
            }}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-r-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium text-chrome shrink-0"
          >
            <Puzzle className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)]" />
            <span>{t('extensions.title')}</span>
          </button>
        </div>
      </SettingCard>

      <SettingCard title={t('settings.userAgent')}>
        <div className={`grid gap-2.5 ${compact ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-4'}`}>
          {uaOptions.map((ua) => (
            <button
              key={ua.id}
              type="button"
              aria-pressed={userAgentPreset === ua.id}
              onClick={async () => {
                try {
                  await api.settings.update({ userAgentPreset: ua.id });
                  onSettingSaved?.();
                  showToast(`${t('settings.userAgent')}: ${ua.label}`, 'shield');
                } catch (err) {
                  showToast(
                    err instanceof Error ? err.message : t('common.actionFailed'),
                    'error'
                  );
                }
              }}
              className={`py-2.5 px-3 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-[12px] font-medium transition-colors ${
                userAgentPreset === ua.id
                  ? 'ring-2 ring-[var(--aether-tonal-indigo)] text-chrome font-semibold'
                  : 'hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary'
              }`}
            >
              {ua.label}
            </button>
          ))}
        </div>
      </SettingCard>
    </>
  );
};
