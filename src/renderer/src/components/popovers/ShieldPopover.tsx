import React, { useEffect, useState } from 'react';
import {
  Ban,
  ChevronDown,
  ChevronRight,
  Code2,
  Cookie,
  EyeOff,
  Fingerprint,
  Flame,
  GlobeLock,
  Link2Off,
  Lock,
  RefreshCw,
  RotateCcw,
  Shield,
  ShieldAlert,
  ShieldCheck,
  ShieldOff,
  SlidersHorizontal,
} from 'lucide-react';
import type { BounceTrackerStatus, FilterListsStatus } from '@shared/types';
import type {
  BlockedRequestEvent,
  ShieldConfig,
  ShieldStats,
  SiteShieldOverride,
} from '@shared/security-types';
import {
  useActiveTab,
  useApi,
  useCapabilities,
  usePopoverState,
  useSettingsCore,
  useShieldStats,
  useSiteSecurity,
  useTabsActions,
  useToast,
} from '../../store/useBrowserStore';
import { tl, useI18n } from '../../i18n';
import { formatBytes, formatNumber, getHostname, isInternalUrl } from '../../utils/format';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { AnchoredPopover } from '../AnchoredPopover';
import { Checkbox } from '../Checkbox';
import { ToggleSwitch } from '../ToggleSwitch';
import {
  ariaLabelButtonSelector,
  popoverTriggerSelector,
  usePopoverAnchorRect,
} from './usePopoverAnchor';

export const ShieldPopover: React.FC = () => {
  const api = useApi();
  const capabilities = useCapabilities();
  const { settings } = useSettingsCore();
  const { shieldStats, recentBlocked } = useShieldStats();
  const { showToast } = useToast();
  const { activePopover, setActivePopover } = usePopoverState();
  const { activeTab } = useActiveTab();
  const { openInternalPage } = useTabsActions();
  const { activeSiteSecurity, refreshSiteSecurity } = useSiteSecurity();
  const { t, lang } = useI18n();

  const [filterStatus, setFilterStatus] = useState<FilterListsStatus | null>(null);
  const [bounceStatus, setBounceStatus] = useState<BounceTrackerStatus | null>(null);
  const [liveShieldConfig, setLiveShieldConfig] = useState<ShieldConfig | null>(null);
  const [liveShieldStats, setLiveShieldStats] = useState<ShieldStats | null>(null);
  const [resettingStats, setResettingStats] = useState(false);
  const [purgingBounce, setPurgingBounce] = useState(false);
  const [updatingLists, setUpdatingLists] = useState(false);
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [showSiteControls, setShowSiteControls] = useState(false);
  const [confirmBurn, setConfirmBurn] = useState(false);
  const [burning, setBurning] = useState(false);

  const isOpen = activePopover === 'shield';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    popoverTriggerSelector('shield'),
    ariaLabelButtonSelector(t('shield.title')),
    '.aether-omnibox',
  ]);

  useEffect(() => {
    if (!isOpen) {
      setConfirmBurn(false);
      setLiveShieldConfig(null);
      setLiveShieldStats(null);
      return;
    }
    let active = true;
    api.security
      .getFilterLists()
      .then((res) => {
        if (active) setFilterStatus(res);
      })
      .catch((err) => {
        logIgnoredError('ShieldPopover.getFilterLists', err);
        if (active) showToast(t('common.actionFailed'), 'error');
      });
    if (typeof api.security.getBounceStatus === 'function') {
      api.security
        .getBounceStatus()
        .then((res) => {
          if (active) setBounceStatus(res);
        })
        .catch((err) => {
          logIgnoredError('ShieldPopover.getBounceStatus', err);
        });
    }
    if (typeof api.security.getShieldConfig === 'function') {
      api.security
        .getShieldConfig()
        .then((cfg) => {
          if (active && cfg) setLiveShieldConfig(cfg);
        })
        .catch((err) => {
          logIgnoredError('ShieldPopover.getShieldConfig', err);
        });
    }
    if (typeof api.security.getShieldStats === 'function') {
      api.security
        .getShieldStats()
        .then((stats) => {
          if (active && stats) setLiveShieldStats(stats);
        })
        .catch((err) => {
          logIgnoredError('ShieldPopover.getShieldStats', err);
        });
    }
    return () => {
      active = false;
    };
  }, [isOpen, api, showToast, t]);

  if (!isOpen) return null;

  const shield = liveShieldConfig ?? settings.shield;
  const effectiveStats = liveShieldStats ?? shieldStats;
  const isInternal = !activeTab || isInternalUrl(activeTab.url);
  const origin = activeSiteSecurity?.origin || activeTab?.url || '';
  const host = isInternal
    ? ''
    : getHostname(origin || activeTab?.url || '')
        .trim()
        .replace(/\.+$/, '')
        .toLowerCase();
  const isWhitelisted = activeSiteSecurity?.isWhitelisted ?? false;
  const siteActive = shield.enabled && !isWhitelisted;
  const siteOverride: SiteShieldOverride | undefined = host ? shield.siteOverrides?.[host] : undefined;
  const blockedOnSite = activeSiteSecurity?.blockedOnPage ?? activeTab?.blockedCount ?? 0;

  const effectiveSite: SiteShieldOverride = siteOverride ?? {
    host,
    enabled: siteActive,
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
      const res = await api.security.updateFilterLists();
      const fresh = await api.security.getFilterLists();
      setFilterStatus(fresh);
      const total = res.totalRules ?? fresh.totalRules;
      showToast(t('filters.updated', { count: formatNumber(total, lang) }), 'shield');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setUpdatingLists(false);
    }
  };

  const updateShield = async (patch: Partial<typeof shield>, toastMsg?: string) => {
    try {
      await api.security.updateShieldConfig(patch);
      setLiveShieldConfig((prev) => (prev ? { ...prev, ...patch } : null));
      if (toastMsg) showToast(toastMsg, 'shield');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleResetStats = async () => {
    if (resettingStats || typeof api.security.resetShieldStats !== 'function') return;
    setResettingStats(true);
    try {
      await api.security.resetShieldStats();
      setLiveShieldStats({
        ...effectiveStats,
        totalBlocked: 0,
        adBlockCount: 0,
        trackerBlockCount: 0,
        cryptominerBlockCount: 0,
        malwareBlockCount: 0,
        httpsUpgrades: 0,
        trackingParamsStripped: 0,
        popupsBlocked: 0,
        cookieBannersBlocked: 0,
        estimatedBytesSaved: 0,
        estimatedTimeSavedMs: 0,
        perTabBlocked: {},
      });
      if (typeof api.security.getShieldStats === 'function') {
        const fresh = await api.security.getShieldStats().catch((err) => {
          logIgnoredError('ShieldPopover.refreshStatsAfterReset', err);
          return null;
        });
        if (fresh) setLiveShieldStats(fresh);
      }
      showToast(t('shield.resetStatsDone'), 'shield');
    } catch (err) {
      logIgnoredError('ShieldPopover.resetShieldStats', err);
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setResettingStats(false);
    }
  };

  const handleToggleWhitelist = async () => {
    if (!origin) return;
    try {
      await api.security.toggleWhitelist(origin);
      await refreshSiteSecurity();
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

  const handlePurgeBounce = async () => {
    if (purgingBounce || typeof api.security.purgeBounceTrackers !== 'function') return;
    setPurgingBounce(true);
    try {
      const res = await api.security.purgeBounceTrackers();
      setBounceStatus(res.status);
      showToast(
        tl(t, 'privacy.bouncePurgedToast', `Purged ${res.count} bounce tracker(s)`, {
          count: res.count,
        }),
        'shield'
      );
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setPurgingBounce(false);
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
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBurning(false);
    }
  };

  const getCategoryLabel = (category: BlockedRequestEvent['category']): string => {
    switch (category) {
      case 'ad':
        return t('shield.adsBlocked');
      case 'tracker':
        return t('shield.trackers');
      case 'cryptominer':
        return t('shield.cryptominers');
      case 'malware':
        return t('shield.safeBrowsing');
      case 'custom':
      default:
        return t('shield.customRule');
    }
  };

  const tabBlocked = activeTab
    ? recentBlocked.filter((ev) => ev.tabId === activeTab.id)
    : [];

  const footerContent = !confirmBurn ? (
    <div className="grid grid-cols-2 gap-2">
      <button
        type="button"
        onClick={() => {
          setActivePopover('none');
          void openInternalPage('settings?section=privacy');
        }}
        className="aether-btn-secondary py-1.5 px-2.5 text-micro"
      >
        <SlidersHorizontal className="w-3.5 h-3.5 shrink-0 text-chrome-muted" />
        <span className="truncate">{t('settings.privacy')}</span>
      </button>
      <button
        type="button"
        onClick={() => setConfirmBurn(true)}
        className="aether-btn-danger py-1.5 px-2.5 text-micro"
      >
        <Flame className="w-3.5 h-3.5 shrink-0" />
        <span className="truncate">{t('panic.button')}</span>
      </button>
    </div>
  ) : (
    <div className="p-2.5 rounded-ae-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] space-y-2">
      <div className="text-micro font-semibold text-[var(--aether-danger-fg)] flex items-center gap-1.5">
        <Flame className="w-3.5 h-3.5 shrink-0" />
        <span>{t('panic.title')}</span>
      </div>
      <div className="text-micro text-[var(--aether-danger-fg)] leading-snug opacity-95">
        {t('panic.confirmDesc')}
      </div>
      <div className="flex gap-1.5">
        <button
          type="button"
          disabled={burning}
          onClick={() => void handlePanicBurn()}
          className="aether-btn-danger flex-1 py-1.5 px-2.5 text-caption"
        >
          <Flame className="w-3.5 h-3.5" />
          {burning ? t('panic.burning') : t('panic.button')}
        </button>
        <button
          type="button"
          onClick={() => setConfirmBurn(false)}
          className="aether-btn-secondary py-1.5 px-3 text-micro"
        >
          {t('common.cancel')}
        </button>
      </div>
    </div>
  );

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={() => setActivePopover('none')}
      ariaLabel={t('shield.title')}
      anchorRect={anchorRect}
      align="end"
      size="md"
      closeLabel={t('common.close')}
      icon={
        <div
          className={`w-7 h-7 rounded-ae-md flex items-center justify-center ${
            shield.enabled
              ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
              : 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
          }`}
        >
          {shield.enabled ? (
            <ShieldCheck className="w-3.5 h-3.5" />
          ) : (
            <ShieldOff className="w-3.5 h-3.5" />
          )}
        </div>
      }
      title={t('shield.title')}
      subtitle={shield.enabled ? t('shield.active') : t('shield.paused')}
      headerExtra={
        <ToggleSwitch
          ariaLabel={t('shield.title')}
          checked={shield.enabled}
          onChange={(v) =>
            void updateShield({ enabled: v }, v ? t('shield.active') : t('shield.paused'))
          }
        />
      }
      footer={footerContent}
    >
      <div className="p-3.5 space-y-2.5">
        {/* Brave Shields-Grade Current Site Section */}
        {!isInternal && host && (
          <div
            className={`rounded-ae-lg bg-tonal-tile shadow-ae-rest overflow-hidden transition-opacity ${
              siteActive ? '' : 'opacity-80'
            } ${!shield.enabled ? 'opacity-50' : ''}`}
          >
            <div className="px-3.5 py-3 flex items-center justify-between gap-3">
              <div className="min-w-0 flex-1 space-y-0.5">
                <div className="flex items-center gap-1.5 min-w-0">
                  <span
                    className={`w-2 h-2 rounded-full shrink-0 ${
                      siteActive ? 'bg-[var(--aether-tonal-teal)]' : 'bg-[var(--aether-danger-fg)]'
                    }`}
                  />
                  <span className="text-caption font-semibold text-chrome truncate font-mono">
                    {host}
                  </span>
                </div>
                <div className="flex items-center gap-2 flex-wrap">
                  <span className="text-micro text-chrome-secondary">
                    {siteActive ? t('shield.siteActive') : t('shield.sitePaused')}
                  </span>
                  {siteOverride && (
                    <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]">
                      {t('shield.siteOverrideCustom')}
                    </span>
                  )}
                  {capabilities.aggressiveShieldDefault && (
                    <span className="aether-badge bg-[var(--aether-tonal-surface)] text-chrome-muted">
                      {tl(t, 'shield.aggressiveBadge', 'Aggressive')}
                    </span>
                  )}
                </div>
              </div>
              <ToggleSwitch
                ariaLabel={`${t('shield.title')}: ${host}`}
                checked={siteActive}
                disabled={!shield.enabled}
                onChange={() => void handleToggleWhitelist()}
              />
            </div>

            {/* Per-site Blocked Hero Metric Strip */}
            <div className="px-3.5 py-2.5 bg-[color-mix(in_srgb,var(--aether-tonal-surface)_55%,transparent)] flex items-center justify-between gap-2">
              <div className="flex items-baseline gap-2 min-w-0">
                <span className="text-title font-mono font-bold leading-none tabular-nums text-[var(--aether-tonal-indigo)]">
                  {formatNumber(blockedOnSite, lang)}
                </span>
                <span className="text-micro text-chrome-muted truncate">
                  {t('shield.blockedThisSite')}
                </span>
              </div>
              <div className="flex items-center gap-1.5 shrink-0">
                {effectiveSite.blockScripts && (
                  <span
                    title={t('shield.blockScripts')}
                    className="aether-badge bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] shrink-0"
                  >
                    <Code2 className="w-3 h-3" />
                    {t('shield.scriptsBlocked')}
                  </span>
                )}
                {shield.dohEnabled && (
                  <span
                    title={`${t('doh.title')}: ${shield.dohProvider}`}
                    className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shrink-0"
                  >
                    <GlobeLock className="w-3 h-3" />
                    DoH
                  </span>
                )}
              </div>
            </div>

            {/* Expandable Per-Site Granular Controls */}
            <div className="border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)]">
              <button
                type="button"
                disabled={!siteActive}
                aria-expanded={showSiteControls}
                onClick={() => setShowSiteControls((v) => !v)}
                className="w-full flex items-center justify-between px-3.5 py-2 text-micro font-medium text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)] disabled:opacity-45 transition-colors"
              >
                <span>{t('shield.siteOverrideTitle')}</span>
                {showSiteControls ? (
                  <ChevronDown className="w-3.5 h-3.5 text-chrome-muted" />
                ) : (
                  <ChevronRight className="w-3.5 h-3.5 text-chrome-muted rtl:rotate-180" />
                )}
              </button>

              {showSiteControls && (
                <div
                  className={`px-3.5 pb-3 pt-2 space-y-2 border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)] bg-[color-mix(in_srgb,var(--aether-tonal-surface)_40%,transparent)] ${
                    !siteActive ? 'opacity-50 pointer-events-none' : ''
                  }`}
                >
                  <Checkbox
                    checked={effectiveSite.blockAds}
                    disabled={!siteActive}
                    onChange={(v) => void updateSiteOverride({ blockAds: v })}
                    label={t('settings.blockAds')}
                  />
                  <Checkbox
                    checked={effectiveSite.blockTrackers}
                    disabled={!siteActive}
                    onChange={(v) => void updateSiteOverride({ blockTrackers: v })}
                    label={t('settings.blockTrackers')}
                  />
                  <Checkbox
                    checked={effectiveSite.blockScripts}
                    disabled={!siteActive}
                    onChange={(v) => void updateSiteOverride({ blockScripts: v })}
                    label={
                      <span className="inline-flex items-center gap-1.5">
                        <Code2 className="w-3 h-3 text-[var(--aether-warning-fg)]" />
                        {t('shield.blockScripts')}
                      </span>
                    }
                  />
                  <Checkbox
                    checked={effectiveSite.antiFingerprint}
                    disabled={!siteActive}
                    onChange={(v) => void updateSiteOverride({ antiFingerprint: v })}
                    label={t('shield.antiFingerprint')}
                  />
                  <Checkbox
                    checked={effectiveSite.blockThirdPartyCookies}
                    disabled={!siteActive}
                    onChange={(v) => void updateSiteOverride({ blockThirdPartyCookies: v })}
                    label={t('shield.block3pCookies')}
                  />
                  <Checkbox
                    checked={effectiveSite.httpsOnly}
                    disabled={!siteActive}
                    onChange={(v) => void updateSiteOverride({ httpsOnly: v })}
                    label={t('shield.httpsOnly')}
                  />
                  {siteOverride && (
                    <button
                      type="button"
                      disabled={!siteActive}
                      onClick={() => void handleResetSiteOverride()}
                      className="aether-btn-secondary w-full py-1.5 text-micro disabled:opacity-50"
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

        {/* Clean Total Protection Breakdown (Material 3 tonal stat tiles) */}
        <div className="space-y-2">
          <div className="grid grid-cols-2 gap-2">
            <StatTile
              icon={<Ban className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />}
              label={t('shield.adsBlocked')}
              value={formatNumber(effectiveStats.adBlockCount, lang)}
            />
            <StatTile
              icon={<EyeOff className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)]" />}
              label={t('shield.trackers')}
              value={formatNumber(effectiveStats.trackerBlockCount, lang)}
            />
            <StatTile
              icon={<Cookie className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />}
              label={t('shield.cookieBannersBlocked')}
              value={formatNumber(effectiveStats.cookieBannersBlocked, lang)}
            />
            <StatTile
              icon={<Lock className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />}
              label={t('shield.httpsUpgrades')}
              value={formatNumber(effectiveStats.httpsUpgrades, lang)}
            />
          </div>
          <div className="flex items-center justify-between gap-2 px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-micro text-chrome-muted">
            <span className="truncate">
              {t('shield.paramsStrippedLabel')}{' '}
              <strong className="text-chrome font-mono font-semibold tabular-nums">
                {formatNumber(effectiveStats.trackingParamsStripped, lang)}
              </strong>
            </span>
            <div className="flex items-center gap-2 shrink-0">
              <span>
                {t('shield.savedLabel')}{' '}
                <strong className="text-[var(--aether-tonal-teal)] font-mono font-semibold tabular-nums">
                  {formatBytes(effectiveStats.estimatedBytesSaved)}
                </strong>
              </span>
              {typeof api.security.resetShieldStats === 'function' && (
                <button
                  type="button"
                  disabled={resettingStats}
                  onClick={() => void handleResetStats()}
                  className="inline-flex items-center gap-1 text-[var(--aether-tonal-indigo)] hover:opacity-85 font-semibold disabled:opacity-50"
                >
                  <RotateCcw className={`w-3 h-3 ${resettingStats ? 'animate-spin' : ''}`} />
                  <span>{t('shield.resetStats')}</span>
                </button>
              )}
            </div>
          </div>
        </div>

        {/* Collapsible Global Protections, Blocked Log & Filter Lists */}
        <div className="rounded-ae-lg bg-tonal-tile shadow-ae-rest overflow-hidden">
          <button
            type="button"
            onClick={() => setShowAdvanced((v) => !v)}
            aria-expanded={showAdvanced}
            className="w-full flex items-center justify-between px-3.5 py-2.5 text-caption font-semibold text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors"
          >
            <span>{t('shield.globalProtections')}</span>
            {showAdvanced ? (
              <ChevronDown className="w-4 h-4 text-chrome-muted" />
            ) : (
              <ChevronRight className="w-4 h-4 text-chrome-muted rtl:rotate-180" />
            )}
          </button>

          {showAdvanced && (
            <div className="px-3.5 pb-3 pt-2.5 border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)] space-y-3 bg-[color-mix(in_srgb,var(--aether-tonal-surface)_35%,transparent)]">
              <div
                className={`space-y-2 transition-opacity ${
                  !shield.enabled ? 'opacity-45 pointer-events-none' : ''
                }`}
              >
                <ShieldToggleRow
                  icon={<Ban className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />}
                  label={t('settings.blockAds')}
                  checked={shield.blockAds}
                  disabled={!shield.enabled}
                  onChange={(v) => void updateShield({ blockAds: v })}
                />
                <ShieldToggleRow
                  icon={<EyeOff className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)]" />}
                  label={t('settings.blockTrackers')}
                  checked={shield.blockTrackers}
                  disabled={!shield.enabled}
                  onChange={(v) => void updateShield({ blockTrackers: v })}
                />
                <ShieldToggleRow
                  icon={<Lock className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />}
                  label={t('shield.httpsOnly')}
                  checked={shield.httpsOnly}
                  disabled={!shield.enabled}
                  onChange={(v) => void updateShield({ httpsOnly: v })}
                />
                <ShieldToggleRow
                  icon={<Fingerprint className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)]" />}
                  label={t('shield.antiFingerprint')}
                  checked={shield.antiFingerprint}
                  disabled={!shield.enabled}
                  onChange={(v) => void updateShield({ antiFingerprint: v })}
                />
                <ShieldToggleRow
                  icon={<Shield className="w-3.5 h-3.5 text-accent" />}
                  label={t('shield.block3pCookies')}
                  checked={shield.blockThirdPartyCookies}
                  disabled={!shield.enabled}
                  onChange={(v) => void updateShield({ blockThirdPartyCookies: v })}
                />
                <ShieldToggleRow
                  icon={<ShieldAlert className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />}
                  label={t('shield.blockCookieBanners')}
                  checked={shield.blockCookieBanners}
                  disabled={!shield.enabled}
                  onChange={(v) => void updateShield({ blockCookieBanners: v })}
                />
                <ShieldToggleRow
                  icon={<Link2Off className="w-3.5 h-3.5 text-chrome-muted" />}
                  label={t('shield.stripTracking')}
                  checked={shield.stripTrackingParams}
                  disabled={!shield.enabled}
                  onChange={(v) => void updateShield({ stripTrackingParams: v })}
                />
              </div>

              {/* Live Recently Blocked Feed */}
              <div className="pt-2.5 border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)] space-y-1.5">
                <div className="flex items-center justify-between">
                  <span className="aether-section-label">{t('shield.recentlyBlocked')}</span>
                  {tabBlocked.length > 0 && (
                    <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono tabular-nums">
                      {formatNumber(tabBlocked.length, lang)}
                    </span>
                  )}
                </div>
                {tabBlocked.length === 0 ? (
                  <div className="text-micro text-chrome-muted py-1">
                    {t('shield.noneBlockedYet')}
                  </div>
                ) : (
                  <div className="max-h-28 overflow-y-auto space-y-1 pe-0.5">
                    {tabBlocked.slice(0, 12).map((ev, i) => (
                      <div
                        key={`${ev.timestamp}-${i}`}
                        title={ev.url}
                        className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-ae-md bg-tonal-tile shadow-ae-rest text-micro"
                      >
                        <span className="truncate text-chrome font-mono">
                          {getHostname(ev.url)}
                        </span>
                        <span
                          className={`aether-badge shrink-0 ${
                            ev.category === 'ad'
                              ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                              : ev.category === 'tracker'
                                ? 'bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)]'
                                : 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)]'
                          }`}
                        >
                          {getCategoryLabel(ev.category)}
                        </span>
                      </div>
                    ))}
                  </div>
                )}
              </div>

              {/* Bounce Tracker Summary + Quick Purge */}
              {bounceStatus && typeof api.security.purgeBounceTrackers === 'function' && (
                <div className="flex items-center justify-between gap-2 px-2.5 py-2 rounded-ae-md bg-tonal-tile shadow-ae-rest text-micro">
                  <span className="text-chrome-secondary truncate font-mono tabular-nums">
                    {tl(
                      t,
                      'privacy.bounceSummary',
                      `Bounce: ${bounceStatus.pendingCount} pending · ${bounceStatus.totalPurged} purged`,
                      {
                        pending: bounceStatus.pendingCount,
                        purged: bounceStatus.totalPurged,
                      }
                    )}
                  </span>
                  <button
                    type="button"
                    disabled={purgingBounce}
                    onClick={() => void handlePurgeBounce()}
                    className="inline-flex items-center gap-1 text-[var(--aether-tonal-indigo)] hover:opacity-85 font-semibold disabled:opacity-50 shrink-0"
                  >
                    {tl(t, 'privacy.bouncePurgeBtn', 'Purge Trackers')}
                  </button>
                </div>
              )}

              {/* Filter Lists Summary + Refresh */}
              <div className="flex items-center justify-between gap-2 px-2.5 py-2 rounded-ae-md bg-tonal-tile shadow-ae-rest text-micro">
                <span className="text-chrome-secondary truncate font-mono tabular-nums">
                  {filterStatus
                    ? t('filters.rulesActive', { count: formatNumber(filterStatus.totalRules, lang) })
                    : t('filters.title')}
                </span>
                <button
                  type="button"
                  disabled={updatingLists}
                  onClick={() => void handleUpdateLists()}
                  className="inline-flex items-center gap-1 text-[var(--aether-tonal-indigo)] hover:opacity-85 font-semibold disabled:opacity-50 shrink-0"
                >
                  <RefreshCw className={`w-3 h-3 ${updatingLists ? 'animate-spin' : ''}`} />
                  {updatingLists ? t('filters.updating') : t('filters.updateBtn')}
                </button>
              </div>
            </div>
          )}
        </div>
      </div>
    </AnchoredPopover>
  );
};

const StatTile: React.FC<{ icon: React.ReactNode; label: string; value: string | number }> = ({
  icon,
  label,
  value,
}) => (
  <div className="px-3 py-2.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest flex items-center gap-2.5 min-w-0">
    <span className="w-7 h-7 rounded-ae-md bg-[var(--aether-tonal-surface)] flex items-center justify-center shrink-0">
      {icon}
    </span>
    <div className="min-w-0 flex-1">
      <div className="text-subhead font-mono font-bold leading-tight tabular-nums text-chrome">{value}</div>
      <div className="text-micro text-chrome-muted truncate mt-0.5">{label}</div>
    </div>
  </div>
);

const ShieldToggleRow: React.FC<{
  icon: React.ReactNode;
  label: string;
  checked: boolean;
  disabled: boolean;
  onChange: (checked: boolean) => void;
}> = ({ icon, label, checked, disabled, onChange }) => (
  <div className="flex items-center justify-between gap-2 text-caption">
    <span className="flex items-center gap-2 min-w-0 text-chrome-secondary">
      <span className="shrink-0">{icon}</span>
      <span className="truncate">{label}</span>
    </span>
    <ToggleSwitch
      size="sm"
      ariaLabel={label}
      checked={checked}
      disabled={disabled}
      onChange={onChange}
    />
  </div>
);
