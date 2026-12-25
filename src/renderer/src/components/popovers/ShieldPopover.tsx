import React, { useEffect, useRef, useState } from 'react';
import {
  Ban,
  Cookie,
  EyeOff,
  Flame,
  Lock,
  RotateCcw,
  ShieldCheck,
  ShieldOff,
  SlidersHorizontal,
} from 'lucide-react';
import type { BounceTrackerStatus, FilterListsStatus } from '@shared/types';
import type { ShieldConfig, ShieldStats, SiteShieldOverride } from '@shared/security-types';
import { DEFAULT_SHIELD_STATS } from '../../store/contexts';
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
import { ToggleSwitch } from '../ToggleSwitch';
import { ShieldAdvancedSection } from './shield/ShieldAdvancedSection';
import { ShieldSiteSection, StatTile } from './shield/ShieldParts';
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

  const mountedRef = useRef(true);
  const liveShieldConfigRef = useRef<ShieldConfig | null>(null);
  const shieldConfigSeqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const isOpen = activePopover === 'shield';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    popoverTriggerSelector('shield'),
    ariaLabelButtonSelector(t('shield.title')),
    '.aether-omnibox',
  ]);

  useEffect(() => {
    if (!isOpen) {
      setConfirmBurn(false);
      liveShieldConfigRef.current = null;
      shieldConfigSeqRef.current += 1;
      setLiveShieldConfig(null);
      setLiveShieldStats(null);
      return;
    }
    let active = true;
    const loadSeq = shieldConfigSeqRef.current;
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
          if (active && cfg && shieldConfigSeqRef.current === loadSeq) {
            liveShieldConfigRef.current = cfg;
            setLiveShieldConfig(cfg);
          }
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
  const siteOverride: SiteShieldOverride | undefined = host
    ? shield.siteOverrides?.[host]
    : undefined;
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

  const applyLiveShieldConfig = (next: ShieldConfig | null) => {
    liveShieldConfigRef.current = next;
    if (mountedRef.current) setLiveShieldConfig(next);
  };

  const syncShieldConfigFromHost = async (seq: number) => {
    if (typeof api.security.getShieldConfig !== 'function') return;
    const fresh = await api.security.getShieldConfig().catch((err) => {
      logIgnoredError('ShieldPopover.refreshShieldConfig', err);
      return null;
    });
    if (fresh && mountedRef.current && shieldConfigSeqRef.current === seq) {
      applyLiveShieldConfig(fresh);
    }
  };

  const handleUpdateLists = async () => {
    setUpdatingLists(true);
    try {
      const res = await api.security.updateFilterLists();
      const fresh = await api.security.getFilterLists();
      if (!mountedRef.current) return;
      setFilterStatus(fresh);
      const total = res.totalRules ?? fresh.totalRules;
      showToast(t('filters.updated', { count: formatNumber(total, lang) }), 'shield');
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      if (mountedRef.current) setUpdatingLists(false);
    }
  };

  const updateShield = async (patch: Partial<ShieldConfig>, toastMsg?: string) => {
    const seq = ++shieldConfigSeqRef.current;
    const base = liveShieldConfigRef.current ?? settings.shield;
    const next: ShieldConfig = { ...base, ...patch };
    applyLiveShieldConfig(next);
    try {
      await api.security.updateShieldConfig(patch);
      if (toastMsg && mountedRef.current) showToast(toastMsg, 'shield');
    } catch {
      if (shieldConfigSeqRef.current === seq) {
        applyLiveShieldConfig(base);
      } else {
        void syncShieldConfigFromHost(shieldConfigSeqRef.current);
      }
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleResetStats = async () => {
    if (resettingStats || typeof api.security.resetShieldStats !== 'function') return;
    setResettingStats(true);
    try {
      await api.security.resetShieldStats();
      if (mountedRef.current) setLiveShieldStats({ ...DEFAULT_SHIELD_STATS });
      if (typeof api.security.getShieldStats === 'function') {
        const fresh = await api.security.getShieldStats().catch((err) => {
          logIgnoredError('ShieldPopover.refreshStatsAfterReset', err);
          return null;
        });
        if (fresh && mountedRef.current) setLiveShieldStats(fresh);
      }
      if (mountedRef.current) showToast(t('shield.resetStatsDone'), 'shield');
    } catch (err) {
      logIgnoredError('ShieldPopover.resetShieldStats', err);
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      if (mountedRef.current) setResettingStats(false);
    }
  };

  const handleToggleWhitelist = async () => {
    if (!origin) return;
    try {
      await api.security.toggleWhitelist(origin);
      await refreshSiteSecurity();
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    }
  };

  const updateSiteOverride = async (patch: Partial<SiteShieldOverride>) => {
    if (!host) return;
    const seq = ++shieldConfigSeqRef.current;
    const base = liveShieldConfigRef.current ?? settings.shield;
    const currentSite: SiteShieldOverride = base.siteOverrides?.[host] ?? {
      host,
      enabled: base.enabled && !isWhitelisted,
      blockAds: base.blockAds,
      blockTrackers: base.blockTrackers,
      blockScripts: false,
      antiFingerprint: base.antiFingerprint,
      blockThirdPartyCookies: base.blockThirdPartyCookies,
      httpsOnly: base.httpsOnly,
    };
    const nextOverride: SiteShieldOverride = { ...currentSite, ...patch, host };
    const nextConfig: ShieldConfig = {
      ...base,
      siteOverrides: { ...(base.siteOverrides ?? {}), [host]: nextOverride },
    };
    applyLiveShieldConfig(nextConfig);
    try {
      await api.security.setSiteOverride(host, nextOverride);
      await refreshSiteSecurity();
      await syncShieldConfigFromHost(seq);
    } catch {
      if (shieldConfigSeqRef.current === seq) {
        applyLiveShieldConfig(base);
      } else {
        await syncShieldConfigFromHost(shieldConfigSeqRef.current);
      }
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleResetSiteOverride = async () => {
    if (!host) return;
    const seq = ++shieldConfigSeqRef.current;
    const base = liveShieldConfigRef.current ?? settings.shield;
    const nextOverrides = { ...(base.siteOverrides ?? {}) };
    delete nextOverrides[host];
    applyLiveShieldConfig({ ...base, siteOverrides: nextOverrides });
    try {
      await api.security.setSiteOverride(host, null);
      await refreshSiteSecurity();
      await syncShieldConfigFromHost(seq);
      if (mountedRef.current) showToast(t('shield.siteOverrideReset'), 'shield');
    } catch {
      if (shieldConfigSeqRef.current === seq) {
        applyLiveShieldConfig(base);
      } else {
        await syncShieldConfigFromHost(shieldConfigSeqRef.current);
      }
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    }
  };

  const handlePurgeBounce = async () => {
    if (purgingBounce || typeof api.security.purgeBounceTrackers !== 'function') return;
    setPurgingBounce(true);
    try {
      const res = await api.security.purgeBounceTrackers();
      if (!mountedRef.current) return;
      setBounceStatus(res.status);
      showToast(
        tl(t, 'privacy.bouncePurgedToast', `Purged ${res.count} bounce tracker(s)`, {
          count: res.count,
        }),
        'shield'
      );
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      if (mountedRef.current) setPurgingBounce(false);
    }
  };

  const handlePanicBurn = async () => {
    setBurning(true);
    try {
      await api.security.panicBurn();
      if (!mountedRef.current) return;
      showToast(t('panic.doneToast'), 'shield');
      setConfirmBurn(false);
      setActivePopover('none');
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      if (mountedRef.current) setBurning(false);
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
        className="aether-btn-secondary py-1.5 px-2.5 text-caption"
      >
        <SlidersHorizontal className="w-3.5 h-3.5 shrink-0 text-chrome-muted" />
        <span className="truncate">{t('settings.privacy')}</span>
      </button>
      <button
        type="button"
        onClick={() => setConfirmBurn(true)}
        className="aether-btn-danger py-1.5 px-2.5 text-caption"
      >
        <Flame className="w-3.5 h-3.5 shrink-0" />
        <span className="truncate">{t('panic.button')}</span>
      </button>
    </div>
  ) : (
    <div className="p-2.5 rounded-ae-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] space-y-2">
      <div className="text-caption font-semibold text-[var(--aether-danger-fg)] flex items-center gap-1.5">
        <Flame className="w-3.5 h-3.5 shrink-0" />
        <span>{t('panic.title')}</span>
      </div>
      <div className="text-caption text-[var(--aether-danger-fg)] leading-snug opacity-95">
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
          className="aether-btn-secondary py-1.5 px-3 text-caption"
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
              ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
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
        {!isInternal && host && (
          <ShieldSiteSection
            host={host}
            shieldEnabled={shield.enabled}
            siteActive={siteActive}
            siteOverride={siteOverride}
            effectiveSite={effectiveSite}
            blockedOnSite={blockedOnSite}
            aggressiveShieldDefault={capabilities.aggressiveShieldDefault}
            dohEnabled={shield.dohEnabled}
            dohProvider={shield.dohProvider}
            showSiteControls={showSiteControls}
            lang={lang}
            onToggleSiteControls={() => setShowSiteControls((v) => !v)}
            onToggleWhitelist={() => void handleToggleWhitelist()}
            onUpdateSiteOverride={(patch) => void updateSiteOverride(patch)}
            onResetSiteOverride={() => void handleResetSiteOverride()}
            t={t}
          />
        )}

        <div className="space-y-2">
          <div className="grid grid-cols-2 gap-2">
            <StatTile
              icon={<Ban className="w-3.5 h-3.5 text-tonal-teal" />}
              label={t('shield.adsBlocked')}
              value={formatNumber(effectiveStats.adBlockCount, lang)}
            />
            <StatTile
              icon={<EyeOff className="w-3.5 h-3.5 text-tonal-indigo" />}
              label={t('shield.trackers')}
              value={formatNumber(effectiveStats.trackerBlockCount, lang)}
            />
            <StatTile
              icon={<Cookie className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />}
              label={t('shield.cookieBannersBlocked')}
              value={formatNumber(effectiveStats.cookieBannersBlocked, lang)}
            />
            <StatTile
              icon={<Lock className="w-3.5 h-3.5 text-tonal-teal" />}
              label={t('shield.httpsUpgrades')}
              value={formatNumber(effectiveStats.httpsUpgrades, lang)}
            />
          </div>
          <div className="flex items-center justify-between gap-2 px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-caption text-chrome-muted">
            <span className="truncate">
              {t('shield.paramsStrippedLabel')}{' '}
              <strong className="text-chrome font-mono font-semibold tabular-nums">
                {formatNumber(effectiveStats.trackingParamsStripped, lang)}
              </strong>
            </span>
            <div className="flex items-center gap-2 shrink-0">
              <span>
                {t('shield.savedLabel')}{' '}
                <strong className="text-tonal-teal font-mono font-semibold tabular-nums">
                  {formatBytes(effectiveStats.estimatedBytesSaved)}
                </strong>
              </span>
              {typeof api.security.resetShieldStats === 'function' && (
                <button
                  type="button"
                  disabled={resettingStats}
                  onClick={() => void handleResetStats()}
                  className="inline-flex items-center gap-1 text-tonal-indigo hover:opacity-85 font-semibold disabled:opacity-50"
                >
                  <RotateCcw className={`w-3 h-3 ${resettingStats ? 'animate-spin motion-reduce:animate-none' : ''}`} />
                  <span>{t('shield.resetStats')}</span>
                </button>
              )}
            </div>
          </div>
        </div>

        <ShieldAdvancedSection
          shield={shield}
          showAdvanced={showAdvanced}
          tabBlocked={tabBlocked}
          bounceStatus={bounceStatus}
          canPurgeBounce={typeof api.security.purgeBounceTrackers === 'function'}
          purgingBounce={purgingBounce}
          filterStatus={filterStatus}
          updatingLists={updatingLists}
          lang={lang}
          onToggleAdvanced={() => setShowAdvanced((v) => !v)}
          onUpdateShield={(patch) => void updateShield(patch)}
          onPurgeBounce={() => void handlePurgeBounce()}
          onUpdateLists={() => void handleUpdateLists()}
          t={t}
        />
      </div>
    </AnchoredPopover>
  );
};
