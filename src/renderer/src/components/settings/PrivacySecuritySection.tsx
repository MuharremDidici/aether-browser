import React, { useEffect, useState } from 'react';
import { Flame, Plus, RefreshCw, Trash2 } from 'lucide-react';
import type { FilterListsStatus, UserAgentPreset } from '@shared/types';
import {
  useOverlay,
  usePermissionPrompt,
  useSettings,
  useToast,
  useTunnel,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { ToggleSwitch } from '../ToggleSwitch';
import { SectionTitle, SettingCard, SettingRow } from './SettingsPrimitives';

function normalizeDomainInput(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return '';
  try {
    const withScheme = /^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//.test(trimmed)
      ? trimmed
      : `https://${trimmed}`;
    return new URL(withScheme).hostname.replace(/\.+$/, '').toLowerCase();
  } catch {
    return trimmed
      .replace(/^https?:\/\//i, '')
      .split('/')[0]
      .split(':')[0]
      .replace(/\.+$/, '')
      .toLowerCase();
  }
}

export const PrivacySecuritySection: React.FC = () => {
  const { api, settings } = useSettings();
  const { showToast } = useToast();
  const { setClearDataModalOpen } = useOverlay();
  const { toggleForgetfulDomain } = usePermissionPrompt();
  const { tunnelConfig, updateTunnelConfig } = useTunnel();
  const { t } = useI18n();

  const userAgentPreset: UserAgentPreset = settings.userAgentPreset ?? 'default';
  const forgetfulDomains: string[] = settings.shield.forgetfulDomains ?? [];

  const [customRule, setCustomRule] = useState('');
  const [forgetfulInput, setForgetfulInput] = useState('');
  const [filterStatus, setFilterStatus] = useState<FilterListsStatus | null>(null);
  const [updatingLists, setUpdatingLists] = useState(false);
  const [dohCustomUrl, setDohCustomUrl] = useState(settings.shield.dohCustomUrl ?? '');
  const [panicConfirm, setPanicConfirm] = useState(false);
  const [burning, setBurning] = useState(false);

  useEffect(() => {
    setDohCustomUrl(settings.shield.dohCustomUrl ?? '');
  }, [settings.shield.dohCustomUrl]);

  useEffect(() => {
    api.security
      .getFilterLists()
      .then(setFilterStatus)
      .catch((err) => {
        showToast(err instanceof Error ? err.message : t('filters.title'), 'error');
      });
  }, [api, showToast, t]);

  const handleUpdateFilterLists = async () => {
    setUpdatingLists(true);
    try {
      const res = await api.security.updateFilterLists();
      const fresh = await api.security.getFilterLists();
      setFilterStatus(fresh);
      const total = res.totalRules ?? fresh.totalRules;
      showToast(t('filters.updated', { count: total.toLocaleString() }), 'shield');
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('filters.title'), 'error');
    } finally {
      setUpdatingLists(false);
    }
  };

  const handlePanicBurn = async () => {
    setBurning(true);
    try {
      await api.security.panicBurn();
      setPanicConfirm(false);
      showToast(t('panic.doneToast'), 'shield');
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('panic.title'), 'error');
    } finally {
      setBurning(false);
    }
  };

  const handleAddBlockRule = async (e: React.FormEvent) => {
    e.preventDefault();
    const rule = customRule.trim();
    if (!rule) return;
    if (settings.shield.customBlocklist.includes(rule)) return;
    await api.security.updateShieldConfig({
      customBlocklist: [...settings.shield.customBlocklist, rule],
    });
    setCustomRule('');
    showToast(`${t('settings.addRule')}: ${rule}`, 'shield');
  };

  const handleAddForgetfulDomain = async (e: React.FormEvent) => {
    e.preventDefault();
    const normalized = normalizeDomainInput(forgetfulInput);
    if (!normalized) return;
    if (forgetfulDomains.some((d) => d.trim().replace(/\.+$/, '').toLowerCase() === normalized)) {
      setForgetfulInput('');
      return;
    }
    try {
      const res = await toggleForgetfulDomain(normalized);
      setForgetfulInput('');
      if (res.enabled) {
        showToast(`${t('privacy.forgetfulTitle')}: ${res.domain || normalized}`, 'shield');
      }
    } catch {
      showToast(t('privacy.forgetfulTitle'), 'error');
    }
  };

  return (
    <>
      <SectionTitle title={t('settings.privacy')} desc={t('settings.privacyDesc')} />

      {/* Aether Tunnel (Fast DPI & Tor) */}
      <SettingCard title={t('tunnel.settingsTitle')}>
        <p className="text-[12px] text-chrome-muted -mt-1">{t('tunnel.settingsDesc')}</p>
        <div className="space-y-2">
          <div className="flex items-center justify-between gap-4 py-1 text-[13px]">
            <div className="min-w-0">
              <div>{t('tunnel.autoConnectOnStart')}</div>
              <div className="text-[11px] text-chrome-muted">{t('tunnel.autoConnectOnStartDesc')}</div>
            </div>
            <ToggleSwitch
              ariaLabel={t('tunnel.autoConnectOnStart')}
              checked={Boolean(tunnelConfig.autoConnectOnStart)}
              onChange={(v) => {
                void updateTunnelConfig({ autoConnectOnStart: v });
              }}
            />
          </div>
          <div className="flex items-center justify-between gap-4 py-1 text-[13px]">
            <div className="min-w-0">
              <div>{t('tunnel.dpiSplitSni')}</div>
              <div className="text-[11px] text-chrome-muted">{t('tunnel.dpiSplitSniDesc')}</div>
            </div>
            <ToggleSwitch
              ariaLabel={t('tunnel.dpiSplitSni')}
              checked={Boolean(tunnelConfig.dpiSplitSni)}
              onChange={(v) => {
                void updateTunnelConfig({ dpiSplitSni: v });
              }}
            />
          </div>
          <div className="flex items-center justify-between gap-4 py-1 text-[13px]">
            <div className="min-w-0">
              <div>{t('tunnel.blockLanInTor')}</div>
              <div className="text-[11px] text-chrome-muted">{t('tunnel.blockLanInTorDesc')}</div>
            </div>
            <ToggleSwitch
              ariaLabel={t('tunnel.blockLanInTor')}
              checked={Boolean(tunnelConfig.blockLanInTor)}
              onChange={(v) => {
                void updateTunnelConfig({ blockLanInTor: v });
              }}
            />
          </div>
        </div>
        <p className="text-[11px] text-[var(--aether-info-fg)] bg-[var(--aether-info-bg)] border border-chrome rounded-xl px-3 py-2">
          {t('tunnel.settingsLiveDohNote')}
        </p>
      </SettingCard>

      {/* DNS-over-HTTPS (DoH) */}
      <SettingCard title={t('doh.title')}>
        <p className="text-[12px] text-chrome-muted -mt-1">{t('doh.desc')}</p>
        <SettingRow label={t('doh.title')}>
          <ToggleSwitch
            ariaLabel={t('doh.title')}
            checked={Boolean(settings.shield.dohEnabled)}
            onChange={(v) => api.security.updateShieldConfig({ dohEnabled: v })}
          />
        </SettingRow>
        {settings.shield.dohEnabled && (
          <div className="space-y-2.5 pt-1">
            <SettingRow label={t('doh.provider')}>
              <select
                aria-label={t('doh.provider')}
                value={settings.shield.dohProvider || 'cloudflare'}
                onChange={(e) => api.security.updateShieldConfig({ dohProvider: e.target.value })}
                className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px]"
              >
                <option value="cloudflare">{t('doh.cloudflare')}</option>
                <option value="quad9">{t('doh.quad9')}</option>
                <option value="mullvad">Mullvad DNS</option>
                <option value="nextdns">{t('doh.nextdns')}</option>
                <option value="adguard">{t('doh.adguard')}</option>
                <option value="custom">{t('doh.custom')}</option>
              </select>
            </SettingRow>
            {settings.shield.dohProvider === 'custom' && (
              <div className="flex gap-2">
                <input
                  value={dohCustomUrl}
                  onChange={(e) => setDohCustomUrl(e.target.value)}
                  placeholder={t('doh.customUrlPlaceholder')}
                  className="flex-1 px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
                />
                <button
                  type="button"
                  onClick={async () => {
                    await api.security.updateShieldConfig({
                      dohCustomUrl: dohCustomUrl.trim(),
                    });
                    showToast(t('doh.title'), 'shield');
                  }}
                  className="px-3 py-1.5 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[12px] font-medium"
                >
                  {t('common.save')}
                </button>
              </div>
            )}
          </div>
        )}
      </SettingCard>

      {/* Shield Pro Protections */}
      <SettingCard title={t('settings.shieldProtections')}>
        <SettingRow label={t('settings.enableShield')}>
          <ToggleSwitch
            ariaLabel={t('settings.enableShield')}
            checked={settings.shield.enabled}
            onChange={(v) => api.security.updateShieldConfig({ enabled: v })}
          />
        </SettingRow>
        <SettingRow label={t('settings.blockAds')}>
          <ToggleSwitch
            ariaLabel={t('settings.blockAds')}
            checked={settings.shield.blockAds}
            onChange={(v) => api.security.updateShieldConfig({ blockAds: v })}
          />
        </SettingRow>
        <SettingRow label={t('settings.blockTrackers')}>
          <ToggleSwitch
            ariaLabel={t('settings.blockTrackers')}
            checked={settings.shield.blockTrackers}
            onChange={(v) => api.security.updateShieldConfig({ blockTrackers: v })}
          />
        </SettingRow>
        <SettingRow label={t('shield.blockAnnoyances')}>
          <ToggleSwitch
            ariaLabel={t('shield.blockAnnoyances')}
            checked={Boolean(settings.shield.blockAnnoyances)}
            onChange={(v) => api.security.updateShieldConfig({ blockAnnoyances: v })}
          />
        </SettingRow>
        <SettingRow label={t('shield.blockCookieBanners')}>
          <ToggleSwitch
            ariaLabel={t('shield.blockCookieBanners')}
            checked={Boolean(settings.shield.blockCookieBanners)}
            onChange={(v) => api.security.updateShieldConfig({ blockCookieBanners: v })}
          />
        </SettingRow>
        <SettingRow label={t('shield.safeBrowsing')}>
          <ToggleSwitch
            ariaLabel={t('shield.safeBrowsing')}
            checked={Boolean(settings.shield.safeBrowsing)}
            onChange={(v) => api.security.updateShieldConfig({ safeBrowsing: v })}
          />
        </SettingRow>
        <SettingRow label={t('shield.blockPopups')}>
          <ToggleSwitch
            ariaLabel={t('shield.blockPopups')}
            checked={Boolean(settings.shield.blockPopups)}
            onChange={(v) => api.security.updateShieldConfig({ blockPopups: v })}
          />
        </SettingRow>
        <SettingRow label={t('shield.blockMiners')}>
          <ToggleSwitch
            ariaLabel={t('shield.blockMiners')}
            checked={settings.shield.blockCryptominers}
            onChange={(v) => api.security.updateShieldConfig({ blockCryptominers: v })}
          />
        </SettingRow>
        <SettingRow label={t('shield.httpsOnly')}>
          <ToggleSwitch
            ariaLabel={t('shield.httpsOnly')}
            checked={settings.shield.httpsOnly}
            onChange={(v) => api.security.updateShieldConfig({ httpsOnly: v })}
          />
        </SettingRow>
        <SettingRow label={t('shield.antiFingerprint')}>
          <ToggleSwitch
            ariaLabel={t('shield.antiFingerprint')}
            checked={settings.shield.antiFingerprint}
            onChange={(v) => api.security.updateShieldConfig({ antiFingerprint: v })}
          />
        </SettingRow>
        <SettingRow label={t('shield.block3pCookies')}>
          <ToggleSwitch
            ariaLabel={t('shield.block3pCookies')}
            checked={settings.shield.blockThirdPartyCookies}
            onChange={(v) => api.security.updateShieldConfig({ blockThirdPartyCookies: v })}
          />
        </SettingRow>
        <SettingRow label={t('settings.stripTracking')}>
          <ToggleSwitch
            ariaLabel={t('settings.stripTracking')}
            checked={settings.shield.stripTrackingParams}
            onChange={(v) => api.security.updateShieldConfig({ stripTrackingParams: v })}
          />
        </SettingRow>
      </SettingCard>

      {/* User-Agent Preset (with clean reset to "default") */}
      <SettingCard title={t('settings.userAgent')}>
        <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
          {(
            [
              { id: 'default', label: t('settings.uaDefault') },
              { id: 'chrome-win', label: 'Chrome Win' },
              { id: 'chrome-mac', label: 'Chrome macOS' },
              { id: 'mobile-ios', label: 'Mobile iOS' },
            ] as { id: UserAgentPreset; label: string }[]
          ).map((ua) => (
            <button
              key={ua.id}
              type="button"
              onClick={async () => {
                await api.settings.update({
                  userAgentPreset: ua.id,
                });
                showToast(`${t('settings.userAgent')}: ${ua.label}`, 'shield');
              }}
              className={`py-2 px-3 rounded-xl border text-[12px] font-medium ${
                userAgentPreset === ua.id
                  ? 'border-accent bg-accent-soft text-accent'
                  : 'border-chrome bg-chrome-bg hover:bg-chrome-hover'
              }`}
            >
              {ua.label}
            </button>
          ))}
        </div>
      </SettingCard>

      {/* Clear Data & Panic Burn */}
      <SettingCard title={t('settings.clearDataTitle')}>
        <div className="flex items-center justify-between gap-3">
          <span className="text-[12px] text-chrome-muted">Ctrl+Shift+Delete</span>
          <button
            type="button"
            onClick={() => setClearDataModalOpen(true)}
            className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[12px] font-medium"
          >
            <Trash2 className="w-3.5 h-3.5" />
            {t('settings.clearDataBtn')}
          </button>
        </div>

        <div className="pt-3 border-t border-chrome flex flex-wrap items-center justify-between gap-3">
          <div className="min-w-0 flex-1">
            <div className="text-[12px] font-semibold text-[var(--aether-danger-fg)] flex items-center gap-1.5">
              <Flame className="w-3.5 h-3.5" />
              {t('panic.title')}
            </div>
            <p className="text-[11px] text-chrome-muted mt-0.5">{t('panic.confirmDesc')}</p>
          </div>
          {panicConfirm ? (
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => setPanicConfirm(false)}
                className="px-2.5 py-1.5 rounded-lg bg-chrome-elevated text-[12px]"
              >
                {t('common.cancel')}
              </button>
              <button
                type="button"
                disabled={burning}
                onClick={handlePanicBurn}
                className="px-3 py-1.5 rounded-lg bg-rose-600 text-white text-[12px] font-semibold disabled:opacity-50"
              >
                {burning ? t('panic.burning') : t('panic.button')}
              </button>
            </div>
          ) : (
            <button
              type="button"
              onClick={() => setPanicConfirm(true)}
              className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-[var(--aether-danger-bg)] border border-rose-500/40 text-[var(--aether-danger-fg)] hover:bg-rose-600/30 text-[12px] font-semibold"
            >
              <Flame className="w-3.5 h-3.5" />
              {t('panic.button')}
            </button>
          )}
        </div>
      </SettingCard>

      {/* Community Filter Lists */}
      <SettingCard title={t('filters.title')}>
        <div className="flex items-center justify-between gap-2 pb-1">
          <span className="text-[12px] font-medium text-[var(--aether-success-fg)] tabular-nums">
            {filterStatus
              ? t('filters.rulesActive', { count: filterStatus.totalRules.toLocaleString() })
              : '—'}
          </span>
          <button
            type="button"
            disabled={updatingLists}
            onClick={handleUpdateFilterLists}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90 disabled:opacity-50"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${updatingLists ? 'animate-spin' : ''}`} />
            {updatingLists ? t('filters.updating') : t('filters.updateBtn')}
          </button>
        </div>
        {filterStatus && filterStatus.lists.length > 0 && (
          <div className="divide-y divide-[var(--aether-border)] rounded-xl bg-chrome-bg border border-chrome overflow-hidden">
            {filterStatus.lists.map((fl) => (
              <div
                key={fl.id}
                className="flex items-center justify-between px-3 py-2 text-[12px]"
              >
                <span className="font-medium truncate">{fl.name}</span>
                <span className="text-[11px] font-mono text-chrome-muted tabular-nums shrink-0">
                  {fl.ruleCount > 0 ? fl.ruleCount.toLocaleString() : t('common.active')}
                  {fl.updatedAt ? ` · ${new Date(fl.updatedAt).toLocaleDateString()}` : ''}
                </span>
              </div>
            ))}
          </div>
        )}
      </SettingCard>

      {/* Forgetful Browsing (Auto-Burn Domains) */}
      <SettingCard title={t('privacy.forgetfulTitle')}>
        <p className="text-[12px] text-chrome-muted -mt-1">{t('privacy.forgetfulDesc')}</p>
        <form onSubmit={handleAddForgetfulDomain} className="flex gap-2">
          <input
            value={forgetfulInput}
            onChange={(e) => setForgetfulInput(e.target.value)}
            placeholder={t('privacy.forgetfulPlaceholder')}
            className="flex-1 px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
          />
          <button
            type="submit"
            className="inline-flex items-center gap-1 px-3 py-1.5 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[12px] font-medium shrink-0"
          >
            <Plus className="w-3.5 h-3.5" />
            {t('common.add')}
          </button>
        </form>
        {forgetfulDomains.length === 0 ? (
          <p className="text-[11px] text-chrome-muted pt-1">{t('privacy.forgetfulEmpty')}</p>
        ) : (
          <div className="flex flex-wrap gap-1.5 pt-2">
            {forgetfulDomains.map((domain) => (
              <span
                key={domain}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-chrome-bg border border-chrome text-[11px] font-mono"
              >
                <Flame className="w-3 h-3 text-[var(--aether-warning-fg)] shrink-0" />
                <span>{domain}</span>
                <button
                  type="button"
                  aria-label={`${t('common.delete')} ${domain}`}
                  onClick={() => void toggleForgetfulDomain(domain)}
                  className="text-chrome-muted hover:text-[var(--aether-danger-fg)] ml-0.5"
                >
                  ×
                </button>
              </span>
            ))}
          </div>
        )}
      </SettingCard>

      {/* Custom Blocklist */}
      <SettingCard title={t('settings.customBlocklist')}>
        <form onSubmit={handleAddBlockRule} className="flex gap-2">
          <input
            value={customRule}
            onChange={(e) => setCustomRule(e.target.value)}
            placeholder="ads.example.com"
            className="flex-1 px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
          />
          <button
            type="submit"
            className="px-3 py-1.5 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[12px] font-medium"
          >
            {t('settings.addRule')}
          </button>
        </form>
        {settings.shield.customBlocklist.length > 0 && (
          <div className="flex flex-wrap gap-1.5 pt-2">
            {settings.shield.customBlocklist.map((r) => (
              <span
                key={r}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-chrome-bg border border-chrome text-[11px] font-mono"
              >
                {r}
                <button
                  type="button"
                  aria-label={`${t('common.delete')} ${r}`}
                  onClick={() =>
                    api.security.updateShieldConfig({
                      customBlocklist: settings.shield.customBlocklist.filter((x) => x !== r),
                    })
                  }
                  className="text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                >
                  ×
                </button>
              </span>
            ))}
          </div>
        )}
      </SettingCard>
    </>
  );
};
