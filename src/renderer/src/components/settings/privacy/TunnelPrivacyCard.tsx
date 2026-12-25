import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Activity,
  Check,
  CheckCircle2,
  Globe,
  Loader2,
  Lock,
  RefreshCw,
  Server,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Zap,
} from 'lucide-react';
import { TOR_EXIT_COUNTRIES } from '@shared/constants';
import type { TunnelMode } from '@shared/security-types';
import { useLatestRef } from '../../../hooks/useLatestRef';
import { useToast, useTunnel } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { isValidCustomProxyUrl, resolveIntlLocale } from '../../../utils/format';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import { ToggleSwitch } from '../../ToggleSwitch';
import { SettingCard, SettingRow } from '../SettingsPrimitives';

interface TunnelPrivacyCardProps {
  compact: boolean;
  onSettingSaved?: () => void;
}

export const TunnelPrivacyCard: React.FC<TunnelPrivacyCardProps> = ({
  compact,
  onSettingSaved,
}) => {
  const { showToast } = useToast();
  const {
    tunnelStatus,
    tunnelConfig,
    tunnelTesting,
    lastTestResult,
    setTunnelMode,
    updateTunnelConfig,
    newTorCircuit,
    testTunnelConnection,
  } = useTunnel();
  const { t, lang } = useI18n();

  const [customProxyDraft, setCustomProxyDraft] = useState(tunnelConfig.customProxyUrl ?? '');
  const [customProxyError, setCustomProxyError] = useState('');
  const [confirmProxySwitch, setConfirmProxySwitch] = useState(false);
  const [switchingMode, setSwitchingMode] = useState(false);
  const [rotatingCircuit, setRotatingCircuit] = useState(false);
  const [savingProxy, setSavingProxy] = useState(false);
  const [chunkSizeDraft, setChunkSizeDraft] = useState<number>(tunnelConfig.dpiChunkSize ?? 2);
  const chunkTimerRef = useRef<number | null>(null);
  const pendingChunkSizeRef = useRef<number | null>(null);
  const mountedRef = useRef(true);
  const updateTunnelConfigRef = useLatestRef(updateTunnelConfig);

  const regionNames = useMemo(() => {
    try {
      return new Intl.DisplayNames([resolveIntlLocale(lang) ?? lang], { type: 'region' });
    } catch {
      return null;
    }
  }, [lang]);

  useEffect(() => {
    setChunkSizeDraft(tunnelConfig.dpiChunkSize ?? 2);
  }, [tunnelConfig.dpiChunkSize]);

  useEffect(() => {
    setCustomProxyDraft(tunnelConfig.customProxyUrl ?? '');
    setCustomProxyError('');
    setConfirmProxySwitch(false);
  }, [tunnelConfig.customProxyUrl]);

  useEffect(() => {
    if (tunnelStatus.mode === 'proxy') {
      setConfirmProxySwitch(false);
    }
  }, [tunnelStatus.mode]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (chunkTimerRef.current !== null) {
        window.clearTimeout(chunkTimerRef.current);
        chunkTimerRef.current = null;
        if (pendingChunkSizeRef.current !== null) {
          const pending = pendingChunkSizeRef.current;
          pendingChunkSizeRef.current = null;
          void updateTunnelConfigRef
            .current({ dpiChunkSize: pending })
            .catch((err) => logIgnoredError('TunnelPrivacyCard.flushDpiChunkSize', err));
        }
      }
    };
  }, [updateTunnelConfigRef]);

  const handleSelectTunnelMode = async (mode: TunnelMode) => {
    if (switchingMode) return;
    setSwitchingMode(true);
    try {
      await setTunnelMode(mode);
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setSwitchingMode(false);
    }
  };

  const handleTorAction = async () => {
    if (rotatingCircuit) return;
    setRotatingCircuit(true);
    try {
      if (tunnelStatus.state === 'error') {
        await setTunnelMode('tor');
      } else {
        await newTorCircuit();
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setRotatingCircuit(false);
    }
  };

  const handleSaveCustomProxy = async (skipConfirm = false) => {
    if (savingProxy) return;
    const trimmed = customProxyDraft.trim();
    if (!trimmed) {
      setCustomProxyError('');
      setConfirmProxySwitch(false);
      if (!tunnelConfig.customProxyUrl) {
        return;
      }
      setSavingProxy(true);
      try {
        await updateTunnelConfig({
          customProxyUrl: '',
          ...(tunnelStatus.mode === 'proxy' ? { mode: 'off' as const } : {}),
        });
        if (!mountedRef.current) return;
        onSettingSaved?.();
        showToast(t('tunnel.saveCustomProxy'), 'shield');
      } catch (err) {
        if (mountedRef.current) {
          showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
        }
      } finally {
        if (mountedRef.current) setSavingProxy(false);
      }
      return;
    }
    if (!isValidCustomProxyUrl(trimmed)) {
      const msg = t('tunnel.invalidProxyUrl');
      setCustomProxyError(msg);
      setConfirmProxySwitch(false);
      showToast(msg, 'error');
      return;
    }
    setCustomProxyError('');
    if (!skipConfirm && tunnelStatus.mode !== 'proxy') {
      setConfirmProxySwitch(true);
      return;
    }
    setConfirmProxySwitch(false);
    setSavingProxy(true);
    try {
      await updateTunnelConfig({ mode: 'proxy', customProxyUrl: trimmed });
      if (!mountedRef.current) return;
      onSettingSaved?.();
      showToast(t('tunnel.saveCustomProxy'), 'shield');
    } catch (err) {
      if (mountedRef.current) {
        showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
      }
    } finally {
      if (mountedRef.current) setSavingProxy(false);
    }
  };

  const tunnelStatusBadge = (() => {
    if (tunnelStatus.state === 'connected') {
      return (
        <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono text-micro font-semibold">
          <span className="w-1.5 h-1.5 rounded-full bg-[var(--aether-tonal-teal)]" />
          {t('tunnel.statusConnected')}
        </span>
      );
    }
    if (tunnelStatus.state === 'connecting') {
      return (
        <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] font-mono text-micro font-semibold">
          <span className="w-1.5 h-1.5 rounded-full bg-[var(--aether-warning-fg)] animate-pulse motion-reduce:animate-none" />
          {t('tunnel.statusConnecting')}
        </span>
      );
    }
    if (tunnelStatus.state === 'error') {
      return (
        <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] font-mono text-micro font-semibold">
          <span className="w-1.5 h-1.5 rounded-full bg-[var(--aether-danger-fg)]" />
          {t('tunnel.statusError')}
        </span>
      );
    }
    return (
      <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-surface)] text-chrome-muted font-mono text-micro font-medium">
        {t('tunnel.statusOff')}
      </span>
    );
  })();

  const tunnelModeOptions: Array<{
    id: TunnelMode;
    label: string;
    desc: string;
    icon: React.ReactNode;
    recommended?: boolean;
  }> = [
    {
      id: 'off',
      label: t('tunnel.modeOff'),
      desc: t('tunnel.modeOffDesc'),
      icon: <Globe className="w-3.5 h-3.5 text-chrome-muted" />,
    },
    {
      id: 'doh',
      label: t('tunnel.modeDoh'),
      desc: t('tunnel.modeDohDesc'),
      icon: <Shield className="w-3.5 h-3.5 text-[var(--aether-info-fg)]" />,
    },
    {
      id: 'fast-dpi',
      label: t('tunnel.modeFastDpi'),
      desc: t('tunnel.modeFastDpiDesc'),
      icon: <Zap className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />,
      recommended: true,
    },
    {
      id: 'proxy',
      label: t('tunnel.modeProxy'),
      desc: t('tunnel.modeProxyDesc'),
      icon: <Server className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />,
    },
    {
      id: 'tor',
      label: t('tunnel.modeTor'),
      desc: t('tunnel.modeTorDesc'),
      icon: <Lock className="w-3.5 h-3.5 text-accent" />,
    },
  ];

  const torPercent = Math.max(0, Math.min(100, Math.round(tunnelStatus.torBootstrapPercent ?? 0)));

  return (
    <SettingCard
      title={t('tunnel.settingsTitle')}
      description={t('tunnel.settingsDesc')}
      badge={tunnelStatusBadge}
      headerAction={
        <button
          type="button"
          disabled={tunnelTesting}
          onClick={() => void testTunnelConnection()}
          className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-caption font-medium text-chrome disabled:opacity-50"
        >
          {tunnelTesting ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none text-[var(--aether-tonal-indigo)]" />
          ) : (
            <Activity className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
          )}
          {tunnelTesting ? t('tunnel.testing') : t('tunnel.testConnection')}
        </button>
      }
    >
      <div
        role="radiogroup"
        aria-label={t('tunnel.settingsTitle')}
        className={`grid gap-2.5 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}
      >
        {tunnelModeOptions.map((opt) => {
          const active = tunnelStatus.mode === opt.id;
          return (
            <button
              key={opt.id}
              type="button"
              role="radio"
              aria-checked={active}
              disabled={switchingMode}
              onClick={() => void handleSelectTunnelMode(opt.id)}
              className={`p-3.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-start transition-[background-color,opacity] space-y-1 disabled:opacity-60 ${
                active
                  ? 'ring-2 ring-[var(--aether-tonal-indigo)]'
                  : 'hover:bg-[var(--aether-tonal-surface)]'
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="inline-flex items-center gap-1.5 text-caption font-semibold text-chrome">
                  {opt.icon}
                  <span>{opt.label}</span>
                </span>
                {opt.recommended && (
                  <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-micro font-semibold shrink-0">
                    {t('tunnel.recommendedBadge')}
                  </span>
                )}
              </div>
              <p className="text-caption text-chrome-muted leading-snug">{opt.desc}</p>
            </button>
          );
        })}
      </div>

      {tunnelStatus.mode === 'tor' && (
        <div className="rounded-ae-lg bg-tonal-tile shadow-ae-rest p-3.5 space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-micro flex-wrap">
              <span className="font-semibold text-chrome">{t('tunnel.torProgressLabel')}</span>
              <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-surface)] text-chrome-muted text-micro font-mono">
                {t('tunnel.torEngineLabel')}
              </span>
              {typeof tunnelStatus.torCircuitGeneration === 'number' &&
                tunnelStatus.torCircuitGeneration > 0 && (
                  <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-micro font-mono tabular-nums">
                    {t('tunnel.circuitGen', { gen: tunnelStatus.torCircuitGeneration })}
                  </span>
                )}
            </div>
            <button
              type="button"
              disabled={rotatingCircuit}
              onClick={() => void handleTorAction()}
              className="inline-flex items-center gap-1.5 px-3 py-1 rounded-ae-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-caption font-semibold disabled:opacity-50"
            >
              <RefreshCw className={`w-3 h-3 ${rotatingCircuit ? 'animate-spin motion-reduce:animate-none' : ''}`} />
              {tunnelStatus.state === 'error'
                ? t('tunnel.torRetry')
                : t('tunnel.newTorCircuit')}
            </button>
          </div>
          {tunnelStatus.state === 'connecting' && (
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
                  className="h-full w-full bg-[var(--aether-tonal-teal)] origin-left rtl:origin-right transition-transform duration-ae-state"
                  style={{ transform: `scaleX(${Math.max(0, Math.min(1, torPercent / 100))})` }}
                />
              </div>
              <div className="flex items-center justify-between text-micro text-chrome-muted tabular-nums">
                <span className="truncate">{tunnelStatus.torStatusText}</span>
                <span className="font-mono font-semibold text-chrome">{torPercent}%</span>
              </div>
            </div>
          )}
        </div>
      )}

      {(tunnelStatus.proxyPort > 0 ||
        (tunnelStatus.dohQueriesTotal ?? 0) > 0 ||
        (tunnelStatus.blockedLeaks ?? 0) > 0) && (
        <div className="flex flex-wrap items-center gap-2 text-micro text-chrome-muted tabular-nums">
          {tunnelStatus.proxyPort > 0 && (
            <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-ae-md bg-tonal-tile shadow-ae-rest font-mono">
              {t('tunnel.localProxy')}: 127.0.0.1:{tunnelStatus.proxyPort}
            </span>
          )}
          {typeof tunnelStatus.dohQueriesTotal === 'number' && tunnelStatus.mode !== 'off' && (
            <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-ae-md bg-tonal-tile shadow-ae-rest">
              {t('tunnel.dohQueries')}:{' '}
              <strong className="font-mono text-[var(--aether-tonal-teal)]">
                {tunnelStatus.dohQueriesTotal}
              </strong>
              {typeof tunnelStatus.dohCacheHits === 'number' && (
                <span className="opacity-75">
                  ({t('tunnel.cacheHits')}: {tunnelStatus.dohCacheHits})
                </span>
              )}
            </span>
          )}
          {typeof tunnelStatus.blockedLeaks === 'number' && tunnelStatus.blockedLeaks > 0 && (
            <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-ae-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-medium">
              <ShieldCheck className="w-3 h-3" />
              {t('tunnel.blockedLeaks')}: {tunnelStatus.blockedLeaks}
            </span>
          )}
          {tunnelStatus.dpiActive && (
            <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-ae-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-medium">
              {t('tunnel.dpiActive')}
            </span>
          )}
        </div>
      )}

      {lastTestResult && (
        <div
          className={`flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-ae-xl border text-caption ${
            lastTestResult.ok
              ? 'bg-[var(--aether-success-bg)] border-[var(--aether-success-border)] text-[var(--aether-success-fg)]'
              : 'bg-[var(--aether-danger-bg)] border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)]'
          }`}
        >
          <div className="flex items-center gap-2 min-w-0">
            {lastTestResult.ok ? (
              <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
            ) : (
              <ShieldAlert className="w-3.5 h-3.5 shrink-0" />
            )}
            <span className="truncate font-medium">{lastTestResult.message}</span>
          </div>
          <div className="flex items-center gap-2 font-mono text-micro tabular-nums shrink-0">
            <span>{lastTestResult.dohOk ? t('tunnel.testDohOk') : t('tunnel.testDohFail')}</span>
            {typeof lastTestResult.latencyMs === 'number' && (
              <span>{lastTestResult.latencyMs} ms</span>
            )}
          </div>
        </div>
      )}

      {tunnelStatus.lastError && (
        <div className="flex items-center gap-2 px-3 py-2 rounded-ae-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-caption">
          <ShieldAlert className="w-4 h-4 shrink-0" />
          <span className="break-words">{tunnelStatus.lastError}</span>
        </div>
      )}

      <div className="space-y-1 pt-2 border-t border-[var(--aether-border)]">
        <SettingRow
          label={t('tunnel.autoConnectOnStart')}
          description={t('tunnel.autoConnectOnStartDesc')}
        >
          <ToggleSwitch
            ariaLabel={t('tunnel.autoConnectOnStart')}
            checked={Boolean(tunnelConfig.autoConnectOnStart)}
            onChange={(v) => {
              void updateTunnelConfig({ autoConnectOnStart: v })
                .then(() => onSettingSaved?.())
                .catch(() => showToast(t('common.actionFailed'), 'error'));
            }}
          />
        </SettingRow>

        <SettingRow
          label={t('tunnel.dpiSplitSni')}
          description={t('tunnel.dpiSplitSniDesc')}
        >
          <ToggleSwitch
            ariaLabel={t('tunnel.dpiSplitSni')}
            checked={Boolean(tunnelConfig.dpiSplitSni)}
            onChange={(v) => {
              void updateTunnelConfig({ dpiSplitSni: v })
                .then(() => onSettingSaved?.())
                .catch(() => showToast(t('common.actionFailed'), 'error'));
            }}
          />
        </SettingRow>

        {tunnelConfig.dpiSplitSni && (
          <div className="flex flex-wrap items-center justify-between gap-3 py-1.5 ps-3 border-s-2 border-accent/40 text-caption">
            <span className="text-chrome-secondary">
              {t('tunnel.sniChunkSize')}:{' '}
              <strong className="font-mono text-chrome tabular-nums">{chunkSizeDraft} B</strong>
            </span>
            <div className="flex items-center gap-2">
              <span className="text-micro text-chrome-muted tabular-nums">1</span>
              <input
                type="range"
                min={1}
                max={32}
                step={1}
                aria-label={t('tunnel.sniChunkSize')}
                value={chunkSizeDraft}
                onChange={(e) => {
                  const nextVal = Number(e.target.value);
                  setChunkSizeDraft(nextVal);
                  pendingChunkSizeRef.current = nextVal;
                  if (chunkTimerRef.current !== null) {
                    window.clearTimeout(chunkTimerRef.current);
                  }
                  chunkTimerRef.current = window.setTimeout(() => {
                    chunkTimerRef.current = null;
                    pendingChunkSizeRef.current = null;
                    void updateTunnelConfigRef
                      .current({ dpiChunkSize: nextVal })
                      .then(() => {
                        if (mountedRef.current) onSettingSaved?.();
                      })
                      .catch((err) => {
                        logIgnoredError('TunnelPrivacyCard.dpiChunkSize', err);
                        if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
                      });
                  }, 180);
                }}
                className="w-32 accent-[var(--aether-accent)]"
              />
              <span className="text-micro text-chrome-muted tabular-nums">32</span>
            </div>
          </div>
        )}

        <SettingRow label={t('tunnel.exitCountry')} description={t('tunnel.exitCountryHint')}>
          <select
            aria-label={t('tunnel.exitCountry')}
            value={tunnelConfig.torExitCountry || ''}
            onChange={(e) => {
              void updateTunnelConfig({ torExitCountry: e.target.value })
                .then(() => onSettingSaved?.())
                .catch(() => showToast(t('common.actionFailed'), 'error'));
            }}
            className="px-2.5 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption text-chrome"
          >
            <option value="">{t('tunnel.exitCountryAuto')}</option>
            {TOR_EXIT_COUNTRIES.map((c) => {
              const code = c.code.toUpperCase();
              let localized: string | undefined;
              try {
                localized = regionNames?.of(code);
              } catch {
                localized = undefined;
              }
              return (
                <option key={c.code} value={c.code}>
                  {localized ? `${localized} (${code})` : c.label}
                </option>
              );
            })}
          </select>
        </SettingRow>

        <SettingRow label={t('tunnel.blockLanInTor')} description={t('tunnel.blockLanInTorDesc')}>
          <ToggleSwitch
            ariaLabel={t('tunnel.blockLanInTor')}
            checked={Boolean(tunnelConfig.blockLanInTor)}
            onChange={(v) => {
              void updateTunnelConfig({ blockLanInTor: v })
                .then(() => onSettingSaved?.())
                .catch(() => showToast(t('common.actionFailed'), 'error'));
            }}
          />
        </SettingRow>

        <SettingRow
          label={t('tunnel.torEphemeralPrivate')}
          description={(() => {
            const val = t('tunnel.torEphemeralPrivateDesc');
            return val === 'tunnel.torEphemeralPrivateDesc'
              ? 'Keep Tor tabs in isolated in-memory private sessions so regular site logins stay protected and are restored on exit'
              : val;
          })()}
        >
          <ToggleSwitch
            ariaLabel={t('tunnel.torEphemeralPrivate')}
            checked={Boolean(
              tunnelConfig.torEphemeralPrivate ?? tunnelStatus.torEphemeralPrivate ?? true
            )}
            onChange={(v) => {
              void updateTunnelConfig({ torEphemeralPrivate: v })
                .then(() => onSettingSaved?.())
                .catch(() => showToast(t('common.actionFailed'), 'error'));
            }}
          />
        </SettingRow>

        <SettingRow
          label={t('tunnel.customProxyLabel')}
          description={t('tunnel.customProxyHint')}
        >
          <div className="flex flex-col items-end gap-1 max-w-xs w-full">
            <form
              onSubmit={(e) => {
                e.preventDefault();
                void handleSaveCustomProxy(false);
              }}
              className="flex items-center gap-1.5 w-full"
            >
              <input
                type="text"
                value={customProxyDraft}
                onChange={(e) => {
                  setCustomProxyDraft(e.target.value);
                  if (customProxyError) setCustomProxyError('');
                  if (confirmProxySwitch) setConfirmProxySwitch(false);
                }}
                placeholder={t('tunnel.customProxyPlaceholder')}
                aria-label={t('tunnel.customProxyLabel')}
                className="flex-1 min-w-0 px-3 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption font-mono text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
              />
              <button
                type="submit"
                disabled={savingProxy || (!customProxyDraft.trim() && !tunnelConfig.customProxyUrl)}
                className="inline-flex items-center gap-1 px-3 py-1.5 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold hover:opacity-95 disabled:opacity-50 shrink-0"
              >
                <Check className="w-3 h-3" />
                {t('tunnel.saveCustomProxy')}
              </button>
            </form>
            {confirmProxySwitch && (
              <div className="w-full rounded-ae-lg bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] p-2.5 space-y-2 text-caption">
                <p className="text-[var(--aether-warning-fg)] leading-snug font-medium">
                  {t('tunnel.confirmSwitchToProxy')}
                </p>
                <div className="flex items-center justify-end gap-1.5">
                  <button
                    type="button"
                    disabled={savingProxy}
                    onClick={() => setConfirmProxySwitch(false)}
                    className="px-2.5 py-1 rounded-ae-md bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome disabled:opacity-50"
                  >
                    {t('common.cancel')}
                  </button>
                  <button
                    type="button"
                    disabled={savingProxy}
                    onClick={() => void handleSaveCustomProxy(true)}
                    className="px-2.5 py-1 rounded-ae-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold hover:opacity-95 disabled:opacity-50"
                  >
                    {t('common.confirm')}
                  </button>
                </div>
              </div>
            )}
            {customProxyError && (
              <span className="text-caption text-[var(--aether-danger-fg)]">{customProxyError}</span>
            )}
            {tunnelStatus.customProxyDisplay && (
              <span className="text-caption font-mono text-chrome-muted">
                {tunnelStatus.customProxyDisplay}
              </span>
            )}
          </div>
        </SettingRow>
      </div>

      <p className="text-caption text-[var(--aether-tonal-on-teal-soft)] bg-[var(--aether-tonal-teal-soft)] rounded-ae-lg px-3.5 py-2.5">
        {t('tunnel.settingsLiveDohNote')}
      </p>
    </SettingCard>
  );
};
