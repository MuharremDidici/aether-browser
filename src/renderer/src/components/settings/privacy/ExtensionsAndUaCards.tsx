import React, { use, useContext } from 'react';
import { Puzzle } from 'lucide-react';
import { INTERNAL_EXTENSIONS_URL } from '@shared/constants';
import type { UserAgentPreset } from '@shared/types';
import { TabsActionsContext, TabsCoreContext, useApi, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { fireAndForgetIpc } from '../../../utils/ipcHelpers';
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
  const tabsActions = useContext(TabsActionsContext);
  const tabsCore = tabsActions ? null : use(TabsCoreContext);
  const openInternalPage = tabsActions?.openInternalPage ?? tabsCore?.openInternalPage;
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
          <span className="text-micro text-chrome-muted">{t('extensions.subtitle')}</span>
          <button
            type="button"
            onClick={() => {
              if (openInternalPage) {
                fireAndForgetIpc(openInternalPage('extensions'), {
                  label: 'ExtensionsAndUaCards.openExtensions',
                  notify: showToast,
                  errorMessage: t('common.actionFailed'),
                });
              } else {
                fireAndForgetIpc(api.tabs.create({ url: INTERNAL_EXTENSIONS_URL, activate: true }), {
                  label: 'ExtensionsAndUaCards.createExtensionsTab',
                  notify: showToast,
                  errorMessage: t('common.actionFailed'),
                });
              }
            }}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-caption font-medium text-chrome shrink-0"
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
              className={`py-2.5 px-3 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-caption font-medium transition-colors ${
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
