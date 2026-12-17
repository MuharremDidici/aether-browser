import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Activity,
  AlertTriangle,
  ArrowLeft,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Copy,
  Globe,
  Home,
  Loader2,
  Lock,
  RefreshCw,
  RotateCw,
  Shield,
  ShieldAlert,
  ShieldOff,
  WifiOff,
} from 'lucide-react';
import { INTERNAL_NEW_TAB_URL } from '@shared/constants';
import { useApi, useSettingsCore, useTabsCore, useToast, useTunnel } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { isSafeNavigationUrl } from '../../utils/format';
import { ModalShell } from '../ModalShell';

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
  if (!isSafeNavigationUrl(trimmed)) return false;
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === 'http:' || parsed.protocol === 'https:';
  } catch {
    return false;
  }
}

export const ErrorPage: React.FC<{ url?: string; tabId?: string | null }> = ({ url, tabId }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { tabs, activeTab, activeTabId, openInternalPage } = useTabsCore();
  const resolvedTabId = tabId ?? activeTabId;
  const resolvedTab = useMemo(
    () => (tabId ? (tabs.find((item) => item.id === tabId) ?? activeTab) : activeTab),
    [tabId, tabs, activeTab]
  );
  const {
    tunnelStatus,
    tunnelTesting,
    lastTestResult,
    setTunnelMode,
    newTorCircuit,
    testTunnelConnection,
  } = useTunnel();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [detailsOpen, setDetailsOpen] = useState(false);
  const [copiedDiag, setCopiedDiag] = useState(false);
  const [torBusy, setTorBusy] = useState(false);
  const [confirmCertBypass, setConfirmCertBypass] = useState(false);
  const copyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  const effectiveUrl = url ?? resolvedTab?.url ?? 'aether://error';
  const { targetUrl, kind, code } = useMemo(
    () => parseErrorPageUrl(effectiveUrl),
    [effectiveUrl]
  );

  const certHost = useMemo(() => {
    if (!isRetryableTargetUrl(targetUrl)) return '';
    try {
      return new URL(targetUrl).hostname;
    } catch {
      return '';
    }
  }, [targetUrl]);

  useEffect(() => {
    setConfirmCertBypass(false);
  }, [targetUrl, kind]);

  const meta = useMemo(() => {
    switch (kind) {
      case 'offline':
        return {
          title: t('error.offlineTitle'),
          desc: t('error.offlineDesc'),
          toneClass:
            'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] border-[var(--aether-warning-border)]',
          icon: <WifiOff className="w-7 h-7" />,
        };
      case 'dns':
        return {
          title: t('error.dnsTitle'),
          desc: t('error.dnsDesc'),
          toneClass:
            'bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)] border-accent/40',
          icon: <Globe className="w-7 h-7" />,
        };
      case 'cert':
        return {
          title: t('error.certTitle'),
          desc: t('error.certDesc'),
          toneClass:
            'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] border-[var(--aether-danger-border)]',
          icon: <ShieldAlert className="w-7 h-7" />,
        };
      case 'blocked':
        return {
          title: t('error.blockedTitle'),
          desc: t('error.blockedDesc'),
          toneClass:
            'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] border-[var(--aether-danger-border)]',
          icon: <ShieldOff className="w-7 h-7" />,
        };
      default:
        return {
          title: t('error.genericTitle'),
          desc: t('error.genericDesc'),
          toneClass:
            'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] border-[var(--aether-warning-border)]',
          icon: <AlertTriangle className="w-7 h-7" />,
        };
    }
  }, [kind, t]);

  const canRetry = Boolean(resolvedTabId && isRetryableTargetUrl(targetUrl));

  const handleRetry = async () => {
    if (!resolvedTabId || !isRetryableTargetUrl(targetUrl)) return;
    try {
      await api.tabs.navigate(resolvedTabId, targetUrl);
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleGoBack = async () => {
    if (!resolvedTabId || !resolvedTab?.canGoBack) return;
    try {
      await api.tabs.goBack(resolvedTabId);
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleGoHome = async () => {
    const rawHome = settings.homepageUrl?.trim() ?? '';
    const home = rawHome && isSafeNavigationUrl(rawHome) ? rawHome : INTERNAL_NEW_TAB_URL;
    try {
      if (resolvedTabId) {
        await api.tabs.navigate(resolvedTabId, home);
      } else {
        await api.tabs.create({ url: home, activate: true });
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleOpenPrivacySettings = async () => {
    try {
      await openInternalPage('settings?section=privacy');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleProceedUnsafe = async () => {
    if (!resolvedTabId || !isRetryableTargetUrl(targetUrl)) return;
    try {
      const res = await api.security.allowCertBypass?.(targetUrl);
      if (res?.ok) {
        await api.tabs.navigate(resolvedTabId, targetUrl);
      } else {
        showToast(t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleTorAction = async () => {
    if (torBusy) return;
    setTorBusy(true);
    try {
      if (tunnelStatus.state === 'error') {
        await setTunnelMode('tor');
      } else {
        await newTorCircuit();
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setTorBusy(false);
    }
  };

  const displayCode = code || kind.toUpperCase();
  const showNetworkDiagnostics = kind === 'dns' || kind === 'offline' || kind === 'generic';
  const torPercent = Math.max(0, Math.min(100, Math.round(tunnelStatus.torBootstrapPercent ?? 0)));

  const activeTunnelModeLabel =
    tunnelStatus.mode === 'tor'
      ? t('tunnel.modeTor')
      : tunnelStatus.mode === 'proxy'
        ? t('tunnel.modeProxy')
        : tunnelStatus.mode === 'fast-dpi'
          ? t('tunnel.modeFastDpi')
          : tunnelStatus.mode === 'doh'
            ? t('tunnel.modeDoh')
            : t('tunnel.modeOff');

  const dohDisplay = settings.shield.dohEnabled
    ? settings.shield.dohProvider || 'cloudflare'
    : t('common.disabled');

  const handleCopyDiagnostics = async () => {
    const summary = [
      `Code: ${displayCode}`,
      `Kind: ${kind}`,
      targetUrl ? `URL: ${targetUrl}` : '',
      `Tunnel: ${tunnelStatus.mode} (${tunnelStatus.state})`,
      `DoH: ${dohDisplay}`,
      tunnelStatus.lastError ? `Tunnel Error: ${tunnelStatus.lastError}` : '',
    ]
      .filter(Boolean)
      .join('\n');
    try {
      await navigator.clipboard.writeText(summary);
      setCopiedDiag(true);
      if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
      copyTimerRef.current = window.setTimeout(() => {
        setCopiedDiag(false);
        copyTimerRef.current = null;
      }, 1600);
      showToast(t('common.copied'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  return (
    <div
      data-error-kind={kind}
      className="h-full w-full overflow-y-auto bg-[var(--aether-tonal-surface-lowest)] text-chrome flex items-center justify-center p-6"
    >
      <div className="w-full max-w-xl rounded-[20px] bg-[var(--aether-tonal-surface-low)] p-7 sm:p-8 space-y-6">
        <div className="flex items-start gap-4">
          <div
            className={`w-14 h-14 rounded-[16px] border flex items-center justify-center shrink-0 ${meta.toneClass}`}
          >
            {meta.icon}
          </div>
          <div className="min-w-0 flex-1 space-y-1.5">
            <h1 className="font-display text-xl sm:text-2xl font-bold tracking-[-0.025em] text-chrome">
              {meta.title}
            </h1>
            <p className="text-[13px] leading-relaxed text-chrome-secondary">{meta.desc}</p>
            {targetUrl && (
              <p
                title={targetUrl.slice(0, 1024)}
                className="text-[12px] font-mono text-chrome-muted break-all pt-1 max-h-24 overflow-y-auto"
              >
                {targetUrl.length > 512 ? `${targetUrl.slice(0, 512)}…` : targetUrl}
              </p>
            )}
          </div>
        </div>

        {kind === 'cert' && (
          <div className="flex items-start gap-2.5 px-3.5 py-2.5 rounded-[14px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[12px] leading-relaxed">
            <Lock className="w-4 h-4 shrink-0 mt-0.5" />
            <span>{t('error.certGuidance')}</span>
          </div>
        )}

        {/* Network, Tunnel & DoH Live Diagnostics Card */}
        {showNetworkDiagnostics && (
          <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-4 space-y-2.5 text-[12px]">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2 font-semibold text-chrome">
                <Shield className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
                <span>{t('tunnel.title')}</span>
                <span className="px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono text-[10.5px] font-semibold">
                  {activeTunnelModeLabel}
                </span>
              </div>
              <span className="text-[11px] font-mono text-chrome-muted">
                DoH: <strong className="text-[var(--aether-tonal-teal)]">{dohDisplay}</strong>
              </span>
            </div>

            {tunnelStatus.mode === 'tor' && tunnelStatus.state === 'connecting' && (
              <div className="space-y-1">
                <div
                  role="progressbar"
                  aria-label={t('tunnel.torProgressLabel')}
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={torPercent}
                  className="h-1.5 rounded-full bg-[var(--aether-tonal-surface)] overflow-hidden"
                >
                  <div
                    className="h-full w-full bg-[var(--aether-tonal-teal)] origin-left transition-transform duration-300"
                    style={{ transform: `scaleX(${Math.max(0, Math.min(1, torPercent / 100))})` }}
                  />
                </div>
                <div className="flex items-center justify-between text-[11px] text-chrome-muted tabular-nums">
                  <span className="truncate">{tunnelStatus.torStatusText}</span>
                  <span className="font-mono font-semibold text-chrome">{torPercent}%</span>
                </div>
              </div>
            )}

            {tunnelStatus.lastError && (
              <div className="flex items-center gap-2 px-2.5 py-1.5 rounded-[10px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[11px]">
                <ShieldAlert className="w-3.5 h-3.5 shrink-0" />
                <span className="break-words">{tunnelStatus.lastError}</span>
              </div>
            )}

            {lastTestResult && (
              <div
                className={`flex flex-wrap items-center justify-between gap-2 px-2.5 py-1.5 rounded-[10px] text-[11px] ${
                  lastTestResult.ok
                    ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                    : 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
                }`}
              >
                <span className="inline-flex items-center gap-1.5 font-medium truncate">
                  {lastTestResult.ok ? (
                    <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                  ) : (
                    <ShieldAlert className="w-3.5 h-3.5 shrink-0" />
                  )}
                  <span className="truncate">{lastTestResult.message}</span>
                </span>
                <span className="font-mono tabular-nums shrink-0">
                  {lastTestResult.dohOk ? t('tunnel.testDohOk') : t('tunnel.testDohFail')}
                  {typeof lastTestResult.latencyMs === 'number'
                    ? ` · ${lastTestResult.latencyMs} ms`
                    : ''}
                </span>
              </div>
            )}

            <div className="flex flex-wrap items-center gap-2 pt-0.5">
              <button
                type="button"
                disabled={tunnelTesting}
                onClick={() => void testTunnelConnection()}
                className="inline-flex items-center gap-1.5 px-3 py-1 rounded-[10px] bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-[11.5px] font-medium text-chrome disabled:opacity-50"
              >
                {tunnelTesting ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin text-[var(--aether-tonal-indigo)]" />
                ) : (
                  <Activity className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
                )}
                <span>{tunnelTesting ? t('tunnel.testing') : t('tunnel.testConnection')}</span>
              </button>

              {tunnelStatus.mode === 'tor' && (
                <button
                  type="button"
                  disabled={torBusy}
                  onClick={() => void handleTorAction()}
                  className="inline-flex items-center gap-1.5 px-3 py-1 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-[11.5px] font-semibold disabled:opacity-50"
                >
                  <RefreshCw className={`w-3.5 h-3.5 ${torBusy ? 'animate-spin' : ''}`} />
                  <span>
                    {tunnelStatus.state === 'error'
                      ? t('tunnel.torRetry')
                      : t('tunnel.newTorCircuit')}
                  </span>
                </button>
              )}
            </div>
          </div>
        )}

        <div className="flex flex-wrap items-center gap-2.5 pt-1">
          <button
            type="button"
            onClick={() => void handleRetry()}
            disabled={!canRetry}
            className="inline-flex items-center gap-2 px-4 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[13px] font-semibold hover:opacity-95 disabled:opacity-50"
          >
            <RotateCw className="w-4 h-4" />
            <span>{t('error.retry')}</span>
          </button>

          <button
            type="button"
            onClick={() => void handleGoBack()}
            disabled={!resolvedTabId || !resolvedTab?.canGoBack}
            className="inline-flex items-center gap-2 px-4 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-chrome text-[13px] font-medium disabled:opacity-45 disabled:cursor-not-allowed"
          >
            <ArrowLeft className="w-4 h-4" />
            <span>{t('error.goBack')}</span>
          </button>

          <button
            type="button"
            onClick={() => void handleGoHome()}
            className="inline-flex items-center gap-2 px-4 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-chrome text-[13px] font-medium"
          >
            <Home className="w-4 h-4" />
            <span>{t('error.goHome')}</span>
          </button>

          {showNetworkDiagnostics && (
            <button
              type="button"
              onClick={() => void handleOpenPrivacySettings()}
              className="inline-flex items-center gap-2 px-4 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-chrome text-[13px] font-medium"
            >
              <Globe className="w-4 h-4 text-[var(--aether-tonal-teal)]" />
              <span>{t('error.tunnelDoh')}</span>
            </button>
          )}

          {kind === 'blocked' && (
            <button
              type="button"
              onClick={() => void handleOpenPrivacySettings()}
              className="inline-flex items-center gap-2 px-4 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-chrome text-[13px] font-medium"
            >
              <Shield className="w-4 h-4 text-[var(--aether-tonal-teal)]" />
              <span>{t('error.manageShield')}</span>
            </button>
          )}

          {kind === 'cert' && (
            <>
              <button
                type="button"
                onClick={() => void handleOpenPrivacySettings()}
                className="inline-flex items-center gap-2 px-4 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-chrome text-[13px] font-medium"
              >
                <ShieldAlert className="w-4 h-4 text-[var(--aether-danger-fg)]" />
                <span>{t('error.securitySettings')}</span>
              </button>
              {isRetryableTargetUrl(targetUrl) && /^https:\/\//i.test(targetUrl) && (
                <button
                  type="button"
                  onClick={() => setConfirmCertBypass(true)}
                  disabled={!resolvedTabId}
                  className="inline-flex items-center gap-2 px-4 py-2 rounded-[12px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] hover:opacity-90 text-[var(--aether-danger-fg)] text-[13px] font-medium disabled:opacity-50"
                >
                  <ShieldOff className="w-4 h-4" />
                  <span>{t('error.proceedUnsafe')}</span>
                </button>
              )}
            </>
          )}
        </div>

        <div className="border-t border-[var(--aether-border)] pt-4">
          <div className="flex items-center justify-between gap-2">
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
              <button
                type="button"
                onClick={() => void handleCopyDiagnostics()}
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[11px] font-medium text-chrome-secondary hover:text-chrome"
              >
                {copiedDiag ? (
                  <Check className="w-3 h-3 text-[var(--aether-tonal-teal)]" />
                ) : (
                  <Copy className="w-3 h-3" />
                )}
                <span>{copiedDiag ? t('common.copied') : t('common.copy')}</span>
              </button>
            )}
          </div>

          {detailsOpen && (
            <div className="mt-3 rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-3.5 space-y-2 text-[12px]">
              <div className="flex items-center justify-between gap-2">
                <span className="text-chrome-muted font-medium">{t('error.errorCode')}</span>
                <code className="font-mono text-chrome px-2 py-0.5 rounded-[8px] bg-[var(--aether-tonal-surface)]">
                  {displayCode}
                </code>
              </div>
              <div className="flex items-center justify-between gap-2">
                <span className="text-chrome-muted font-medium">{t('tunnel.title')}</span>
                <code className="font-mono text-chrome px-2 py-0.5 rounded-[8px] bg-[var(--aether-tonal-surface)]">
                  {tunnelStatus.mode} ({tunnelStatus.state})
                </code>
              </div>
              {targetUrl && (
                <div className="space-y-1">
                  <span className="text-chrome-muted font-medium block">URL</span>
                  <code className="block font-mono text-[11px] text-chrome break-all bg-[var(--aether-tonal-surface)] rounded-[8px] p-2">
                    {targetUrl}
                  </code>
                </div>
              )}
            </div>
          )}
        </div>
      </div>

      <ModalShell
        isOpen={confirmCertBypass && kind === 'cert' && Boolean(certHost)}
        onClose={() => setConfirmCertBypass(false)}
        ariaLabel={t('error.certConfirmTitle')}
        title={t('error.certConfirmTitle')}
        subtitle={certHost || undefined}
        icon={<ShieldAlert className="w-4 h-4 text-[var(--aether-danger-fg)]" />}
        closeLabel={t('common.close')}
        maxWidthClassName="max-w-md"
        scrim
      >
        <div className="p-5 space-y-4">
          <div className="px-3 py-2 rounded-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] font-mono text-[12px] text-[var(--aether-danger-fg)] break-all">
            {certHost}
          </div>
          <p className="text-[12.5px] leading-relaxed text-chrome">
            {t('error.certConfirmDesc', { host: certHost })}
          </p>
          <div className="flex flex-wrap items-center justify-end gap-2">
            <button
              type="button"
              onClick={() => setConfirmCertBypass(false)}
              className="px-3.5 py-1.5 rounded-xl bg-chrome-elevated hover:bg-chrome-hover text-[12px] font-medium"
            >
              {t('common.cancel')}
            </button>
            <button
              type="button"
              onClick={() => {
                setConfirmCertBypass(false);
                void handleProceedUnsafe();
              }}
              className="px-3.5 py-1.5 rounded-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[12px] font-semibold hover:opacity-90"
            >
              {t('error.certConfirmAction', { host: certHost })}
            </button>
          </div>
        </div>
      </ModalShell>
    </div>
  );
};

ErrorPage.displayName = 'ErrorPage';
