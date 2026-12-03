import React, { useEffect, useRef, useState } from 'react';
import {
  ChevronDown,
  ChevronRight,
  Code2,
  Fingerprint,
  Flame,
  GlobeLock,
  Lock,
  RefreshCw,
  RotateCcw,
  Shield,
  ShieldAlert,
  ShieldCheck,
  ShieldOff,
  X,
} from 'lucide-react';
import type { SiteShieldOverride } from '@shared/security-types';
import {
  useOverlay,
  useSettings,
  useShieldStats,
  useSiteSecurity,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { aetherExtras, type FilterListsStatus } from '../../services/aetherClient';
import { useI18n } from '../../i18n';
import { useFocusTrap } from '../../hooks/useFocusTrap';
import { formatBytes, getHostname } from '../../utils/format';
import { ToggleSwitch } from '../ToggleSwitch';

export { ToggleSwitch };

export const ShieldPopover: React.FC = () => {
  const { api, settings } = useSettings();
  const { shieldStats, recentBlocked } = useShieldStats();
  const { showToast } = useToast();
  const { activePopover, setActivePopover } = useOverlay();
  const { activeTab, openInternalPage } = useTabsCore();
  const { activeSiteSecurity, refreshSiteSecurity } = useSiteSecurity();
  const { t } = useI18n();

  const [filterStatus, setFilterStatus] = useState<FilterListsStatus | null>(null);
  const [updatingLists, setUpdatingLists] = useState(false);
  const [showSiteControls, setShowSiteControls] = useState(false);
  const [confirmBurn, setConfirmBurn] = useState(false);
  const [burning, setBurning] = useState(false);
  const dialogRef = useRef<HTMLDivElement>(null);

  useFocusTrap(activePopover === 'shield', dialogRef, {
    onEscape: () => setActivePopover('none'),
  });

  useEffect(() => {
    if (activePopover !== 'shield') return;
    aetherExtras
      .getFilterLists()
      .then(setFilterStatus)
      .catch(() => showToast(t('common.actionFailed'), 'error'));
  }, [activePopover, showToast, t]);

  if (activePopover !== 'shield') return null;

  const shield = settings.shield;
  const isInternal = !activeTab || activeTab.url.startsWith('aether://');
  const origin = activeSiteSecurity?.origin || activeTab?.url || '';
  const host = isInternal ? '' : getHostname(origin || activeTab?.url || '');
  const isWhitelisted = activeSiteSecurity?.isWhitelisted ?? false;
  const siteOverride: SiteShieldOverride | undefined = host ? shield.siteOverrides?.[host] : undefined;

  const effectiveSite: SiteShieldOverride = siteOverride ?? {
    host,
    enabled: !isWhitelisted && shield.enabled,
    blockAds: shield.blockAds,
    blockTrackers: shield.blockTrackers,
    blockScripts: false,
    antiFingerprint: shield.antiFingerprint,
    blockThirdPartyCookies: shield.blockThirdPartyCookies,
    httpsOnly: shield.httpsOnly,
  };

  const handleUpdateLists = async () => {
    setUpdatingLists(true);
    try {
      const res = await aetherExtras.updateFilterLists();
      const fresh = await aetherExtras.getFilterLists();
      setFilterStatus(fresh);
      const total = res.totalRules ?? fresh.totalRules;
      showToast(t('filters.updated', { count: total.toLocaleString() }), 'shield');
    } catch {
      showToast(t('filters.title'), 'error');
    } finally {
      setUpdatingLists(false);
    }
  };

  const updateShield = async (patch: Partial<typeof shield>, toastMsg?: string) => {
    try {
      await api.security.updateShieldConfig(patch);
      if (toastMsg) showToast(toastMsg, 'shield');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const updateSiteOverride = async (patch: Partial<SiteShieldOverride>) => {
    if (!host) return;
    try {
      await api.security.setSiteOverride(host, { ...effectiveSite, ...patch, host });
      await refreshSiteSecurity();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleResetSiteOverride = async () => {
    if (!host) return;
    try {
      await api.security.setSiteOverride(host, null);
      await refreshSiteSecurity();
      showToast(t('shield.siteOverrideReset'), 'shield');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handlePanicBurn = async () => {
    setBurning(true);
    try {
      await api.security.panicBurn();
      showToast(t('panic.doneToast'), 'shield');
      setConfirmBurn(false);
      setActivePopover('none');
    } catch {
      showToast(t('panic.title'), 'error');
    } finally {
      setBurning(false);
    }
  };

  const tabBlocked = activeTab
    ? recentBlocked.filter((ev) => !ev.tabId || ev.tabId === activeTab.id)
    : recentBlocked;

  return (
    <div className="fixed inset-0 z-50" onClick={() => setActivePopover('none')}>
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('shield.title')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover fixed top-[calc(var(--aether-chrome-top)+2px)] right-2 sm:right-24 w-[340px] max-w-[calc(100vw-16px)] max-h-[calc(100vh-100px)] overflow-y-auto rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header & Global Toggle */}
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2 min-w-0">
            {shield.enabled ? (
              <ShieldCheck className="w-5 h-5 text-[var(--aether-success-fg)] shrink-0" />
            ) : (
              <ShieldOff className="w-5 h-5 text-[var(--aether-danger-fg)] shrink-0" />
            )}
            <div className="min-w-0">
              <div className="text-[14px] font-semibold leading-tight flex items-center gap-1.5">
                <span className="truncate">{t('shield.title')}</span>
                {shield.dohEnabled && (
                  <span
                    title={`${t('doh.title')}: ${shield.dohProvider}`}
                    className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)] text-[9px] font-semibold uppercase shrink-0"
                  >
                    <GlobeLock className="w-2.5 h-2.5" /> DoH
                  </span>
                )}
              </div>
              <div className="text-[11px] text-chrome-muted">
                {shield.enabled ? t('shield.active') : t('shield.paused')}
              </div>
            </div>
          </div>
          <div className="flex items-center gap-1.5 shrink-0">
            <ToggleSwitch
              ariaLabel={t('shield.title')}
              checked={shield.enabled}
              onChange={(v) =>
                updateShield({ enabled: v }, v ? t('shield.active') : t('shield.paused'))
              }
            />
            <button
              type="button"
              aria-label={t('common.close')}
              onClick={() => setActivePopover('none')}
              className="btn-ghost w-7 h-7"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        {/* Per-site Master Toggle + Granular Site Overrides */}
        {!isInternal && host && (
          <div className="rounded-xl bg-chrome-bg border border-chrome overflow-hidden">
            <div className="flex items-center justify-between px-3 py-2">
              <div className="min-w-0 pr-2">
                <div className="text-[12px] font-medium truncate flex items-center gap-1.5">
                  <span>{isWhitelisted ? t('shield.sitePaused') : t('shield.siteActive')}</span>
                  {siteOverride && (
                    <span className="text-[9px] px-1.5 py-0.5 rounded bg-accent-soft text-accent font-semibold">
                      {t('shield.siteOverrideCustom')}
                    </span>
                  )}
                </div>
                <div className="text-[10px] text-chrome-muted truncate font-mono">{host}</div>
              </div>
              <ToggleSwitch
                ariaLabel={`${t('shield.title')}: ${host}`}
                checked={!isWhitelisted}
                onChange={async () => {
                  await api.security.toggleWhitelist(origin);
                  await refreshSiteSecurity();
                }}
              />
            </div>

            <div className="border-t border-chrome">
              <button
                type="button"
                onClick={() => setShowSiteControls((v) => !v)}
                className="w-full flex items-center justify-between px-3 py-1.5 text-[11px] font-medium text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
              >
                <span>{t('shield.siteOverrideTitle')}</span>
                {showSiteControls ? (
                  <ChevronDown className="w-3.5 h-3.5" />
                ) : (
                  <ChevronRight className="w-3.5 h-3.5" />
                )}
              </button>

              {showSiteControls && (
                <div className="px-3 pb-2.5 pt-1 space-y-2 border-t border-chrome">
                  <SiteOverrideRow
                    label={t('settings.blockAds')}
                    checked={effectiveSite.blockAds}
                    onChange={(v) => updateSiteOverride({ blockAds: v })}
                  />
                  <SiteOverrideRow
                    label={t('settings.blockTrackers')}
                    checked={effectiveSite.blockTrackers}
                    onChange={(v) => updateSiteOverride({ blockTrackers: v })}
                  />
                  <SiteOverrideRow
                    label={t('shield.blockScripts')}
                    icon={<Code2 className="w-3 h-3 text-[var(--aether-warning-fg)]" />}
                    checked={effectiveSite.blockScripts}
                    onChange={(v) => updateSiteOverride({ blockScripts: v })}
                  />
                  <SiteOverrideRow
                    label={t('shield.antiFingerprint')}
                    checked={effectiveSite.antiFingerprint}
                    onChange={(v) => updateSiteOverride({ antiFingerprint: v })}
                  />
                  <SiteOverrideRow
                    label={t('shield.block3pCookies')}
                    checked={effectiveSite.blockThirdPartyCookies}
                    onChange={(v) => updateSiteOverride({ blockThirdPartyCookies: v })}
                  />
                  <SiteOverrideRow
                    label={t('shield.httpsOnly')}
                    checked={effectiveSite.httpsOnly}
                    onChange={(v) => updateSiteOverride({ httpsOnly: v })}
                  />
                  {siteOverride && (
                    <button
                      type="button"
                      onClick={handleResetSiteOverride}
                      className="w-full flex items-center justify-center gap-1 py-1 rounded-lg bg-chrome-surface border border-chrome hover:border-accent text-[11px] text-chrome-muted hover:text-chrome"
                    >
                      <RotateCcw className="w-3 h-3" />
                      {t('shield.siteOverrideReset')}
                    </button>
                  )}
                </div>
              )}
            </div>
          </div>
        )}

        {/* Breakdown stats */}
        <div className="grid grid-cols-2 gap-1.5">
          <StatBox label={t('shield.adsBlocked')} value={shieldStats.adBlockCount} color="text-[var(--aether-success-fg)]" />
          <StatBox label={t('shield.trackers')} value={shieldStats.trackerBlockCount} color="text-[var(--aether-info-fg)]" />
          <StatBox label={t('shield.cookieBannersBlocked')} value={shieldStats.cookieBannersBlocked} color="text-[var(--aether-warning-fg)]" />
          <StatBox label={t('shield.httpsUpgrades')} value={shieldStats.httpsUpgrades} color="text-accent" />
        </div>

        <div className="flex items-center justify-between px-3 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-[11px] text-chrome-muted">
          <span>
            {t('shield.paramsStrippedLabel')}{' '}
            <strong className="text-chrome tabular-nums">{shieldStats.trackingParamsStripped}</strong>
          </span>
          <span>
            {t('shield.savedLabel')}{' '}
            <strong className="text-[var(--aether-success-fg)] tabular-nums">
              {formatBytes(shieldStats.estimatedBytesSaved)}
            </strong>
          </span>
        </div>

        {/* Global quick toggles */}
        <div className="space-y-2 pt-2 border-t border-chrome">
          <div className="flex items-center justify-between text-[12px]">
            <span className="flex items-center gap-2">
              <Lock className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />
              {t('shield.httpsOnly')}
            </span>
            <ToggleSwitch
              ariaLabel={t('shield.httpsOnly')}
              checked={shield.httpsOnly}
              onChange={(v) => updateShield({ httpsOnly: v })}
            />
          </div>
          <div className="flex items-center justify-between text-[12px]">
            <span className="flex items-center gap-2">
              <Fingerprint className="w-3.5 h-3.5 text-[var(--aether-info-fg)]" />
              {t('shield.antiFingerprint')}
            </span>
            <ToggleSwitch
              ariaLabel={t('shield.antiFingerprint')}
              checked={shield.antiFingerprint}
              onChange={(v) => updateShield({ antiFingerprint: v })}
            />
          </div>
          <div className="flex items-center justify-between text-[12px]">
            <span className="flex items-center gap-2">
              <Shield className="w-3.5 h-3.5 text-accent" />
              {t('shield.block3pCookies')}
            </span>
            <ToggleSwitch
              ariaLabel={t('shield.block3pCookies')}
              checked={shield.blockThirdPartyCookies}
              onChange={(v) => updateShield({ blockThirdPartyCookies: v })}
            />
          </div>
          <div className="flex items-center justify-between text-[12px]">
            <span className="flex items-center gap-2">
              <ShieldAlert className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />
              {t('shield.blockCookieBanners')}
            </span>
            <ToggleSwitch
              ariaLabel={t('shield.blockCookieBanners')}
              checked={shield.blockCookieBanners}
              onChange={(v) => updateShield({ blockCookieBanners: v })}
            />
          </div>
        </div>

        {/* Live Recently Blocked Feed */}
        <div className="pt-2 border-t border-chrome space-y-1.5">
          <div className="flex items-center justify-between text-[10px] font-semibold uppercase tracking-wider text-chrome-muted">
            <span>{t('shield.recentlyBlocked')}</span>
            {tabBlocked.length > 0 && <span className="tabular-nums">{tabBlocked.length}</span>}
          </div>
          {tabBlocked.length === 0 ? (
            <div className="text-[11px] text-chrome-muted py-1">
              {t('shield.noneBlockedYet')}
            </div>
          ) : (
            <div className="max-h-24 overflow-y-auto space-y-1 pr-0.5">
              {tabBlocked.slice(0, 10).map((ev, i) => (
                <div
                  key={`${ev.timestamp}-${i}`}
                  title={ev.url}
                  className="flex items-center justify-between gap-2 px-2 py-1 rounded-lg bg-chrome-bg border border-chrome text-[11px]"
                >
                  <span className="truncate text-chrome font-mono text-[10px]">
                    {getHostname(ev.url)}
                  </span>
                  <span
                    className={`px-1.5 py-0.5 rounded text-[9px] font-semibold uppercase shrink-0 ${
                      ev.category === 'ad'
                        ? 'bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)]'
                        : ev.category === 'tracker'
                          ? 'bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)]'
                          : 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)]'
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

        {/* Panic Burn Session Control */}
        {!confirmBurn ? (
          <div className="grid grid-cols-2 gap-1.5">
            <button
              type="button"
              onClick={() => openInternalPage('settings?section=privacy')}
              className="py-1.5 px-2 rounded-lg bg-chrome-elevated hover:bg-chrome-hover text-[11px] font-medium text-chrome truncate"
            >
              {t('shield.configure')}
            </button>
            <button
              type="button"
              onClick={() => setConfirmBurn(true)}
              className="flex items-center justify-center gap-1 py-1.5 px-2 rounded-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-fg)] hover:opacity-90 text-[11px] font-semibold text-[var(--aether-danger-fg)]"
            >
              <Flame className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{t('panic.button')}</span>
            </button>
          </div>
        ) : (
          <div className="p-2.5 rounded-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-fg)] space-y-2">
            <div className="text-[11px] text-[var(--aether-danger-fg)] leading-snug">
              {t('panic.confirmDesc')}
            </div>
            <div className="flex gap-1.5">
              <button
                type="button"
                disabled={burning}
                onClick={handlePanicBurn}
                className="flex-1 flex items-center justify-center gap-1 py-1.5 rounded-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-fg)] text-[var(--aether-danger-fg)] text-[11px] font-semibold hover:opacity-90 disabled:opacity-50"
              >
                <Flame className="w-3.5 h-3.5" />
                {burning ? t('panic.burning') : t('panic.button')}
              </button>
              <button
                type="button"
                onClick={() => setConfirmBurn(false)}
                className="px-3 py-1.5 rounded-lg bg-chrome-elevated text-[11px]"
              >
                {t('common.cancel')}
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
};

const SiteOverrideRow: React.FC<{
  label: string;
  icon?: React.ReactNode;
  checked: boolean;
  onChange: (val: boolean) => void;
}> = ({ label, icon, checked, onChange }) => (
  <label className="flex items-center justify-between gap-2 text-[11px] cursor-pointer">
    <span className="flex items-center gap-1.5 text-chrome truncate">
      {icon}
      <span className="truncate">{label}</span>
    </span>
    <input
      type="checkbox"
      checked={checked}
      onChange={(e) => onChange(e.target.checked)}
      className="accent-[var(--aether-accent)]"
    />
  </label>
);

const StatBox: React.FC<{ label: string; value: string | number; color: string }> = ({
  label,
  value,
  color,
}) => (
  <div className="rounded-xl bg-chrome-bg border border-chrome px-3 py-2">
    <div className={`text-[14px] font-bold tabular-nums ${color}`}>{value}</div>
    <div className="text-[10px] text-chrome-muted truncate">{label}</div>
  </div>
);
