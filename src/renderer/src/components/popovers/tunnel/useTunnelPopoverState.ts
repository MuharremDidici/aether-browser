import { useEffect, useMemo, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import type { TunnelConfig, TunnelMode } from '@shared/security-types';
import {
  useActiveTab,
  useApi,
  useSettingsCore,
  useTabsActions,
  useToast,
  useTunnel,
} from '../../../store/useBrowserStore';
import { tl, useI18n } from '../../../i18n';
import { isInternalUrl, isValidCustomProxyUrl, resolveIntlLocale } from '../../../utils/format';
import { fireAndForgetIpc } from '../../../utils/ipcHelpers';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import { isValidCustomDohUrl } from './types';
import type { ExtendedTunnelStatus } from './types';

export function useTunnelPopoverState(isOpen: boolean) {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { activeTab } = useActiveTab();
  const { openInternalPage } = useTabsActions();
  const { showToast } = useToast();
  const {
    tunnelStatus,
    tunnelConfig,
    tunnelTesting,
    lastTestResult,
    setTunnelMode,
    quickToggleTunnel,
    updateTunnelConfig,
    newTorCircuit,
    testTunnelConnection,
  } = useTunnel();
  const { t, lang } = useI18n();

  const [switchingMode, setSwitchingMode] = useState<TunnelMode | null>(null);
  const [rotatingCircuit, setRotatingCircuit] = useState(false);
  const [liveTunnelConfig, setLiveTunnelConfig] = useState<TunnelConfig | null>(null);
  const effectiveTunnelConfig = liveTunnelConfig ?? tunnelConfig;

  const [customDohDraft, setCustomDohDraft] = useState(
    () => settings.shield.dohCustomUrl || tunnelStatus.dohCustomUrl || ''
  );
  const [savingCustomDoh, setSavingCustomDoh] = useState(false);
  const [customDohError, setCustomDohError] = useState('');

  const [customProxyDraft, setCustomProxyDraft] = useState(
    () => effectiveTunnelConfig.customProxyUrl || ''
  );
  const [savingCustomProxy, setSavingCustomProxy] = useState(false);
  const [customProxyError, setCustomProxyError] = useState('');

  const [bridgesDraft, setBridgesDraft] = useState(
    () => (effectiveTunnelConfig.torBridges ?? []).join('\n')
  );
  const [savingBridges, setSavingBridges] = useState(false);

  const [torAdvancedOpen, setTorAdvancedOpen] = useState(false);
  const [proxyExpanded, setProxyExpanded] = useState(() => tunnelStatus.mode === 'proxy');

  const customDohDirtyRef = useRef(false);
  const customDohEditRevRef = useRef(0);
  const customProxyDirtyRef = useRef(false);
  const customProxyEditRevRef = useRef(0);
  const bridgesDirtyRef = useRef(false);
  const bridgesEditRevRef = useRef(0);
  const mountedRef = useRef(true);
  const lastNonOffModeRef = useRef<Exclude<TunnelMode, 'off'>>(
    tunnelStatus.mode !== 'off'
      ? tunnelStatus.mode
      : effectiveTunnelConfig.mode !== 'off'
        ? effectiveTunnelConfig.mode
        : 'fast-dpi'
  );

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    if (tunnelStatus.mode !== 'off') {
      lastNonOffModeRef.current = tunnelStatus.mode;
    } else if (effectiveTunnelConfig.mode !== 'off') {
      lastNonOffModeRef.current = effectiveTunnelConfig.mode;
    }
  }, [tunnelStatus.mode, effectiveTunnelConfig.mode]);

  const regionNames = useMemo(() => {
    try {
      return new Intl.DisplayNames([resolveIntlLocale(lang) ?? lang], { type: 'region' });
    } catch {
      return null;
    }
  }, [lang]);

  useEffect(() => {
    setLiveTunnelConfig(null);
  }, [tunnelConfig]);

  useEffect(() => {
    if (!isOpen) {
      customProxyDirtyRef.current = false;
      customProxyEditRevRef.current += 1;
      bridgesDirtyRef.current = false;
      bridgesEditRevRef.current += 1;
      customDohDirtyRef.current = false;
      customDohEditRevRef.current += 1;
      setLiveTunnelConfig(null);
      return;
    }
    if (typeof api.tunnel.getConfig !== 'function') return;
    let active = true;
    api.tunnel
      .getConfig()
      .then((cfg) => {
        if (active && cfg) setLiveTunnelConfig(cfg);
      })
      .catch((err) => {
        logIgnoredError('TunnelPopover.getConfig', err);
      });
    return () => {
      active = false;
    };
  }, [isOpen, api]);

  useEffect(() => {
    if (customDohDirtyRef.current) return;
    setCustomDohDraft(settings.shield.dohCustomUrl || tunnelStatus.dohCustomUrl || '');
    setCustomDohError('');
  }, [settings.shield.dohCustomUrl, tunnelStatus.dohCustomUrl, isOpen]);

  useEffect(() => {
    if (customProxyDirtyRef.current) return;
    setCustomProxyDraft(effectiveTunnelConfig.customProxyUrl || '');
    setCustomProxyError('');
  }, [effectiveTunnelConfig.customProxyUrl, isOpen]);

  useEffect(() => {
    if (bridgesDirtyRef.current) return;
    setBridgesDraft((effectiveTunnelConfig.torBridges ?? []).join('\n'));
  }, [effectiveTunnelConfig.torBridges, isOpen]);

  useEffect(() => {
    if (tunnelStatus.mode === 'proxy') {
      setProxyExpanded(true);
    }
    if (!isOpen) {
      setTorAdvancedOpen(false);
    }
  }, [tunnelStatus.mode, isOpen]);

  const extTunnelStatus = tunnelStatus as ExtendedTunnelStatus;
  const currentDohProvider = settings.shield.dohProvider || tunnelStatus.dohProvider || 'cloudflare';

  const handleSelectMode = async (mode: TunnelMode) => {
    if (switchingMode !== null) return;
    setSwitchingMode(mode);
    try {
      await setTunnelMode(mode);
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      if (mountedRef.current) setSwitchingMode(null);
    }
  };

  const handlePowerToggle = async () => {
    if (switchingMode !== null) return;
    const nextTarget: TunnelMode =
      tunnelStatus.mode !== 'off' ? 'off' : lastNonOffModeRef.current;
    setSwitchingMode(nextTarget);
    try {
      await quickToggleTunnel();
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      if (mountedRef.current) setSwitchingMode(null);
    }
  };

  const handleNewCircuit = async () => {
    if (rotatingCircuit) return;
    setRotatingCircuit(true);
    try {
      const ok = await newTorCircuit();
      if (ok && mountedRef.current) {
        showToast(
          tl(
            t,
            'tunnel.circuitRotatedReloadHint',
            'New Tor circuit ready. Reload the page when ready to use the new identity.'
          ),
          'info'
        );
      }
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      if (mountedRef.current) setRotatingCircuit(false);
    }
  };

  const handleDohProviderChange = async (provider: string) => {
    setCustomDohError('');
    try {
      await api.security.updateShieldConfig({
        dohEnabled: true,
        dohProvider: provider,
      });
      if (provider !== 'custom') {
        showToast(t('tunnel.toastConfigSaved'), 'shield');
      }
    } catch (err) {
      const msg = err instanceof Error && err.message ? err.message : t('common.actionFailed');
      showToast(msg, 'error');
    }
  };

  const handleCustomDohDraftChange = (value: string) => {
    customDohDirtyRef.current = true;
    customDohEditRevRef.current += 1;
    setCustomDohDraft(value);
    if (customDohError) setCustomDohError('');
  };

  const handleSaveCustomDoh = async (e: FormEvent) => {
    e.preventDefault();
    const trimmed = customDohDraft.trim();
    if (!isValidCustomDohUrl(trimmed)) {
      setCustomDohError(t('privacy.invalidDohUrl'));
      return;
    }
    const saveRev = customDohEditRevRef.current;
    setCustomDohError('');
    setSavingCustomDoh(true);
    try {
      await api.security.updateShieldConfig({
        dohEnabled: true,
        dohProvider: 'custom',
        dohCustomUrl: trimmed,
      });
      if (customDohEditRevRef.current === saveRev) {
        customDohDirtyRef.current = false;
      }
      if (mountedRef.current) showToast(t('tunnel.toastConfigSaved'), 'shield');
    } catch (err) {
      if (!mountedRef.current) return;
      const msg = err instanceof Error && err.message ? err.message : t('privacy.invalidDohUrl');
      setCustomDohError(msg);
      showToast(msg, 'error');
    } finally {
      if (mountedRef.current) setSavingCustomDoh(false);
    }
  };

  const handleCustomProxyDraftChange = (value: string) => {
    customProxyDirtyRef.current = true;
    customProxyEditRevRef.current += 1;
    setCustomProxyDraft(value);
    if (customProxyError) setCustomProxyError('');
  };

  const handleSaveCustomProxy = async (e: FormEvent) => {
    e.preventDefault();
    const trimmed = customProxyDraft.trim();
    if (!isValidCustomProxyUrl(trimmed)) {
      setCustomProxyError(t('tunnel.invalidProxyUrl'));
      return;
    }
    const saveRev = customProxyEditRevRef.current;
    setCustomProxyError('');
    setSavingCustomProxy(true);
    try {
      const next = await updateTunnelConfig({ mode: 'proxy', customProxyUrl: trimmed });
      if (customProxyEditRevRef.current === saveRev) {
        customProxyDirtyRef.current = false;
      }
      if (next && activeTab && !isInternalUrl(activeTab.url)) {
        fireAndForgetIpc(api.tabs.reload(activeTab.id, true), {
          label: 'TunnelPopover.reloadAfterProxy',
        });
      }
    } catch {
      if (mountedRef.current) {
        setCustomProxyError(t('tunnel.invalidProxyUrl'));
        showToast(t('common.actionFailed'), 'error');
      }
    } finally {
      if (mountedRef.current) setSavingCustomProxy(false);
    }
  };

  const handleBridgesDraftChange = (value: string) => {
    bridgesDirtyRef.current = true;
    bridgesEditRevRef.current += 1;
    setBridgesDraft(value);
  };

  const handleSaveBridges = async () => {
    if (savingBridges) return;
    const saveRev = bridgesEditRevRef.current;
    setSavingBridges(true);
    try {
      const lines = bridgesDraft
        .split(/\r?\n/)
        .map((line) => line.trim())
        .filter(Boolean);
      await updateTunnelConfig({ torBridges: lines });
      if (bridgesEditRevRef.current === saveRev) {
        bridgesDirtyRef.current = false;
      }
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      if (mountedRef.current) setSavingBridges(false);
    }
  };

  const handleChangeExitCountry = (next: string) => {
    void updateTunnelConfig({ torExitCountry: next })
      .then((res) => {
        if (res && activeTab && !isInternalUrl(activeTab.url)) {
          fireAndForgetIpc(api.tabs.reload(activeTab.id, true), {
            label: 'TunnelPopover.reloadAfterExitCountry',
          });
        }
      })
      .catch(() => {
        if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
      });
  };

  const handleToggleEphemeralPrivate = (enabled: boolean) => {
    void updateTunnelConfig({ torEphemeralPrivate: enabled }).catch(() => {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    });
  };

  return {
    t,
    lang,
    tunnelStatus,
    extTunnelStatus,
    effectiveTunnelConfig,
    tunnelTesting,
    lastTestResult,
    switchingMode,
    rotatingCircuit,
    currentDohProvider,
    customDohDraft,
    savingCustomDoh,
    customDohError,
    customProxyDraft,
    savingCustomProxy,
    customProxyError,
    bridgesDraft,
    savingBridges,
    torAdvancedOpen,
    setTorAdvancedOpen,
    proxyExpanded,
    setProxyExpanded,
    regionNames,
    openInternalPage,
    testTunnelConnection,
    handleSelectMode,
    handlePowerToggle,
    handleNewCircuit,
    handleDohProviderChange,
    handleCustomDohDraftChange,
    handleSaveCustomDoh,
    handleCustomProxyDraftChange,
    handleSaveCustomProxy,
    handleBridgesDraftChange,
    handleSaveBridges,
    handleChangeExitCountry,
    handleToggleEphemeralPrivate,
  };
}
