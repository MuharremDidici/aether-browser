import React, { useEffect, useRef, useState } from 'react';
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
  useActiveTab,
  useApi,
  usePermissionPrompt,
  usePopoverState,
  useSettingsCore,
  useSiteSecurity,
  useToast,
  useWorkspaceSummary,
} from '../../store/useBrowserStore';
import { useLatestRef } from '../../hooks/useLatestRef';
import { useI18n } from '../../i18n';
import { formatDate, formatNumber, getHostname, isInternalUrl } from '../../utils/format';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { matchForgetfulDomain } from '../../utils/translate';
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
  const { activePopover, setActivePopover } = usePopoverState();
  const { activeTab } = useActiveTab();
  const { activeWorkspace } = useWorkspaceSummary();
  const { activeSiteSecurity, refreshSiteSecurity } = useSiteSecurity();
  const { toggleForgetfulDomain } = usePermissionPrompt();
  const { showToast } = useToast();
  const { t, lang } = useI18n();

  const [sitePerms, setSitePerms] = useState<SitePermissionRecord[] | null>(null);
  const [showMorePerms, setShowMorePerms] = useState(false);
  const [togglingForgetful, setTogglingForgetful] = useState(false);
  const [clearingSiteData, setClearingSiteData] = useState(false);
  const [confirmClearSiteData, setConfirmClearSiteData] = useState(false);
  const [clearingPerms, setClearingPerms] = useState(false);

  const isOpen = activePopover === 'site-info' && Boolean(activeTab);
  const anchorRect = usePopoverAnchorRect(isOpen, [
    popoverTriggerSelector('site-info'),
    ariaLabelButtonSelector(t('omnibox.siteSecurity')),
    '.aether-omnibox',
  ]);

  const isInternal = !activeTab || isInternalUrl(activeTab.url);
  const origin = activeSiteSecurity?.origin || activeTab?.url || '';
  const mountedRef = useRef(true);
  const originRef = useLatestRef(origin);
  const permSeqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);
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
  const matchedForgetfulDomain = isInternal
    ? null
    : matchForgetfulDomain(origin || activeTab?.url || '', settings.shield.forgetfulDomains);
  const isForgetful = Boolean(domain && matchedForgetfulDomain);

  useEffect(() => {
    if (!isOpen) {
      setShowMorePerms(false);
      setSitePerms(null);
      setConfirmClearSiteData(false);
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
      .catch((err) => {
        logIgnoredError('SiteInfoPopover.getPermissions', err);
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
    const reqOrigin = origin;
    const seq = ++permSeqRef.current;
    try {
      await api.security.setPermission(reqOrigin, perm, decision);
      const updated = await api.security.getPermissions(reqOrigin).catch((err) => {
        logIgnoredError('SiteInfoPopover.refreshPermissions', err);
        return null;
      });
      if (!mountedRef.current || originRef.current !== reqOrigin || permSeqRef.current !== seq) {
        return;
      }
      if (updated) {
        setSitePerms(updated);
      } else {
        setSitePerms((prev) => {
          const base = prev ?? info?.permissions ?? [];
          const rest = base.filter((p) => p.permission !== perm);
          return [...rest, { origin: reqOrigin, permission: perm, decision, updatedAt: Date.now() }];
        });
      }
      await refreshSiteSecurity();
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleResetPermissions = async () => {
    if (isInternal || clearingPerms) return;
    const reqOrigin = origin;
    const seq = ++permSeqRef.current;
    setClearingPerms(true);
    try {
      await api.security.clearPermissions(reqOrigin);
      if (!mountedRef.current || originRef.current !== reqOrigin) return;
      if (permSeqRef.current === seq) setSitePerms([]);
      await refreshSiteSecurity();
      if (mountedRef.current) showToast(t('common.reset'), 'info');
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      if (mountedRef.current) setClearingPerms(false);
    }
  };

  const handleClearSiteCookiesAndData = async () => {
    if (isInternal || clearingSiteData) return;
    if (!api.security.clearSiteData) {
      showToast(t('common.actionFailed'), 'error');
      return;
    }
    const reqOrigin = origin;
    setClearingSiteData(true);
    setConfirmClearSiteData(false);
    try {
      await api.security.clearSiteData(reqOrigin, activeWorkspace?.partition);
      await refreshSiteSecurity();
      if (mountedRef.current) showToast(t('siteInfo.siteDataCleared'), 'shield');
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      if (mountedRef.current) setClearingSiteData(false);
    }
  };

  const handleToggleForgetful = async () => {
    if (isInternal || !domain || togglingForgetful) return;
    const targetDomain = matchedForgetfulDomain || domain;
    setTogglingForgetful(true);
    try {
      const res = await toggleForgetfulDomain(targetDomain);
      if (mountedRef.current) {
        showToast(
          `${t('siteInfo.forgetfulLabel')}: ${res.domain || targetDomain}`,
          res.enabled ? 'shield' : 'info'
        );
      }
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      if (mountedRef.current) setTogglingForgetful(false);
    }
  };

  const cert = info?.certificate;
  const certVerified = cert ? cert.isVerified !== false && !cert.certError : info?.isHttps;

  const renderPermRow = (p: { type: PermissionType; label: string }) => {
    const current = getDecision(p.type);
    return (
      <div key={p.type} className="flex items-center justify-between text-caption py-1 gap-2">
        <span className="truncate text-chrome-secondary">{p.label}</span>
        <select
          aria-label={p.label}
          value={current}
          onChange={(e) =>
            void handlePermission(p.type, e.target.value as PermissionDecision)
          }
          className={`px-2 py-0.5 rounded-ae-md bg-[var(--aether-tonal-surface)] border text-micro font-medium focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 shrink-0 focus:border-accent ${
            current === 'allow'
              ? 'border-[color-mix(in_srgb,var(--aether-tonal-teal)_50%,transparent)] text-[var(--aether-tonal-teal)]'
              : current === 'deny'
                ? 'border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)]'
                : 'border-[var(--aether-border)] text-chrome'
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
      size="md"
      closeLabel={t('common.close')}
      icon={
        <div
          className={`w-7 h-7 rounded-ae-md flex items-center justify-center ${
            isInternal
              ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
              : info?.isHttps && certVerified
                ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                : 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)]'
          }`}
        >
          {isInternal ? (
            <AetherMonogram size={14} />
          ) : info?.isHttps && certVerified ? (
            <Lock className="w-3.5 h-3.5" />
          ) : (
            <AlertTriangle className="w-3.5 h-3.5" />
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
          confirmClearSiteData ? (
            <div className="w-full space-y-2">
              <p className="text-micro font-medium text-[var(--aether-danger-fg)] text-center">
                {t('siteInfo.clearSiteDataConfirm', { site: domain || displayOrigin })}
              </p>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  disabled={clearingSiteData}
                  onClick={() => void handleClearSiteCookiesAndData()}
                  className="aether-btn-danger flex-1 py-1.5 text-micro"
                >
                  {clearingSiteData ? (
                    <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none shrink-0" />
                  ) : (
                    <Trash2 className="w-3.5 h-3.5 shrink-0" />
                  )}
                  <span className="truncate">{t('common.delete')}</span>
                </button>
                <button
                  type="button"
                  disabled={clearingSiteData}
                  onClick={() => setConfirmClearSiteData(false)}
                  className="aether-btn-secondary flex-1 py-1.5 text-micro"
                >
                  {t('common.cancel')}
                </button>
              </div>
            </div>
          ) : (
            <button
              type="button"
              disabled={clearingSiteData}
              onClick={() => setConfirmClearSiteData(true)}
              className="aether-btn-danger w-full py-1.5 text-micro"
            >
              {clearingSiteData ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none shrink-0" />
              ) : (
                <Trash2 className="w-3.5 h-3.5 shrink-0" />
              )}
              <span className="truncate">{t('history.clearCookies')}</span>
            </button>
          )
        ) : undefined
      }
    >
      <div className="p-3.5 space-y-2.5">
        {/* Certificate / TLS Summary */}
        {!isInternal && (
          <div className="rounded-ae-lg bg-tonal-tile shadow-ae-rest p-3 text-micro space-y-1.5">
            {cert ? (
              <>
                <div
                  className={`flex items-center gap-1.5 font-semibold ${
                    certVerified ? 'text-[var(--aether-tonal-teal)]' : 'text-[var(--aether-danger-fg)]'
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
                  <div className="text-chrome-muted truncate font-mono tabular-nums">
                    <span className="text-chrome-secondary font-sans font-medium">{t('siteInfo.certValidity')}</span>{' '}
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
          <div className="flex items-center justify-between px-3 py-2.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-caption">
            <span className="flex items-center gap-2 text-chrome-secondary">
              <Shield className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
              {t('siteInfo.blockedOnPage')}
            </span>
            <span className="font-mono font-bold text-[var(--aether-tonal-teal)] tabular-nums">
              {formatNumber(info?.blockedOnPage ?? activeTab.blockedCount ?? 0, lang)}
            </span>
          </div>
        )}

        {/* Per-Domain Forgetful Browsing (Auto-Burn on Leave) */}
        {!isInternal && domain && (
          <div
            className="rounded-ae-lg bg-tonal-tile shadow-ae-rest p-3 space-y-1"
            title={t('siteInfo.forgetfulDesc')}
          >
            <div className="flex items-center justify-between gap-2">
              <span className="flex items-center gap-1.5 text-caption font-semibold text-chrome min-w-0">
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
            <p className="text-micro text-chrome-muted leading-snug">
              {t('siteInfo.forgetfulDesc')}
            </p>
          </div>
        )}

        {/* Persistent Per-Site Permissions */}
        {!isInternal && (
          <div className="rounded-ae-lg bg-tonal-tile shadow-ae-rest overflow-hidden">
            <div className="flex items-center justify-between px-3 py-2 border-b border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)]">
              <div className="flex items-center gap-1.5 min-w-0">
                <span className="aether-section-label">{t('siteInfo.permissions')}</span>
                {customOverrideCount > 0 && (
                  <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono tabular-nums">
                    {t('siteInfo.customCount', { count: customOverrideCount })}
                  </span>
                )}
              </div>
              <button
                type="button"
                disabled={clearingPerms}
                onClick={() => void handleResetPermissions()}
                className="flex items-center gap-1 text-micro font-medium text-chrome-muted hover:text-[var(--aether-danger-fg)] disabled:opacity-50 transition-colors"
              >
                <Trash2 className="w-3 h-3" /> {t('common.reset')}
              </button>
            </div>
            <div className="px-3 py-1.5 divide-y divide-[color-mix(in_srgb,var(--aether-border)_60%,transparent)]">
              {primaryPerms.map(renderPermRow)}
            </div>
            {secondaryPerms.length > 0 && (
              <div className="border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)]">
                <button
                  type="button"
                  aria-expanded={showMorePerms}
                  onClick={() => setShowMorePerms((v) => !v)}
                  className="w-full flex items-center justify-between px-3 py-2 text-micro font-medium text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors"
                >
                  <span>
                    {t('siteInfo.morePermissions')} ({secondaryPerms.length})
                  </span>
                  {showMorePerms ? (
                    <ChevronDown className="w-3.5 h-3.5" />
                  ) : (
                    <ChevronRight className="w-3.5 h-3.5 rtl:rotate-180" />
                  )}
                </button>
                {showMorePerms && (
                  <div className="px-3 pb-2 pt-1 border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)] divide-y divide-[color-mix(in_srgb,var(--aether-border)_60%,transparent)] bg-[color-mix(in_srgb,var(--aether-tonal-surface)_35%,transparent)]">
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
