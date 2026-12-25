import React from 'react';
import { GlobeLock, SlidersHorizontal } from 'lucide-react';
import { usePopoverState } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { AnchoredPopover } from '../AnchoredPopover';
import { ToggleSwitch } from '../ToggleSwitch';
import {
  ariaLabelButtonSelector,
  popoverTriggerSelector,
  usePopoverAnchorRect,
} from './usePopoverAnchor';
import { useTunnelPopoverState } from './tunnel/useTunnelPopoverState';
import { TunnelModeSection } from './tunnel/TunnelModeSection';
import { TunnelProxySection } from './tunnel/TunnelProxySection';
import { TunnelTorSection } from './tunnel/TunnelTorSection';
import { TunnelDnsSection } from './tunnel/TunnelDnsSection';
import { TunnelTelemetrySection } from './tunnel/TunnelTelemetrySection';

export const TunnelPopover: React.FC = () => {
  const { activePopover, setActivePopover } = usePopoverState();
  const { t } = useI18n();

  const isOpen = activePopover === 'tunnel';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    popoverTriggerSelector('tunnel'),
    ariaLabelButtonSelector(t('tunnel.title')),
    ariaLabelButtonSelector(t('controlCenter.title')),
    ariaLabelButtonSelector(t('toolbar.moreTools')),
  ]);

  const state = useTunnelPopoverState(isOpen);

  if (!isOpen) return null;

  const { tunnelStatus, extTunnelStatus } = state;
  const isEnabled = tunnelStatus.mode !== 'off';
  const isError = tunnelStatus.state === 'error';
  const isConnecting = tunnelStatus.state === 'connecting';
  const isTor = tunnelStatus.mode === 'tor';
  const isProxy = tunnelStatus.mode === 'proxy';
  const isDohMode = tunnelStatus.mode === 'doh';
  const isFastDpi = tunnelStatus.mode === 'fast-dpi';
  const isDohTunnelActive = isDohMode || isFastDpi;
  const torPercent = Math.max(0, Math.min(100, Math.round(tunnelStatus.torBootstrapPercent ?? 0)));

  const statusBadge = isError
    ? {
        label: t('tunnel.statusError'),
        cls: 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]',
      }
    : tunnelStatus.mode === 'off'
      ? {
          label: t('tunnel.statusOff'),
          cls: 'bg-[var(--aether-tonal-surface-high)] text-chrome-muted',
        }
      : isConnecting
        ? {
            label: t('tunnel.statusConnecting'),
            cls: 'bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)]',
          }
        : {
            label: t('tunnel.statusConnected'),
            cls: 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]',
          };

  const headerIconClass = isError
    ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
    : isTor
      ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
      : isProxy
        ? 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)]'
        : isFastDpi || isDohMode
          ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
          : 'bg-[var(--aether-tonal-surface-high)] text-chrome-muted';

  const rawTorStatus = (tunnelStatus.torStatusText || '').trim();
  const sanitizedTorStatusText =
    rawTorStatus && !rawTorStatus.includes('(preview)') ? rawTorStatus : '';
  const sanitizedLastError = (tunnelStatus.lastError || '').trim();
  const hasTelemetry = isEnabled && tunnelStatus.proxyPort > 0;

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={() => setActivePopover('none')}
      ariaLabel={t('tunnel.title')}
      anchorRect={anchorRect}
      align="end"
      size="md"
      closeLabel={t('common.close')}
      icon={
        <div className={`w-7 h-7 rounded-ae-md flex items-center justify-center ${headerIconClass}`}>
          <GlobeLock className="w-3.5 h-3.5" />
        </div>
      }
      title={
        <span className="flex items-center gap-1.5 min-w-0">
          <span className="truncate">{t('tunnel.title')}</span>
          <span className={`aether-badge shrink-0 ${statusBadge.cls}`}>
            {statusBadge.label}
          </span>
        </span>
      }
      subtitle={t('tunnel.subtitle')}
      headerExtra={
        <ToggleSwitch
          ariaLabel={t('tunnel.powerToggle')}
          checked={isEnabled}
          disabled={state.switchingMode !== null}
          onChange={() => {
            void state.handlePowerToggle();
          }}
        />
      }
      footer={
        <div className="space-y-2">
          <div className="text-center text-micro text-chrome-muted truncate">
            {t('tunnel.trustLoopback')} · {t('tunnel.trustNoAdmin')} · {t('tunnel.trustFailClosed')}
          </div>

          <button
            type="button"
            onClick={() => void state.openInternalPage('settings?section=privacy')}
            className="w-full flex items-center justify-center gap-1.5 py-1 rounded-ae-sm text-micro font-medium text-chrome-muted hover:text-accent hover:bg-chrome-hover transition-colors"
          >
            <SlidersHorizontal className="w-3 h-3" />
            <span>{t('tunnel.openSettings')}</span>
          </button>
        </div>
      }
    >
      <div className="p-3.5 space-y-2.5">
        <TunnelModeSection
          currentMode={tunnelStatus.mode}
          isError={isError}
          isTor={isTor}
          sanitizedLastError={sanitizedLastError}
          switchingMode={state.switchingMode}
          onSelectMode={(mode) => {
            void state.handleSelectMode(mode);
          }}
          t={t}
        />

        <TunnelProxySection
          isProxy={isProxy}
          proxyExpanded={state.proxyExpanded}
          onToggleExpanded={() => state.setProxyExpanded((v) => !v)}
          onExpand={() => state.setProxyExpanded(true)}
          customProxyDisplay={tunnelStatus.customProxyDisplay}
          switchingMode={state.switchingMode}
          customProxyDraft={state.customProxyDraft}
          savingCustomProxy={state.savingCustomProxy}
          customProxyError={state.customProxyError}
          onDraftChange={state.handleCustomProxyDraftChange}
          onSave={(e) => {
            void state.handleSaveCustomProxy(e);
          }}
          onSelectMode={(mode) => {
            void state.handleSelectMode(mode);
          }}
          t={t}
        />

        {isTor && (
          <TunnelTorSection
            torPercent={torPercent}
            sanitizedTorStatusText={sanitizedTorStatusText}
            torCircuitGen={tunnelStatus.torCircuitGeneration ?? 0}
            isError={isError}
            rotatingCircuit={state.rotatingCircuit}
            onNewCircuit={() => {
              void state.handleNewCircuit();
            }}
            torAdvancedOpen={state.torAdvancedOpen}
            onToggleTorAdvanced={() => state.setTorAdvancedOpen((v) => !v)}
            tunnelConfig={state.effectiveTunnelConfig}
            torEphemeralFallback={extTunnelStatus.torEphemeralPrivate}
            onionSupported={extTunnelStatus.onionSupported}
            regionNames={state.regionNames}
            bridgesDraft={state.bridgesDraft}
            savingBridges={state.savingBridges}
            onBridgesDraftChange={state.handleBridgesDraftChange}
            onSaveBridges={() => {
              void state.handleSaveBridges();
            }}
            onChangeExitCountry={state.handleChangeExitCountry}
            onToggleEphemeralPrivate={state.handleToggleEphemeralPrivate}
            t={t}
          />
        )}

        <TunnelDnsSection
          currentDohProvider={state.currentDohProvider}
          isDohTunnelActive={isDohTunnelActive}
          dohLastLatencyMs={tunnelStatus.dohLastLatencyMs}
          customDohDraft={state.customDohDraft}
          savingCustomDoh={state.savingCustomDoh}
          customDohError={state.customDohError}
          onProviderChange={(provider) => {
            void state.handleDohProviderChange(provider);
          }}
          onCustomDohDraftChange={state.handleCustomDohDraftChange}
          onSaveCustomDoh={(e) => {
            void state.handleSaveCustomDoh(e);
          }}
          t={t}
        />

        <TunnelTelemetrySection
          hasTelemetry={hasTelemetry}
          isTor={isTor}
          tunnelStatus={tunnelStatus}
          tunnelTesting={state.tunnelTesting}
          lastTestResult={state.lastTestResult}
          lang={state.lang}
          onTestConnection={() => {
            void state.testTunnelConnection();
          }}
          t={t}
        />
      </div>
    </AnchoredPopover>
  );
};
