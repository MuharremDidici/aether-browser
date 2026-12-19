import React, { useEffect, useState } from 'react';
import type { ShieldConfig } from '@shared/security-types';
import { useApi, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { ToggleSwitch } from '../../ToggleSwitch';
import { SettingCard, SettingRow } from '../SettingsPrimitives';
import { isValidHttpsUrl } from './types';

interface DohSettingsCardProps {
  shield: ShieldConfig;
  onUpdateShield: (patch: Partial<ShieldConfig>) => Promise<void>;
  onSettingSaved?: () => void;
}

export const DohSettingsCard: React.FC<DohSettingsCardProps> = ({
  shield,
  onUpdateShield,
  onSettingSaved,
}) => {
  const api = useApi();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [dohCustomUrl, setDohCustomUrl] = useState(shield.dohCustomUrl ?? '');
  const [dohError, setDohError] = useState('');

  useEffect(() => {
    setDohCustomUrl(shield.dohCustomUrl ?? '');
    setDohError('');
  }, [shield.dohCustomUrl]);

  const handleSaveCustomDoh = async () => {
    const trimmed = dohCustomUrl.trim();
    if (!isValidHttpsUrl(trimmed)) {
      const msg = t('privacy.invalidDohUrl');
      setDohError(msg);
      showToast(msg, 'error');
      return;
    }
    setDohError('');
    try {
      await api.security.updateShieldConfig({ dohCustomUrl: trimmed });
      onSettingSaved?.();
      showToast(t('doh.title'), 'shield');
    } catch (err) {
      const msg = err instanceof Error ? err.message : t('common.actionFailed');
      setDohError(msg);
      showToast(msg, 'error');
    }
  };

  return (
    <SettingCard title={t('doh.title')} description={t('doh.desc')}>
      <p className="text-[11px] text-chrome-muted bg-tonal-tile shadow-[var(--aether-shadow-rest)] rounded-r-lg px-3.5 py-2.5 leading-snug">
        {t('tunnel.dohScopeNote')}
      </p>
      <SettingRow label={t('doh.title')}>
        <ToggleSwitch
          ariaLabel={t('doh.title')}
          checked={Boolean(shield.dohEnabled)}
          onChange={(v) => void onUpdateShield({ dohEnabled: v })}
        />
      </SettingRow>
      {shield.dohEnabled && (
        <div className="space-y-2.5 pt-2 border-t border-[var(--aether-border)]">
          <SettingRow label={t('doh.provider')}>
            <select
              aria-label={t('doh.provider')}
              value={shield.dohProvider || 'cloudflare'}
              onChange={(e) => void onUpdateShield({ dohProvider: e.target.value })}
              className="px-2.5 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] text-chrome"
            >
              <option value="cloudflare">{t('doh.cloudflare')}</option>
              <option value="quad9">{t('doh.quad9')}</option>
              <option value="google">{t('doh.google')}</option>
              <option value="mullvad">{t('doh.mullvad')}</option>
              <option value="nextdns">{t('doh.nextdns')}</option>
              <option value="adguard">{t('doh.adguard')}</option>
              <option value="custom">{t('doh.custom')}</option>
            </select>
          </SettingRow>
          {shield.dohProvider === 'custom' && (
            <form
              onSubmit={(e) => {
                e.preventDefault();
                void handleSaveCustomDoh();
              }}
              className="space-y-1.5"
            >
              <label className="block text-[11px] text-chrome-muted">
                {t('tunnel.customDohLabel')}
              </label>
              <div className="flex gap-2">
                <input
                  value={dohCustomUrl}
                  onChange={(e) => {
                    setDohCustomUrl(e.target.value);
                    if (dohError) setDohError('');
                  }}
                  placeholder={t('doh.customUrlPlaceholder')}
                  aria-label={t('doh.custom')}
                  className="flex-1 min-w-0 px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
                />
                <button
                  type="submit"
                  className="px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 shrink-0"
                >
                  {t('common.save')}
                </button>
              </div>
              {dohError && (
                <p className="text-[11px] text-[var(--aether-danger-fg)]">{dohError}</p>
              )}
            </form>
          )}
        </div>
      )}
    </SettingCard>
  );
};
