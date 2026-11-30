import React, { useEffect, useState } from 'react';
import { Fingerprint, Lock, RefreshCw, Shield, ShieldAlert, ShieldCheck, ShieldOff } from 'lucide-react';
import { useBrowser } from '../../store/useBrowserStore';
import { aetherExtras, type FilterListsStatus } from '../../services/aetherClient';
import { useI18n } from '../../i18n';
import { formatBytes, getHostname } from '../../utils/format';

export const ShieldPopover: React.FC = () => {
  const {
    api,
    activePopover,
    setActivePopover,
    activeTab,
    activeSiteSecurity,
    settings,
    shieldStats,
    recentBlocked,
    refreshSiteSecurity,
    openInternalPage,
    showToast,
  } = useBrowser();
  const { t } = useI18n();
  const [filterStatus, setFilterStatus] = useState<FilterListsStatus | null>(null);
  const [updatingLists, setUpdatingLists] = useState(false);

  useEffect(() => {
    if (activePopover !== 'shield') return;
    aetherExtras.getFilterLists().then(setFilterStatus).catch(() => {});
  }, [activePopover]);

  if (activePopover !== 'shield') return null;

  const handleUpdateLists = async () => {
    setUpdatingLists(true);
    try {
      const res = await aetherExtras.updateFilterLists();
      const fresh = await aetherExtras.getFilterLists();
      setFilterStatus(fresh);
      const total = res.totalRules ?? fresh.totalRules;
      showToast(t('filters.updated', { count: total.toLocaleString() }), 'shield');
    } finally {
      setUpdatingLists(false);
    }
  };

  const shield = settings.shield;
  const isInternal = !activeTab || activeTab.url.startsWith('aether://');
  const origin = activeSiteSecurity?.origin || activeTab?.url || '';
  const isWhitelisted = activeSiteSecurity?.isWhitelisted ?? false;

  const updateShield = async (patch: Partial<typeof shield>, toastMsg?: string) => {
    await api.security.updateShieldConfig(patch);
    if (toastMsg) showToast(toastMsg, 'shield');
  };

  return (
    <div className="fixed inset-0 z-50" onClick={() => setActivePopover('none')}>
      <div
        className="surface-popover fixed top-[84px] right-24 w-80 rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3.5"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header & Global Toggle */}
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            {shield.enabled ? (
              <ShieldCheck className="w-5 h-5 text-emerald-400" />
            ) : (
              <ShieldOff className="w-5 h-5 text-rose-400" />
            )}
            <div>
              <div className="text-[14px] font-semibold leading-tight">{t('shield.title')}</div>
              <div className="text-[11px] text-chrome-muted">
                {shield.enabled ? t('shield.active') : t('shield.paused')}
              </div>
            </div>
          </div>
          <ToggleSwitch
            checked={shield.enabled}
            onChange={(v) =>
              updateShield({ enabled: v }, v ? t('shield.active') : t('shield.paused'))
            }
          />
        </div>

        {/* Per-site toggle */}
        {!isInternal && (
          <div className="flex items-center justify-between px-3 py-2 rounded-xl bg-chrome-bg border border-chrome">
            <div className="min-w-0 pr-2">
              <div className="text-[12px] font-medium truncate">
                {isWhitelisted ? t('shield.sitePaused') : t('shield.siteActive')}
              </div>
              <div className="text-[10px] text-chrome-muted truncate">{origin}</div>
            </div>
            <ToggleSwitch
              checked={!isWhitelisted}
              onChange={async () => {
                await api.security.toggleWhitelist(origin);
                await refreshSiteSecurity();
              }}
            />
          </div>
        )}

        {/* Breakdown stats */}
        <div className="grid grid-cols-2 gap-2">
          <StatBox label={t('shield.adsBlocked')} value={shieldStats.adBlockCount} color="text-emerald-400" />
          <StatBox label={t('shield.trackers')} value={shieldStats.trackerBlockCount} color="text-cyan-400" />
          <StatBox label={t('shield.cryptominers')} value={shieldStats.cryptominerBlockCount} color="text-amber-400" />
          <StatBox label={t('shield.httpsUpgrades')} value={shieldStats.httpsUpgrades} color="text-accent" />
        </div>

        <div className="flex items-center justify-between px-3 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-[11px] text-chrome-muted">
          <span>
            {t('shield.paramsStrippedLabel')} <strong className="text-chrome tabular-nums">{shieldStats.trackingParamsStripped}</strong>
          </span>
          <span>
            {t('shield.savedLabel')} <strong className="text-emerald-400 tabular-nums">{formatBytes(shieldStats.estimatedBytesSaved)}</strong>
          </span>
        </div>

        {/* Quick security toggles */}
        <div className="space-y-2 pt-2 border-t border-chrome">
          <div className="flex items-center justify-between text-[12px]">
            <span className="flex items-center gap-2">
              <Lock className="w-3.5 h-3.5 text-emerald-400" />
              {t('shield.httpsOnly')}
            </span>
            <ToggleSwitch
              checked={shield.httpsOnly}
              onChange={(v) => updateShield({ httpsOnly: v })}
            />
          </div>
          <div className="flex items-center justify-between text-[12px]">
            <span className="flex items-center gap-2">
              <Fingerprint className="w-3.5 h-3.5 text-violet-400" />
              {t('shield.antiFingerprint')}
            </span>
            <ToggleSwitch
              checked={shield.antiFingerprint}
              onChange={(v) => updateShield({ antiFingerprint: v })}
            />
          </div>
          <div className="flex items-center justify-between text-[12px]">
            <span className="flex items-center gap-2">
              <Shield className="w-3.5 h-3.5 text-cyan-400" />
              {t('shield.block3pCookies')}
            </span>
            <ToggleSwitch
              checked={shield.blockThirdPartyCookies}
              onChange={(v) => updateShield({ blockThirdPartyCookies: v })}
            />
          </div>
          <div className="flex items-center justify-between text-[12px]">
            <span className="flex items-center gap-2">
              <ShieldAlert className="w-3.5 h-3.5 text-amber-400" />
              {t('shield.blockMiners')}
            </span>
            <ToggleSwitch
              checked={shield.blockCryptominers}
              onChange={(v) => updateShield({ blockCryptominers: v })}
            />
          </div>
        </div>

        {/* Live Recently Blocked Feed */}
        <div className="pt-2 border-t border-chrome space-y-1.5">
          <div className="text-[10px] font-semibold uppercase tracking-wider text-chrome-muted">
            {t('shield.recentlyBlocked')}
          </div>
          {recentBlocked.length === 0 ? (
            <div className="text-[11px] text-chrome-muted py-1">
              {t('shield.noneBlockedYet')}
            </div>
          ) : (
            <div className="max-h-28 overflow-y-auto space-y-1 pr-0.5">
              {recentBlocked.slice(0, 10).map((ev, i) => (
                <div
                  key={`${ev.timestamp}-${i}`}
                  title={ev.url}
                  className="flex items-center justify-between gap-2 px-2 py-1 rounded-lg bg-chrome-bg border border-chrome text-[11px]"
                >
                  <span className="truncate text-chrome font-mono text-[10px]">
                    {getHostname(ev.url)}
                  </span>
                  <span
                    className={`px-1.5 py-0.2 rounded text-[9px] font-semibold uppercase shrink-0 ${
                      ev.category === 'ad'
                        ? 'bg-emerald-500/15 text-emerald-400'
                        : ev.category === 'tracker'
                          ? 'bg-cyan-500/15 text-cyan-400'
                          : 'bg-amber-500/15 text-amber-400'
                    }`}
                  >
                    {ev.category}
                  </span>
                </div>
              ))}
            </div>
          )}
        </div>

        {/* Community Filter Lists Summary + Update */}
        <div className="flex items-center justify-between px-3 py-2 rounded-xl bg-chrome-bg border border-chrome text-[11px]">
          <span className="text-chrome-muted">
            {filterStatus
              ? t('filters.rulesActive', { count: filterStatus.totalRules.toLocaleString() })
              : t('filters.title')}
          </span>
          <button
            type="button"
            disabled={updatingLists}
            onClick={handleUpdateLists}
            className="inline-flex items-center gap-1 text-accent hover:opacity-85 font-medium disabled:opacity-50"
          >
            <RefreshCw className={`w-3 h-3 ${updatingLists ? 'animate-spin' : ''}`} />
            {updatingLists ? t('filters.updating') : t('filters.updateBtn')}
          </button>
        </div>

        <button
          type="button"
          onClick={() => openInternalPage('settings')}
          className="w-full py-1.5 rounded-lg bg-chrome-elevated hover:bg-chrome-hover text-[12px] font-medium text-chrome"
        >
          {t('shield.configure')}
        </button>
      </div>
    </div>
  );
};

const StatBox: React.FC<{ label: string; value: string | number; color: string }> = ({
  label,
  value,
  color,
}) => (
  <div className="rounded-xl bg-chrome-bg border border-chrome px-3 py-2">
    <div className={`text-[15px] font-bold tabular-nums ${color}`}>{value}</div>
    <div className="text-[10px] text-chrome-muted">{label}</div>
  </div>
);

export const ToggleSwitch: React.FC<{ checked: boolean; onChange: (val: boolean) => void }> = ({
  checked,
  onChange,
}) => (
  <button
    type="button"
    role="switch"
    aria-checked={checked}
    onClick={() => onChange(!checked)}
    className={`relative inline-flex items-center w-10 h-6 rounded-full transition-colors shrink-0 active:scale-95 ${
      checked ? 'bg-accent' : 'bg-chrome-elevated border border-chrome'
    }`}
  >
    <span
      className={`block w-4 h-4 rounded-full bg-white shadow-sm transition-transform ${
        checked ? 'translate-x-[20px]' : 'translate-x-[3px]'
      }`}
    />
  </button>
);
