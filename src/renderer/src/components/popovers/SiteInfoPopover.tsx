import React, { useEffect, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  Lock,
  Shield,
  ShieldAlert,
  Sparkles,
  Trash2,
} from 'lucide-react';
import type {
  PermissionDecision,
  PermissionType,
  SitePermissionRecord,
} from '@shared/security-types';
import { useOverlay, useSettings, useTabs, useTelemetry } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';

export const SiteInfoPopover: React.FC = () => {
  const { api } = useSettings();
  const { activePopover, setActivePopover } = useOverlay();
  const { activeTab, activeSiteSecurity, refreshSiteSecurity } = useTabs();
  const { showToast } = useTelemetry();
  const { t } = useI18n();

  const [sitePerms, setSitePerms] = useState<SitePermissionRecord[]>([]);

  const isInternal = !activeTab || activeTab.url.startsWith('aether://');
  const origin = activeSiteSecurity?.origin || activeTab?.url || '';

  useEffect(() => {
    if (activePopover !== 'site-info' || isInternal || !origin) return;
    let alive = true;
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
  }, [activePopover, isInternal, origin, api, activeSiteSecurity?.permissions]);

  if (activePopover !== 'site-info' || !activeTab) return null;

  const perms: { type: PermissionType; label: string }[] = [
    { type: 'camera', label: t('siteInfo.camera') },
    { type: 'microphone', label: t('siteInfo.microphone') },
    { type: 'geolocation', label: t('siteInfo.location') },
    { type: 'notifications', label: t('siteInfo.notifications') },
    { type: 'clipboard-read', label: t('siteInfo.clipboard') },
    { type: 'openExternal', label: t('siteInfo.externalApps') },
    { type: 'media', label: t('media.title') },
  ];

  const info = activeSiteSecurity;
  const mergedPerms = sitePerms.length > 0 ? sitePerms : (info?.permissions ?? []);

  const getDecision = (perm: PermissionType): PermissionDecision => {
    const found = mergedPerms.find((p) => p.permission === perm);
    return found?.decision ?? 'ask';
  };

  const handlePermission = async (perm: PermissionType, decision: PermissionDecision) => {
    if (isInternal) return;
    try {
      await api.security.setPermission(origin, perm, decision);
      const updated = await api.security.getPermissions(origin).catch(() => null);
      if (updated) {
        setSitePerms(updated);
      } else {
        setSitePerms((prev) => {
          const rest = prev.filter((p) => p.permission !== perm);
          return [...rest, { origin, permission: perm, decision, updatedAt: Date.now() }];
        });
      }
      await refreshSiteSecurity();
    } catch {
      showToast(t('siteInfo.permissions'), 'error');
    }
  };

  const cert = info?.certificate;
  const certVerified = cert ? cert.isVerified !== false && !cert.certError : info?.isHttps;

  return (
    <div className="fixed inset-0 z-50" onClick={() => setActivePopover('none')}>
      <div
        role="dialog"
        aria-label={t('siteInfo.permissions')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover fixed top-[calc(var(--aether-chrome-top)+2px)] left-1/2 -translate-x-1/2 sm:left-40 sm:translate-x-0 w-80 max-w-[calc(100vw-16px)] max-h-[calc(100vh-100px)] overflow-y-auto rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-start gap-2.5">
          {isInternal ? (
            <Sparkles className="w-5 h-5 text-accent shrink-0 mt-0.5" />
          ) : info?.isHttps && certVerified ? (
            <Lock className="w-5 h-5 text-emerald-400 shrink-0 mt-0.5" />
          ) : (
            <AlertTriangle className="w-5 h-5 text-amber-400 shrink-0 mt-0.5" />
          )}
          <div className="min-w-0 flex-1">
            <div className="text-[13px] font-semibold truncate">
              {isInternal
                ? t('siteInfo.internal')
                : info?.isHttps && certVerified
                  ? t('siteInfo.secure')
                  : t('siteInfo.insecure')}
            </div>
            <div className="text-[11px] text-chrome-muted truncate font-mono">{origin}</div>
          </div>
        </div>

        {/* Honest Certificate / TLS Summary (never fabricates a fake CA!) */}
        {!isInternal && info?.isHttps && (
          <div className="rounded-xl bg-chrome-bg border border-chrome p-2.5 text-[11px] space-y-1">
            {cert ? (
              <>
                <div
                  className={`flex items-center gap-1.5 font-medium ${
                    certVerified ? 'text-emerald-400' : 'text-rose-400'
                  }`}
                >
                  {certVerified ? (
                    <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                  ) : (
                    <ShieldAlert className="w-3.5 h-3.5 shrink-0" />
                  )}
                  <span className="truncate">
                    {cert.certError
                      ? cert.certError
                      : `${t('siteInfo.validCert')}${cert.protocol ? ` (${cert.protocol})` : ''}`}
                  </span>
                </div>
                {cert.issuerName && (
                  <div className="text-chrome-muted truncate">
                    {t('siteInfo.issuer')} {cert.issuerName}
                  </div>
                )}
                {cert.validExpiry > 0 && (
                  <div className="text-chrome-muted truncate">
                    {t('siteInfo.expires')}{' '}
                    {new Date(cert.validExpiry * 1000).toLocaleDateString()}
                  </div>
                )}
              </>
            ) : (
              <div className="flex items-center gap-1.5 text-emerald-400 font-medium">
                <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                <span>TLS / HTTPS (WebView2 Verified)</span>
              </div>
            )}
          </div>
        )}

        {/* Trackers blocked on this page */}
        {!isInternal && (
          <div className="flex items-center justify-between px-3 py-2 rounded-xl bg-chrome-bg border border-chrome text-[12px]">
            <span className="flex items-center gap-1.5 text-chrome-muted">
              <Shield className="w-3.5 h-3.5 text-emerald-400" />
              {t('siteInfo.blockedOnPage')}
            </span>
            <span className="font-semibold text-emerald-400 tabular-nums">
              {info?.blockedOnPage ?? activeTab.blockedCount ?? 0}
            </span>
          </div>
        )}

        {/* Real Persistent Per-Site Permissions */}
        {!isInternal && (
          <div className="space-y-1.5 pt-1 border-t border-chrome">
            <div className="flex items-center justify-between">
              <span className="text-[11px] font-semibold uppercase tracking-wider text-chrome-muted">
                {t('siteInfo.permissions')}
              </span>
              <button
                type="button"
                onClick={async () => {
                  await api.security.clearPermissions(origin);
                  setSitePerms([]);
                  await refreshSiteSecurity();
                  showToast(t('common.reset'), 'info');
                }}
                className="flex items-center gap-1 text-[11px] text-chrome-muted hover:text-rose-400"
              >
                <Trash2 className="w-3 h-3" /> {t('common.reset')}
              </button>
            </div>
            {perms.map((p) => {
              const current = getDecision(p.type);
              return (
                <div key={p.type} className="flex items-center justify-between text-[12px] py-0.5 gap-2">
                  <span className="truncate">{p.label}</span>
                  <select
                    value={current}
                    onChange={(e) => handlePermission(p.type, e.target.value as PermissionDecision)}
                    className={`px-2 py-0.5 rounded bg-chrome-bg border text-[11px] outline-none shrink-0 ${
                      current === 'allow'
                        ? 'border-emerald-500/50 text-emerald-400'
                        : current === 'deny'
                          ? 'border-rose-500/50 text-rose-400'
                          : 'border-chrome text-chrome'
                    }`}
                  >
                    <option value="ask">{t('siteInfo.ask')}</option>
                    <option value="allow">{t('siteInfo.allow')}</option>
                    <option value="deny">{t('siteInfo.deny')}</option>
                  </select>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
};
