import React from 'react';
import { AlertTriangle, CheckCircle2, Lock, Shield, Sparkles, Trash2 } from 'lucide-react';
import type { PermissionDecision, PermissionType } from '@shared/security-types';
import { useBrowser } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';

export const SiteInfoPopover: React.FC = () => {
  const { api, activePopover, setActivePopover, activeTab, activeSiteSecurity, refreshSiteSecurity } =
    useBrowser();
  const { t } = useI18n();

  if (activePopover !== 'site-info' || !activeTab) return null;

  const perms: { type: PermissionType; label: string }[] = [
    { type: 'camera', label: t('siteInfo.camera') },
    { type: 'microphone', label: t('siteInfo.microphone') },
    { type: 'geolocation', label: t('siteInfo.location') },
    { type: 'notifications', label: t('siteInfo.notifications') },
    { type: 'clipboard-read', label: t('siteInfo.clipboard') },
  ];

  const info = activeSiteSecurity;
  const isInternal = activeTab.url.startsWith('aether://');
  const origin = info?.origin || activeTab.url;

  const getDecision = (perm: PermissionType): PermissionDecision => {
    const found = info?.permissions.find((p) => p.permission === perm);
    return found?.decision ?? 'ask';
  };

  const handlePermission = async (perm: PermissionType, decision: PermissionDecision) => {
    if (isInternal) return;
    await api.security.setPermission(origin, perm, decision);
    await refreshSiteSecurity();
  };

  return (
    <div className="fixed inset-0 z-50" onClick={() => setActivePopover('none')}>
      <div
        className="surface-popover fixed top-[84px] left-1/2 -translate-x-1/2 sm:left-40 sm:translate-x-0 w-80 rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-start gap-2.5">
          {isInternal ? (
            <Sparkles className="w-5 h-5 text-accent shrink-0 mt-0.5" />
          ) : info?.isHttps ? (
            <Lock className="w-5 h-5 text-emerald-400 shrink-0 mt-0.5" />
          ) : (
            <AlertTriangle className="w-5 h-5 text-amber-400 shrink-0 mt-0.5" />
          )}
          <div className="min-w-0 flex-1">
            <div className="text-[13px] font-semibold truncate">
              {isInternal
                ? t('siteInfo.internal')
                : info?.isHttps
                  ? t('siteInfo.secure')
                  : t('siteInfo.insecure')}
            </div>
            <div className="text-[11px] text-chrome-muted truncate">{origin}</div>
          </div>
        </div>

        {/* Certificate / TLS summary */}
        {info?.certificate && (
          <div className="rounded-xl bg-chrome-bg border border-chrome p-2.5 text-[11px] space-y-1">
            <div className="flex items-center gap-1.5 text-emerald-400 font-medium">
              <CheckCircle2 className="w-3.5 h-3.5" />
              {t('siteInfo.validCert')} {info.certificate.protocol ? `(${info.certificate.protocol})` : ''}
            </div>
            <div className="text-chrome-muted truncate">{t('siteInfo.issuer')} {info.certificate.issuerName}</div>
            <div className="text-chrome-muted truncate">
              {t('siteInfo.expires')} {new Date(info.certificate.validExpiry * 1000).toLocaleDateString()}
            </div>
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

        {/* Per-site permissions */}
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
                  await refreshSiteSecurity();
                }}
                className="flex items-center gap-1 text-[11px] text-chrome-muted hover:text-rose-400"
              >
                <Trash2 className="w-3 h-3" /> {t('common.reset')}
              </button>
            </div>
            {perms.map((p) => {
              const current = getDecision(p.type);
              return (
                <div key={p.type} className="flex items-center justify-between text-[12px] py-0.5">
                  <span>{p.label}</span>
                  <select
                    value={current}
                    onChange={(e) => handlePermission(p.type, e.target.value as PermissionDecision)}
                    className="px-2 py-0.5 rounded bg-chrome-bg border border-chrome text-[11px] outline-none"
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
