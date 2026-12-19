import React from 'react';
import type { ShieldConfig } from '@shared/security-types';
import { useI18n } from '../../../i18n';
import { ToggleSwitch } from '../../ToggleSwitch';
import { SettingCard, SettingRow } from '../SettingsPrimitives';

interface ProtectionTogglesCardProps {
  shield: ShieldConfig;
  onUpdateShield: (patch: Partial<ShieldConfig>) => Promise<void>;
}

export const ProtectionTogglesCard: React.FC<ProtectionTogglesCardProps> = ({
  shield,
  onUpdateShield,
}) => {
  const { t } = useI18n();
  const shieldMasterEnabled = Boolean(shield.enabled);

  return (
    <SettingCard title={t('settings.shieldProtections')}>
      <SettingRow label={t('settings.enableShield')}>
        <ToggleSwitch
          ariaLabel={t('settings.enableShield')}
          checked={shieldMasterEnabled}
          onChange={(v) => void onUpdateShield({ enabled: v })}
        />
      </SettingRow>
      <div
        className={`space-y-3 pt-2 border-t border-chrome transition-opacity ${
          shieldMasterEnabled ? '' : 'opacity-45 pointer-events-none'
        }`}
      >
        <div className="space-y-1">
          <SettingRow label={t('settings.blockAds')}>
            <ToggleSwitch
              ariaLabel={t('settings.blockAds')}
              disabled={!shieldMasterEnabled}
              checked={shield.blockAds}
              onChange={(v) => void onUpdateShield({ blockAds: v })}
            />
          </SettingRow>
          <SettingRow label={t('settings.blockTrackers')}>
            <ToggleSwitch
              ariaLabel={t('settings.blockTrackers')}
              disabled={!shieldMasterEnabled}
              checked={shield.blockTrackers}
              onChange={(v) => void onUpdateShield({ blockTrackers: v })}
            />
          </SettingRow>
          <SettingRow label={t('shield.blockAnnoyances')}>
            <ToggleSwitch
              ariaLabel={t('shield.blockAnnoyances')}
              disabled={!shieldMasterEnabled}
              checked={Boolean(shield.blockAnnoyances)}
              onChange={(v) => void onUpdateShield({ blockAnnoyances: v })}
            />
          </SettingRow>
          <SettingRow label={t('shield.blockCookieBanners')}>
            <ToggleSwitch
              ariaLabel={t('shield.blockCookieBanners')}
              disabled={!shieldMasterEnabled}
              checked={Boolean(shield.blockCookieBanners)}
              onChange={(v) => void onUpdateShield({ blockCookieBanners: v })}
            />
          </SettingRow>
          <SettingRow label={t('shield.blockPopups')}>
            <ToggleSwitch
              ariaLabel={t('shield.blockPopups')}
              disabled={!shieldMasterEnabled}
              checked={Boolean(shield.blockPopups)}
              onChange={(v) => void onUpdateShield({ blockPopups: v })}
            />
          </SettingRow>
        </div>

        <div className="space-y-1 pt-2 border-t border-chrome">
          <SettingRow label={t('shield.safeBrowsing')}>
            <ToggleSwitch
              ariaLabel={t('shield.safeBrowsing')}
              disabled={!shieldMasterEnabled}
              checked={Boolean(shield.safeBrowsing)}
              onChange={(v) => void onUpdateShield({ safeBrowsing: v })}
            />
          </SettingRow>
          <SettingRow label={t('shield.blockMiners')}>
            <ToggleSwitch
              ariaLabel={t('shield.blockMiners')}
              disabled={!shieldMasterEnabled}
              checked={shield.blockCryptominers}
              onChange={(v) => void onUpdateShield({ blockCryptominers: v })}
            />
          </SettingRow>
          <SettingRow label={t('shield.httpsOnly')}>
            <ToggleSwitch
              ariaLabel={t('shield.httpsOnly')}
              disabled={!shieldMasterEnabled}
              checked={shield.httpsOnly}
              onChange={(v) => void onUpdateShield({ httpsOnly: v })}
            />
          </SettingRow>
          <SettingRow label={t('shield.antiFingerprint')}>
            <ToggleSwitch
              ariaLabel={t('shield.antiFingerprint')}
              disabled={!shieldMasterEnabled}
              checked={shield.antiFingerprint}
              onChange={(v) => void onUpdateShield({ antiFingerprint: v })}
            />
          </SettingRow>
          <SettingRow label={t('shield.block3pCookies')}>
            <ToggleSwitch
              ariaLabel={t('shield.block3pCookies')}
              disabled={!shieldMasterEnabled}
              checked={shield.blockThirdPartyCookies}
              onChange={(v) => void onUpdateShield({ blockThirdPartyCookies: v })}
            />
          </SettingRow>
          <SettingRow label={t('settings.stripTracking')}>
            <ToggleSwitch
              ariaLabel={t('settings.stripTracking')}
              disabled={!shieldMasterEnabled}
              checked={shield.stripTrackingParams}
              onChange={(v) => void onUpdateShield({ stripTrackingParams: v })}
            />
          </SettingRow>
          <SettingRow
            label={t('settings.smartscreenLabel')}
            description={t('settings.smartscreenDesc')}
          >
            <ToggleSwitch
              ariaLabel={t('settings.smartscreenLabel')}
              disabled={!shieldMasterEnabled}
              checked={shield.smartscreenEnabled ?? true}
              onChange={(v) => void onUpdateShield({ smartscreenEnabled: v })}
            />
          </SettingRow>
          <SettingRow
            label={t('settings.strictTrackingLabel')}
            description={t('settings.strictTrackingDesc')}
          >
            <ToggleSwitch
              ariaLabel={t('settings.strictTrackingLabel')}
              disabled={!shieldMasterEnabled}
              checked={Boolean(shield.strictTrackingPrevention)}
              onChange={(v) => void onUpdateShield({ strictTrackingPrevention: v })}
            />
          </SettingRow>
          <SettingRow
            label={t('settings.strictOriginIsolationLabel')}
            description={t('settings.strictOriginIsolationDesc')}
          >
            <ToggleSwitch
              ariaLabel={t('settings.strictOriginIsolationLabel')}
              disabled={!shieldMasterEnabled}
              checked={Boolean(shield.strictOriginIsolation)}
              onChange={(v) => void onUpdateShield({ strictOriginIsolation: v })}
            />
          </SettingRow>
        </div>
      </div>
    </SettingCard>
  );
};
