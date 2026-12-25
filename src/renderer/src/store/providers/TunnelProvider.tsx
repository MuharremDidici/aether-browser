import React, { useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type {
  TunnelConfig,
  TunnelMode,
  TunnelStatus,
  TunnelTestResult,
} from '@shared/security-types';
import { normalizeLang, translateCached } from '../../i18n/localeCache';
import { logIgnoredError } from '../../utils/logIgnoredError';
import type { LanguageCode } from '../../i18n/types';
import { useDeferredBootstrap } from './useDeferredBootstrap';
import {
  DEFAULT_TUNNEL_CONFIG,
  DEFAULT_TUNNEL_STATUS,
  SettingsContext,
  SettingsCoreContext,
  SettingsDispatchContext,
  TelemetryDispatchContext,
  TunnelContext,
  useApi,
} from '../contexts';
import type { TunnelContextValue } from '../types';

export const TunnelProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const settingsCoreCtx = useContext(SettingsCoreContext);
  const legacySettingsCtx = useContext(SettingsContext);
  const settingsDispatch = useContext(SettingsDispatchContext);
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;

  const [tunnelStatus, setTunnelStatus] = useState<TunnelStatus>(DEFAULT_TUNNEL_STATUS);
  const [tunnelTesting, setTunnelTesting] = useState(false);
  const [lastTestResult, setLastTestResult] = useState<TunnelTestResult | null>(null);
  const lastNonOffModeRef = useRef<Exclude<TunnelMode, 'off'>>('fast-dpi');
  const tunnelModeRef = useRef<TunnelMode>(tunnelStatus.mode);
  useLayoutEffect(() => {
    tunnelModeRef.current = tunnelStatus.mode;
  }, [tunnelStatus.mode]);
  const prevStateRef = useRef<TunnelStatus['state']>('off');
  const statusEpochRef = useRef(0);
  const testSeqRef = useRef(0);

  const settingsTunnelCfg = (settingsCoreCtx ?? legacySettingsCtx)?.settings.tunnel;
  const tunnelCfgMode = settingsTunnelCfg?.mode;
  const tunnelCfgAutoConnect = settingsTunnelCfg?.autoConnectOnStart;
  const tunnelCfgDpiSplit = settingsTunnelCfg?.dpiSplitSni;
  const tunnelCfgDpiChunk = settingsTunnelCfg?.dpiChunkSize;
  const tunnelCfgBlockLan = settingsTunnelCfg?.blockLanInTor;
  const tunnelCfgTorExit = settingsTunnelCfg?.torExitCountry;
  const tunnelCfgProxyUrl = settingsTunnelCfg?.customProxyUrl;
  const tunnelCfgTorBridges = settingsTunnelCfg?.torBridges;
  const tunnelCfgTorEphemeralPrivate = settingsTunnelCfg?.torEphemeralPrivate;
  const hasSettingsTunnelCfg = Boolean(settingsTunnelCfg);
  const fallbackTunnelMode = hasSettingsTunnelCfg ? undefined : tunnelStatus.mode;
  const tunnelConfig = useMemo<TunnelConfig>(() => {
    if (!hasSettingsTunnelCfg) {
      return {
        ...DEFAULT_TUNNEL_CONFIG,
        mode: fallbackTunnelMode ?? 'off',
      };
    }
    return {
      mode: tunnelCfgMode ?? DEFAULT_TUNNEL_CONFIG.mode,
      autoConnectOnStart: tunnelCfgAutoConnect ?? DEFAULT_TUNNEL_CONFIG.autoConnectOnStart,
      dpiSplitSni: tunnelCfgDpiSplit ?? DEFAULT_TUNNEL_CONFIG.dpiSplitSni,
      dpiChunkSize: tunnelCfgDpiChunk ?? DEFAULT_TUNNEL_CONFIG.dpiChunkSize,
      blockLanInTor: tunnelCfgBlockLan ?? DEFAULT_TUNNEL_CONFIG.blockLanInTor,
      torExitCountry: tunnelCfgTorExit ?? DEFAULT_TUNNEL_CONFIG.torExitCountry,
      customProxyUrl: tunnelCfgProxyUrl ?? DEFAULT_TUNNEL_CONFIG.customProxyUrl,
      torBridges: tunnelCfgTorBridges ?? DEFAULT_TUNNEL_CONFIG.torBridges,
      torEphemeralPrivate:
        tunnelCfgTorEphemeralPrivate ?? DEFAULT_TUNNEL_CONFIG.torEphemeralPrivate,
    };
  }, [
    hasSettingsTunnelCfg,
    fallbackTunnelMode,
    tunnelCfgMode,
    tunnelCfgAutoConnect,
    tunnelCfgDpiSplit,
    tunnelCfgDpiChunk,
    tunnelCfgBlockLan,
    tunnelCfgTorExit,
    tunnelCfgProxyUrl,
    tunnelCfgTorBridges,
    tunnelCfgTorEphemeralPrivate,
  ]);

  useEffect(() => {
    if (tunnelStatus.mode !== 'off') {
      lastNonOffModeRef.current = tunnelStatus.mode;
    } else if (tunnelConfig.mode !== 'off') {
      lastNonOffModeRef.current = tunnelConfig.mode;
    }
  }, [tunnelStatus.mode, tunnelConfig.mode]);

  const applyStatus = useCallback((status: TunnelStatus) => {
    setTunnelStatus(status);
    prevStateRef.current = status.state;
    if (status.mode !== 'off') {
      lastNonOffModeRef.current = status.mode;
    }
  }, []);

  const mountedRef = useDeferredBootstrap({
    api,
    hasExplicitApiProp: Boolean(apiProp),
    subscribe: () =>
      api.on.tunnelStatusChanged((next) => {
        if (!next) return;
        statusEpochRef.current += 1;
        const prevState = prevStateRef.current;
        prevStateRef.current = next.state;
        setTunnelStatus(next);
        if (next.mode !== 'off') {
          lastNonOffModeRef.current = next.mode;
        }
        if (next.mode === 'tor' && next.state === 'connected' && prevState !== 'connected') {
          telemetryDispatch?.showToast(
            translateCached(langRef.current, 'tunnel.toastTorConnected'),
            'shield'
          );
        }
      }),
    canHydrate: () => statusEpochRef.current === 0,
    hydrateFromSnapshot: (snapshot) => {
      const bootTunnel = snapshot?.bootstrap?.tunnel;
      if (!bootTunnel) return false;
      applyStatus(bootTunnel);
      return true;
    },
    loadFallback: () => {
      const startEpoch = statusEpochRef.current;
      api.tunnel
        .getStatus()
        .then((status) => {
          if (mountedRef.current && status && statusEpochRef.current === startEpoch) {
            applyStatus(status);
          }
        })
        .catch((err) => {
          logIgnoredError('TunnelProvider.loadFallback', err);
        });
    },
  });

  const setTunnelMode = useCallback(
    async (mode: TunnelMode): Promise<TunnelStatus | null> => {
      const startEpoch = statusEpochRef.current;
      const startSettingsSeq = settingsDispatch?.settingsPushedSeqRef?.current ?? 0;
      try {
        const next = await api.tunnel.setMode(mode);
        if (!mountedRef.current) return next;
        if (statusEpochRef.current === startEpoch) {
          statusEpochRef.current += 1;
          setTunnelStatus(next);
          prevStateRef.current = next.state;
          if (next.mode !== 'off') {
            lastNonOffModeRef.current = next.mode;
          }
        }
        setLastTestResult(null);
        if (
          settingsDispatch &&
          (!settingsDispatch.settingsPushedSeqRef ||
            settingsDispatch.settingsPushedSeqRef.current === startSettingsSeq)
        ) {
          settingsDispatch.setSettings((prev) => ({
            ...prev,
            tunnel: {
              ...(prev.tunnel ?? DEFAULT_TUNNEL_CONFIG),
              mode: next.mode,
            },
          }));
        }
        if (next.mode === 'off') {
          telemetryDispatch?.showToast(
            translateCached(langRef.current, 'tunnel.toastOff'),
            'info'
          );
        } else if (next.mode === 'doh') {
          const dohMsg = translateCached(langRef.current, 'tunnel.toastDoh');
          telemetryDispatch?.showToast(
            dohMsg === 'tunnel.toastDoh'
              ? translateCached(langRef.current, 'tunnel.toastConfigSaved')
              : dohMsg,
            'shield'
          );
        } else if (next.mode === 'fast-dpi') {
          telemetryDispatch?.showToast(
            translateCached(langRef.current, 'tunnel.toastFastDpi'),
            'shield'
          );
        } else if (next.mode === 'proxy') {
          telemetryDispatch?.showToast(
            translateCached(langRef.current, 'tunnel.toastProxy'),
            'shield'
          );
        } else if (next.mode === 'tor') {
          telemetryDispatch?.showToast(
            translateCached(
              langRef.current,
              next.state === 'connected' ? 'tunnel.toastTorConnected' : 'tunnel.toastTorConnecting'
            ),
            next.state === 'connected' ? 'shield' : 'info'
          );
        }
        return next;
      } catch (err) {
        logIgnoredError('TunnelProvider.setModeOrConfig', err);
        telemetryDispatch?.showToast(
          translateCached(langRef.current, 'common.actionFailed'),
          'error'
        );
        return null;
      }
    },
    [api, settingsDispatch, telemetryDispatch, langRef]
  );

  const quickToggleTunnel = useCallback(async (): Promise<TunnelStatus | null> => {
    const targetMode: TunnelMode =
      tunnelModeRef.current === 'off' ? lastNonOffModeRef.current || 'fast-dpi' : 'off';
    return setTunnelMode(targetMode);
  }, [setTunnelMode]);

  const updateTunnelConfig = useCallback(
    async (patch: Partial<TunnelConfig>): Promise<TunnelStatus | null> => {
      const startEpoch = statusEpochRef.current;
      const startSettingsSeq = settingsDispatch?.settingsPushedSeqRef?.current ?? 0;
      try {
        const next = await api.tunnel.updateConfig(patch);
        if (!mountedRef.current) return next;
        if (statusEpochRef.current === startEpoch) {
          statusEpochRef.current += 1;
          setTunnelStatus(next);
          prevStateRef.current = next.state;
        }
        if (
          settingsDispatch &&
          (!settingsDispatch.settingsPushedSeqRef ||
            settingsDispatch.settingsPushedSeqRef.current === startSettingsSeq)
        ) {
          settingsDispatch.setSettings((prev) => {
            const prevTunnel = prev.tunnel ?? DEFAULT_TUNNEL_CONFIG;
            const cc =
              typeof patch.torExitCountry === 'string'
                ? patch.torExitCountry.trim().toUpperCase()
                : undefined;
            return {
              ...prev,
              tunnel: {
                ...prevTunnel,
                mode: next.mode,
                ...(patch.autoConnectOnStart !== undefined
                  ? { autoConnectOnStart: Boolean(patch.autoConnectOnStart) }
                  : {}),
                ...(patch.dpiSplitSni !== undefined
                  ? { dpiSplitSni: Boolean(patch.dpiSplitSni) }
                  : {}),
                ...(patch.dpiChunkSize !== undefined &&
                Number.isFinite(Number(patch.dpiChunkSize))
                  ? {
                      dpiChunkSize: Math.round(
                        Math.min(32, Math.max(1, Number(patch.dpiChunkSize)))
                      ),
                    }
                  : {}),
                ...(patch.blockLanInTor !== undefined
                  ? { blockLanInTor: Boolean(patch.blockLanInTor) }
                  : {}),
                ...(next.torExitCountry !== undefined
                  ? { torExitCountry: next.torExitCountry }
                  : cc !== undefined
                    ? { torExitCountry: /^[A-Z]{2}$/.test(cc) ? cc : '' }
                    : {}),
                ...(next.customProxyDisplay !== undefined
                  ? { customProxyUrl: next.customProxyDisplay }
                  : {}),
                ...(next.torBridges !== undefined
                  ? { torBridges: next.torBridges }
                  : patch.torBridges !== undefined
                    ? { torBridges: patch.torBridges }
                    : {}),
                ...(next.torEphemeralPrivate !== undefined
                  ? { torEphemeralPrivate: Boolean(next.torEphemeralPrivate) }
                  : patch.torEphemeralPrivate !== undefined
                    ? { torEphemeralPrivate: Boolean(patch.torEphemeralPrivate) }
                    : {}),
              },
            };
          });
        }
        telemetryDispatch?.showToast(
          translateCached(langRef.current, 'tunnel.toastConfigSaved'),
          'shield'
        );
        return next;
      } catch (err) {
        logIgnoredError('TunnelProvider.setModeOrConfig', err);
        telemetryDispatch?.showToast(
          translateCached(langRef.current, 'common.actionFailed'),
          'error'
        );
        return null;
      }
    },
    [api, settingsDispatch, telemetryDispatch, langRef]
  );

  const newTorCircuit = useCallback(async (): Promise<boolean> => {
    try {
      const res = await api.tunnel.newTorCircuit();
      const ok = Boolean(res?.ok);
      if (ok) {
        telemetryDispatch?.showToast(
          translateCached(langRef.current, 'tunnel.toastNewCircuit'),
          'shield'
        );
      } else {
        telemetryDispatch?.showToast(
          translateCached(langRef.current, 'common.actionFailed'),
          'error'
        );
      }
      return ok;
    } catch (err) {
      logIgnoredError('TunnelProvider.newTorCircuit', err);
      telemetryDispatch?.showToast(
        translateCached(langRef.current, 'common.actionFailed'),
        'error'
      );
      return false;
    }
  }, [api, telemetryDispatch, langRef]);

  const testTunnelConnection = useCallback(async (): Promise<TunnelTestResult | null> => {
    const seq = ++testSeqRef.current;
    setTunnelTesting(true);
    try {
      const res = await api.tunnel.testConnection();
      if (!mountedRef.current || testSeqRef.current !== seq) return res;
      setLastTestResult(res);
      if (res.ok) {
        const msg =
          typeof res.latencyMs === 'number'
            ? translateCached(langRef.current, 'tunnel.toastTestOk', { ms: res.latencyMs })
            : translateCached(langRef.current, 'tunnel.testSuccessNoMs');
        telemetryDispatch?.showToast(msg, 'success');
      } else {
        telemetryDispatch?.showToast(
          translateCached(langRef.current, 'tunnel.toastTestFailed'),
          'error'
        );
      }
      return res;
    } catch (err) {
      logIgnoredError('TunnelProvider.testTunnelConnection', err);
      if (mountedRef.current && testSeqRef.current === seq) {
        telemetryDispatch?.showToast(
          translateCached(langRef.current, 'tunnel.toastTestFailed'),
          'error'
        );
      }
      return null;
    } finally {
      if (mountedRef.current && testSeqRef.current === seq) {
        setTunnelTesting(false);
      }
    }
  }, [api, telemetryDispatch, langRef]);

  const value = useMemo<TunnelContextValue>(
    () => ({
      tunnelStatus,
      tunnelConfig,
      tunnelTesting,
      lastTestResult,
      setTunnelMode,
      quickToggleTunnel,
      updateTunnelConfig,
      newTorCircuit,
      testTunnelConnection,
    }),
    [
      tunnelStatus,
      tunnelConfig,
      tunnelTesting,
      lastTestResult,
      setTunnelMode,
      quickToggleTunnel,
      updateTunnelConfig,
      newTorCircuit,
      testTunnelConnection,
    ]
  );

  return <TunnelContext.Provider value={value}>{children}</TunnelContext.Provider>;
};
