import React from 'react';
import { Activity, AlertTriangle, CheckCircle2 } from 'lucide-react';
import type { TunnelStatus, TunnelTestResult } from '@shared/security-types';
import { formatBytes, formatNumber } from '../../../utils/format';
import type { TunnelTranslateFn } from './types';

interface TunnelTelemetrySectionProps {
  hasTelemetry: boolean;
  isTor: boolean;
  tunnelStatus: TunnelStatus;
  tunnelTesting: boolean;
  lastTestResult: TunnelTestResult | null;
  lang: string;
  onTestConnection: () => void;
  t: TunnelTranslateFn;
}

export const TunnelTelemetrySection: React.FC<TunnelTelemetrySectionProps> = ({
  hasTelemetry,
  isTor,
  tunnelStatus,
  tunnelTesting,
  lastTestResult,
  lang,
  onTestConnection,
  t,
}) => {
  const dohQueriesTotal = tunnelStatus.dohQueriesTotal ?? 0;
  const blockedLeaks = tunnelStatus.blockedLeaks ?? 0;

  return (
    <div className="space-y-2">
      {hasTelemetry && (
        <div className="grid grid-cols-3 gap-1.5 text-center">
          <div className="p-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
            <div className="text-caption font-mono font-semibold text-chrome tabular-nums truncate">
              :{tunnelStatus.proxyPort}
            </div>
            <div className="text-micro text-chrome-muted truncate">
              {t('tunnel.localProxy')}
            </div>
          </div>
          <div className="p-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
            <div className="text-caption font-mono font-semibold text-chrome tabular-nums truncate">
              {dohQueriesTotal > 0
                ? formatNumber(dohQueriesTotal, lang)
                : formatBytes(tunnelStatus.bytesProxied)}
            </div>
            <div className="text-micro text-chrome-muted truncate">
              {dohQueriesTotal > 0
                ? t('tunnel.dohQueries')
                : t('tunnel.activeConns', { count: tunnelStatus.activeConnections })}
            </div>
          </div>
          <div className="p-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
            <div className="text-caption font-mono font-semibold text-[var(--aether-tonal-teal)] tabular-nums truncate">
              {isTor || blockedLeaks > 0
                ? formatNumber(blockedLeaks, lang)
                : tunnelStatus.dpiActive
                  ? 'SNI'
                  : 'DoH'}
            </div>
            <div className="text-micro text-chrome-muted truncate">
              {isTor || blockedLeaks > 0
                ? t('tunnel.blockedLeaks')
                : tunnelStatus.dpiActive
                  ? t('tunnel.dpiActive')
                  : t('tunnel.trustZeroDnsLeak')}
            </div>
          </div>
        </div>
      )}

      <button
        type="button"
        disabled={tunnelTesting}
        onClick={onTestConnection}
        className="w-full flex items-center justify-center gap-1.5 py-2 rounded-ae-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-caption font-semibold text-chrome disabled:opacity-50 transition-colors"
      >
        <Activity
          className={`w-3.5 h-3.5 ${
            tunnelTesting
              ? 'animate-pulse motion-reduce:animate-none text-[var(--aether-tonal-teal)]'
              : 'text-[var(--aether-tonal-teal)]'
          }`}
        />
        {tunnelTesting ? t('tunnel.testing') : t('tunnel.testConnection')}
      </button>

      {lastTestResult && (
        <div
          className={`rounded-ae-lg px-3 py-2 text-micro space-y-0.5 shadow-ae-rest ${
            lastTestResult.ok
              ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
              : 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
          }`}
        >
          <div className="flex items-center justify-between gap-2 font-semibold">
            <span className="flex items-center gap-1.5 min-w-0">
              {lastTestResult.ok ? (
                <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
              ) : (
                <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
              )}
              <span className="truncate font-mono tabular-nums">
                {lastTestResult.ok
                  ? typeof lastTestResult.latencyMs === 'number'
                    ? t('tunnel.testSuccess', { ms: lastTestResult.latencyMs })
                    : t('tunnel.testSuccessNoMs')
                  : t('tunnel.testFailed')}
              </span>
            </span>
            <span className="aether-badge font-mono bg-tonal-tile text-chrome shrink-0">
              {lastTestResult.dohOk ? t('tunnel.testDohOk') : t('tunnel.testDohFail')}
            </span>
          </div>
          {lastTestResult.message && !lastTestResult.message.includes('(preview)') && (
            <div className="text-micro opacity-90 break-words leading-snug">
              {lastTestResult.message}
            </div>
          )}
        </div>
      )}
    </div>
  );
};
