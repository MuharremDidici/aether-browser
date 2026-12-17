import React, { useEffect, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Flame,
  Loader2,
  Lock,
  Shield,
  ShieldAlert,
  Trash2,
} from 'lucide-react';
import { AetherMonogram } from '../chrome/AetherMonogram';
import type {
  PermissionDecision,
  PermissionType,
  SitePermissionRecord,
} from '@shared/security-types';
import {
  useApi,
  useOverlayCore,
  usePermissionPrompt,
  useSettingsCore,
  useSiteSecurity,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { formatDate, formatNumber, getHostname, isInternalUrl } from '../../utils/format';
import { AnchoredPopover } from '../AnchoredPopover';
import { ToggleSwitch } from '../ToggleSwitch';
import {
  ariaLabelButtonSelector,
  popoverTriggerSelector,
  usePopoverAnchorRect,
} from './usePopoverAnchor';

const normalizeCertTimestampMs = (ts: number): number =>
  ts > 1_000_000_000_000 ? ts : ts * 1000;

const PRIMARY_PERMISSION_TYPES: ReadonlySet<PermissionType> = new Set([
  'camera',
  'microphone',
  'geolocation',
  'notifications',
  'clipboard-read',
]);

export const SiteInfoPopover: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { activePopover, setActivePopover } = useOverlayCore();
  const { activeTab, activeWorkspace } = useTabsCore();
  const { activeSiteSecurity, refreshSiteSecurity } = useSiteSecurity();
  const { toggleForgetfulDomain } = usePermissionPrompt();
  const { showToast } = useToast();
  const { t, lang } = useI18n();

  const [sitePerms, setSitePerms] = useState<SitePermissionRecord[] | null>(null);
  const [showMorePerms, setShowMorePerms] = useState(false);
  const [togglingForgetful, setTogglingForgetful] = useState(false);
  const [clearingSiteData, setClearingSiteData] = useState(false);
  const [clearingPerms, setClearingPerms] = useState(false);

  const isOpen = activePopover === 'site-info' && Boolean(activeTab);
  const anchorRect = usePopoverAnchorRect(isOpen, [
    popoverTriggerSelector('site-info'),
    ariaLabelButtonSelector(t('omnibox.siteSecurity')),
    '.aether-omnibox',
  ]);

  const isInternal = !activeTab || isInternalUrl(activeTab.url);
  const origin = activeSiteSecurity?.origin || activeTab?.url || '';
  const displayOrigin = isInternal
    ? activeTab?.url || 'aether://newtab'
    : origin && origin !== 'null'
      ? origin
      : activeTab?.url || '';
  const domain = isInternal
    ? ''
    : getHostname(origin || activeTab?.url || '')
        .trim()
        .replace(/\.+$/, '')
        .toLowerCase();
  const forgetfulList = (settings.shield.forgetfulDomains ?? []).map((d) =>
    d.trim().replace(/\.+$/, '').toLowerCase()
  );
  const matchedForgetfulDomain =
    forgetfulList.find((d) => d === domain) ??
    forgetfulList.find((d) => Boolean(d) && domain.endsWith(`.${d}`));
  const isForgetful = Boolean(domain && matchedForgetfulDomain);

  useEffect(() => {
    if (!isOpen) {
      setShowMorePerms(false);
      setSitePerms(null);
      return;
    }
    if (isInternal || !origin) return;
    let alive = true;
    setSitePerms(null);
    api.security
      .getPermissions(origin)
      .then((list) => {
        if (alive) setSitePerms(list);
      })
      .catch(() => {
        if (alive) setSitePerms(activeSiteSecurity?.permissions ?? []);
      });
    return () => {
      alive = false;
    };
  }, [isOpen, isInternal, origin, api, activeSiteSecurity?.permissions]);

  if (!isOpen || !activeTab) return null;

  const allPerms: { type: PermissionType; label: string }[] = [
    { type: 'camera', label: t('siteInfo.camera') },
    { type: 'microphone', label: t('siteInfo.microphone') },
    { type: 'geolocation', label: t('siteInfo.location') },
    { type: 'notifications', label: t('siteInfo.notifications') },
    { type: 'clipboard-read', label: t('siteInfo.clipboard') },
    { type: 'clipboard-sanitized-write', label: t('permissions.clipboardWrite') },
    { type: 'midi', label: t('permissions.midi') },
    { type: 'usb', label: t('permissions.usb') },
    { type: 'serial', label: t('permissions.serial') },
    { type: 'hid', label: t('permissions.hid') },
    { type: 'pointerLock', label: t('permissions.pointerLock') },
    { type: 'fullscreen', label: t('permissions.fullscreen') },
    { type: 'media', label: t('media.title') },
    { type: 'openExternal', label: t('siteInfo.externalApps') },
  ];

  const info = activeSiteSecurity;
  const mergedPerms = sitePerms !== null ? sitePerms : (info?.permissions ?? []);

  const getDecision = (perm: PermissionType): PermissionDecision => {
    const found = mergedPerms.find((p) => p.permission === perm);
    return found?.decision ?? 'ask';
  };

  const primaryPerms = allPerms.filter(
    (p) => PRIMARY_PERMISSION_TYPES.has(p.type) || getDecision(p.type) !== 'ask'
  );
  const secondaryPerms = allPerms.filter((p) => !primaryPerms.some((pp) => pp.type === p.type));
  const customOverrideCount = mergedPerms.filter((p) => p.decision !== 'ask').length;

  const handlePermission = async (perm: PermissionType, decision: PermissionDecision) => {
    if (isInternal) return;
    try {
      await api.security.setPermission(origin, perm, decision);
      const updated = await api.security.getPermissions(origin).catch(() => null);
      if (updated) {
        setSitePerms(updated);
      } else {
        setSitePerms((prev) => {
          const base = prev ?? info?.permissions ?? [];
          const rest = base.filter((p) => p.permission !== perm);
          return [...rest, { origin, permission: perm, decision, updatedAt: Date.now() }];
        });
      }
      await refreshSiteSecurity();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleResetPermissions = async () => {
    if (isInternal || clearingPerms) return;
    setClearingPerms(true);
    try {
      await api.security.clearPermissions(origin);
      setSitePerms([]);
      await refreshSiteSecurity();
      showToast(t('common.reset'), 'info');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setClearingPerms(false);
    }
  };

  const handleClearSiteCookiesAndData = async () => {
    if (isInternal || clearingSiteData) return;
    if (!api.security.clearSiteData) {
      showToast(t('common.actionFailed'), 'error');
      return;
    }
    setClearingSiteData(true);
    try {
      await api.security.clearSiteData(origin, activeWorkspace?.partition);
      await refreshSiteSecurity();
      showToast(t('siteInfo.siteDataCleared'), 'shield');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setClearingSiteData(false);
    }
  };

  const handleToggleForgetful = async () => {
    if (isInternal || !domain || togglingForgetful) return;
    const targetDomain = matchedForgetfulDomain || domain;
    setTogglingForgetful(true);
    try {
      const res = await toggleForgetfulDomain(targetDomain);
      showToast(
        `${t('siteInfo.forgetfulLabel')}: ${res.domain || targetDomain}`,
        res.enabled ? 'shield' : 'info'
      );
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setTogglingForgetful(false);
    }
  };

  const cert = info?.certificate;
  const certVerified = cert ? cert.isVerified !== false && !cert.certError : info?.isHttps;

  const renderPermRow = (p: { type: PermissionType; label: string }) => {
    const current = getDecision(p.type);
    return (
      <div key={p.type} className="flex items-center justify-between text-[12px] py-1 gap-2">
        <span className="truncate text-chrome-secondary">{p.label}</span>
        <select
          aria-label={p.label}
          value={current}
          onChange={(e) =>
            void handlePermission(p.type, e.target.value as PermissionDecision)
          }
          className={`px-2 py-0.5 rounded-lg bg-chrome-surface border text-[11px] font-medium outline-none shrink-0 focus:border-accent ${
            current === 'allow'
              ? 'border-[var(--aether-success-border)] text-[var(--aether-success-fg)]'
              : current === 'deny'
                ? 'border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)]'
                : 'border-chrome text-chrome'
          }`}
        >
          <option value="ask">{t('siteInfo.ask')}</option>
          <option value="allow">{t('siteInfo.allow')}</option>
          <option value="deny">{t('siteInfo.deny')}</option>
        </select>
      </div>
    );
  };

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={() => setActivePopover('none')}
      ariaLabel={t('omnibox.siteSecurity')}
      anchorRect={anchorRect}
      align="start"
      widthClassName="w-[348px] max-w-[calc(100vw-16px)]"
      closeLabel={t('common.close')}
      icon={
        <div
          className={`w-8 h-8 rounded-xl flex items-center justify-center border ${
            isInternal
              ? 'bg-accent-soft border-accent text-accent'
              : info?.isHttps && certVerified
                ? 'bg-[var(--aether-success-bg)] border-[var(--aether-success-border)] text-[var(--aether-success-fg)]'
                : 'bg-[var(--aether-warning-bg)] border-[var(--aether-warning-border)] text-[var(--aether-warning-fg)]'
          }`}
        >
          {isInternal ? (
            <AetherMonogram size={16} />
          ) : info?.isHttps && certVerified ? (
            <Lock className="w-4 h-4" />
          ) : (
            <AlertTriangle className="w-4 h-4" />
          )}
        </div>
      }
      title={
        isInternal
          ? t('siteInfo.internal')
          : info?.isHttps && certVerified
            ? t('siteInfo.secure')
            : t('siteInfo.insecure')
      }
      subtitle={<span className="font-mono">{displayOrigin}</span>}
      footer={
        !isInternal ? (
          <button
            type="button"
            disabled={clearingSiteData}
            onClick={() => void handleClearSiteCookiesAndData()}
            className="aether-btn-danger w-full py-1.5 text-[11.5px]"
          >
            {clearingSiteData ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin shrink-0" />
            ) : (
              <Trash2 className="w-3.5 h-3.5 shrink-0" />
            )}
            <span className="truncate">{t('history.clearCookies')}</span>
          </button>
        ) : undefined
      }
    >
      <div className="p-3.5 space-y-3">
        {/* Certificate / TLS Summary */}
        {!isInternal && (
          <div className="rounded-xl bg-chrome-bg border border-chrome p-3 text-[11px] space-y-1.5">
            {cert ? (
              <>
                <div
                  className={`flex items-center gap-1.5 font-semibold ${
                    certVerified ? 'text-[var(--aether-success-fg)]' : 'text-[var(--aether-danger-fg)]'
                  }`}
                >
                  {certVerified ? (
                    <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                  ) : (
                    <ShieldAlert className="w-3.5 h-3.5 shrink-0" />
                  )}
                  <span className="truncate">
                    {certVerified
                      ? `${t('siteInfo.certVerified')}${cert.protocol ? ` (${cert.protocol})` : ''}`
                      : cert.certError || t('siteInfo.certWarning')}
                  </span>
                </div>
                {cert.subjectName && (
                  <div className="text-chrome-muted truncate">
                    <span className="text-chrome-secondary font-medium">{t('siteInfo.certSubject')}</span>{' '}
                    {cert.subjectName}
                  </div>
                )}
                {cert.issuerName && (
                  <div className="text-chrome-muted truncate">
                    <span className="text-chrome-secondary font-medium">{t('siteInfo.certIssuer')}</span>{' '}
                    {cert.issuerName}
                  </div>
                )}
                {(cert.validStart > 0 || cert.validExpiry > 0) && (
                  <div className="text-chrome-muted truncate tabular-nums">
                    <span className="text-chrome-secondary font-medium">{t('siteInfo.certValidity')}</span>{' '}
                    {cert.validStart > 0 && cert.validExpiry > 0
                      ? `${formatDate(normalizeCertTimestampMs(cert.validStart), lang)} – ${formatDate(normalizeCertTimestampMs(cert.validExpiry), lang)}`
                      : formatDate(normalizeCertTimestampMs(cert.validExpiry), lang)}
                  </div>
                )}
              </>
            ) : (
              <div className="flex items-center gap-1.5 text-chrome-muted">
                <ShieldAlert className="w-3.5 h-3.5 shrink-0" />
                <span>{t('siteInfo.certUnavailable')}</span>
              </div>
            )}
          </div>
        )}

        {/* Trackers blocked on this page */}
        {!isInternal && (
          <div className="flex items-center justify-between px-3 py-2 rounded-xl bg-chrome-bg border border-chrome text-[12px]">
            <span className="flex items-center gap-2 text-chrome-secondary">
              <Shield className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />
              {t('siteInfo.blockedOnPage')}
            </span>
            <span className="font-bold text-chrome tabular-nums">
              {formatNumber(info?.blockedOnPage ?? activeTab.blockedCount ?? 0, lang)}
            </span>
          </div>
        )}

        {/* Per-Domain Forgetful Browsing (Auto-Burn on Leave) */}
        {!isInternal && domain && (
          <div
            className="rounded-xl bg-chrome-bg border border-chrome p-3 space-y-1"
            title={t('siteInfo.forgetfulDesc')}
          >
            <div className="flex items-center justify-between gap-2">
              <span className="flex items-center gap-1.5 text-[12px] font-semibold text-chrome min-w-0">
                <Flame
                  className={`w-3.5 h-3.5 shrink-0 ${
                    isForgetful ? 'text-[var(--aether-warning-fg)]' : 'text-chrome-muted'
                  }`}
                />
                <span className="truncate">{t('siteInfo.forgetfulLabel')}</span>
              </span>
              <ToggleSwitch
                size="sm"
                checked={isForgetful}
                disabled={togglingForgetful}
                ariaLabel={t('siteInfo.forgetfulLabel')}
                onChange={() => void handleToggleForgetful()}
              />
            </div>
            <p className="text-[11px] text-chrome-muted leading-snug">
              {t('siteInfo.forgetfulDesc')}
            </p>
          </div>
        )}

        {/* Persistent Per-Site Permissions */}
        {!isInternal && (
          <div className="rounded-xl bg-chrome-bg border border-chrome overflow-hidden">
            <div className="flex items-center justify-between px-3 py-2 border-b border-chrome">
              <div className="flex items-center gap-1.5 min-w-0">
                <span className="aether-section-label">{t('siteInfo.permissions')}</span>
                {customOverrideCount > 0 && (
                  <span className="aether-badge bg-accent-soft text-accent">
                    {t('siteInfo.customCount', { count: customOverrideCount })}
                  </span>
                )}
              </div>
              <button
                type="button"
                disabled={clearingPerms}
                onClick={() => void handleResetPermissions()}
                className="flex items-center gap-1 text-[11px] font-medium text-chrome-muted hover:text-[var(--aether-danger-fg)] disabled:opacity-50 transition-colors"
              >
                <Trash2 className="w-3 h-3" /> {t('common.reset')}
              </button>
            </div>
            <div className="px-3 py-1.5 divide-y divide-[var(--aether-border)]">
              {primaryPerms.map(renderPermRow)}
            </div>
            {secondaryPerms.length > 0 && (
              <div className="border-t border-chrome">
                <button
                  type="button"
                  aria-expanded={showMorePerms}
                  onClick={() => setShowMorePerms((v) => !v)}
                  className="w-full flex items-center justify-between px-3 py-2 text-[11px] font-medium text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-colors"
                >
                  <span>
                    {t('siteInfo.morePermissions')} ({secondaryPerms.length})
                  </span>
                  {showMorePerms ? (
                    <ChevronDown className="w-3.5 h-3.5" />
                  ) : (
                    <ChevronRight className="w-3.5 h-3.5" />
                  )}
                </button>
                {showMorePerms && (
                  <div className="px-3 pb-2 pt-1 border-t border-chrome divide-y divide-[var(--aether-border)] bg-chrome-surface/40">
                    {secondaryPerms.map(renderPermRow)}
                  </div>
                )}
              </div>
            )}
          </div>
        )}
      </div>
    </AnchoredPopover>
  );
};
