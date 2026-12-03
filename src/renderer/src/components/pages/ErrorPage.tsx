import React, { useMemo, useState } from 'react';
import {
  AlertTriangle,
  ArrowLeft,
  ChevronDown,
  ChevronUp,
  Globe,
  Home,
  RotateCw,
  ShieldAlert,
  ShieldOff,
  WifiOff,
} from 'lucide-react';
import { INTERNAL_NEW_TAB_URL } from '@shared/constants';
import { useSettings, useTabsCore } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';

export type ErrorKind = 'offline' | 'dns' | 'cert' | 'blocked' | 'generic';

export interface ParsedErrorParams {
  targetUrl: string;
  kind: ErrorKind;
  code: string;
}

export function parseErrorPageUrl(rawUrl: string): ParsedErrorParams {
  const queryIdx = rawUrl.indexOf('?');
  if (queryIdx === -1) {
    return { targetUrl: '', kind: 'generic', code: '' };
  }
  const params = new URLSearchParams(rawUrl.slice(queryIdx + 1).split('#')[0]);
  const rawKind = (params.get('kind') ?? 'generic').trim().toLowerCase();
  const kind: ErrorKind =
    rawKind === 'offline' ||
    rawKind === 'dns' ||
    rawKind === 'cert' ||
    rawKind === 'blocked' ||
    rawKind === 'generic'
      ? rawKind
      : 'generic';
  const targetUrl = params.get('url') ?? '';
  const code = params.get('code') ?? '';
  return { targetUrl, kind, code };
}

function isRetryableTargetUrl(url: string): boolean {
  const trimmed = url.trim();
  if (!trimmed) return false;
  return !trimmed.toLowerCase().startsWith('aether://error');
}

export const ErrorPage: React.FC<{ url?: string }> = ({ url }) => {
  const { api, settings } = useSettings();
  const { activeTab, activeTabId } = useTabsCore();
  const { t } = useI18n();
  const [detailsOpen, setDetailsOpen] = useState(false);

  const effectiveUrl = url ?? activeTab?.url ?? 'aether://error';
  const { targetUrl, kind, code } = useMemo(
    () => parseErrorPageUrl(effectiveUrl),
    [effectiveUrl]
  );

  const meta = useMemo(() => {
    switch (kind) {
      case 'offline':
        return {
          title: t('error.offlineTitle'),
          desc: t('error.offlineDesc'),
          toneClass: 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] border-amber-500/35',
          icon: <WifiOff className="w-7 h-7" />,
        };
      case 'dns':
        return {
          title: t('error.dnsTitle'),
          desc: t('error.dnsDesc'),
          toneClass: 'bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)] border-indigo-500/35',
          icon: <Globe className="w-7 h-7" />,
        };
      case 'cert':
        return {
          title: t('error.certTitle'),
          desc: t('error.certDesc'),
          toneClass: 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] border-rose-500/40',
          icon: <ShieldAlert className="w-7 h-7" />,
        };
      case 'blocked':
        return {
          title: t('error.blockedTitle'),
          desc: t('error.blockedDesc'),
          toneClass: 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] border-rose-500/40',
          icon: <ShieldOff className="w-7 h-7" />,
        };
      default:
        return {
          title: t('error.genericTitle'),
          desc: t('error.genericDesc'),
          toneClass: 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] border-amber-500/35',
          icon: <AlertTriangle className="w-7 h-7" />,
        };
    }
  }, [kind, t]);

  const handleRetry = () => {
    if (!activeTabId) return;
    if (isRetryableTargetUrl(targetUrl)) {
      void api.tabs.navigate(activeTabId, targetUrl);
    } else {
      void api.tabs.reload(activeTabId, true);
    }
  };

  const handleGoBack = () => {
    if (!activeTabId || !activeTab?.canGoBack) return;
    void api.tabs.goBack(activeTabId);
  };

  const handleGoHome = () => {
    const home = settings.homepageUrl || INTERNAL_NEW_TAB_URL;
    if (activeTabId) {
      void api.tabs.navigate(activeTabId, home);
    } else {
      void api.tabs.create({ url: home, activate: true });
    }
  };

  const displayCode = code || kind.toUpperCase();

  return (
    <div
      data-error-kind={kind}
      className="h-full w-full overflow-y-auto bg-chrome-bg text-chrome flex items-center justify-center p-6"
    >
      <div className="w-full max-w-xl rounded-2xl bg-chrome-surface border border-chrome p-7 sm:p-8 shadow-sm space-y-6">
        <div className="flex items-start gap-4">
          <div
            className={`w-14 h-14 rounded-2xl border flex items-center justify-center shrink-0 ${meta.toneClass}`}
          >
            {meta.icon}
          </div>
          <div className="min-w-0 flex-1 space-y-1.5">
            <h1 className="text-xl sm:text-2xl font-bold tracking-tight text-chrome">
              {meta.title}
            </h1>
            <p className="text-[13px] leading-relaxed text-chrome-muted">{meta.desc}</p>
            {targetUrl && (
              <p className="text-[12px] font-mono text-chrome-muted break-all pt-1">
                {targetUrl}
              </p>
            )}
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-2.5 pt-1">
          <button
            type="button"
            onClick={handleRetry}
            disabled={!activeTabId}
            className="inline-flex items-center gap-2 px-4 py-2 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[13px] font-semibold hover:opacity-90 disabled:opacity-50"
          >
            <RotateCw className="w-4 h-4" />
            <span>{t('error.retry')}</span>
          </button>

          <button
            type="button"
            onClick={handleGoBack}
            disabled={!activeTabId || !activeTab?.canGoBack}
            className="inline-flex items-center gap-2 px-4 py-2 rounded-xl bg-chrome-bg border border-chrome hover:bg-chrome-hover text-chrome text-[13px] font-medium disabled:opacity-45 disabled:cursor-not-allowed"
          >
            <ArrowLeft className="w-4 h-4" />
            <span>{t('error.goBack')}</span>
          </button>

          <button
            type="button"
            onClick={handleGoHome}
            className="inline-flex items-center gap-2 px-4 py-2 rounded-xl bg-chrome-bg border border-chrome hover:bg-chrome-hover text-chrome text-[13px] font-medium"
          >
            <Home className="w-4 h-4" />
            <span>{t('error.goHome')}</span>
          </button>
        </div>

        <div className="border-t border-chrome pt-4">
          <button
            type="button"
            aria-expanded={detailsOpen}
            onClick={() => setDetailsOpen((prev) => !prev)}
            className="inline-flex items-center gap-1.5 text-[12px] font-medium text-chrome-muted hover:text-chrome"
          >
            {detailsOpen ? (
              <ChevronUp className="w-3.5 h-3.5" />
            ) : (
              <ChevronDown className="w-3.5 h-3.5" />
            )}
            <span>{t('error.technicalDetails')}</span>
          </button>

          {detailsOpen && (
            <div className="mt-3 rounded-xl bg-chrome-bg border border-chrome p-3.5 space-y-2 text-[12px]">
              <div className="flex items-center justify-between gap-2">
                <span className="text-chrome-muted font-medium">{t('error.errorCode')}</span>
                <code className="font-mono text-chrome px-2 py-0.5 rounded bg-chrome-surface border border-chrome">
                  {displayCode}
                </code>
              </div>
              {targetUrl && (
                <div className="space-y-1">
                  <span className="text-chrome-muted font-medium block">URL</span>
                  <code className="block font-mono text-[11px] text-chrome break-all bg-chrome-surface border border-chrome rounded p-2">
                    {targetUrl}
                  </code>
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
};

ErrorPage.displayName = 'ErrorPage';
