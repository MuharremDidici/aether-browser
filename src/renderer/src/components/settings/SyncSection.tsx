import React from 'react';
import { Lock } from 'lucide-react';
import { useI18n } from '../../i18n';
import { SectionTitle } from './SettingsPrimitives';
import { SyncAdvancedSection } from './sync/SyncAdvancedSection';
import { SyncEndpointCard } from './sync/SyncEndpointCard';
import { SyncKeyCard } from './sync/SyncKeyCard';
import { SyncStatusBanner } from './sync/SyncStatusBanner';
import { SyncTierCard } from './sync/SyncTierCard';
import { useSyncController } from './sync/useSyncController';

export const SyncSection: React.FC<{
  compact?: boolean;
  onSettingSaved?: () => void;
}> = ({ compact = false, onSettingSaved }) => {
  const { t } = useI18n();
  const sync = useSyncController(onSettingSaved);

  return (
    <div className="space-y-5">
      <SectionTitle
        title={t('sync.title')}
        desc={t('sync.desc')}
        action={
          <span className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full text-micro font-mono font-semibold bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]">
            <Lock className="w-3 h-3" />
            {t('sync.privacyBadge')}
          </span>
        }
      />

      <SyncStatusBanner
        status={sync.status}
        formattedLastSync={sync.formattedLastSync}
        confirmDisconnect={sync.confirmDisconnect}
        busyAction={sync.busyAction}
        onRequestDisconnect={() => sync.setConfirmDisconnect(true)}
        onCancelDisconnect={() => sync.setConfirmDisconnect(false)}
        onConfirmDisconnect={() => void sync.handleDisconnect()}
      />

      <SyncTierCard
        compact={compact}
        selectedTier={sync.selectedTier}
        busyAction={sync.busyAction}
        syncing={sync.status.syncing}
        relayUrl={sync.relayUrl}
        relayAllowLoopback={sync.relayAllowLoopback}
        pairingCode={sync.pairingCode}
        pairingRoomId={sync.pairingRoomId}
        pairingRoomToken={sync.pairingRoomToken}
        pairingMode={sync.pairingMode}
        pairingExpiresAt={sync.pairingExpiresAt}
        joinCodeInput={sync.joinCodeInput}
        joinRoomIdInput={sync.joinRoomIdInput}
        joinRoomTokenInput={sync.joinRoomTokenInput}
        sendTabUrl={sync.sendTabUrl}
        sendTabTitle={sync.sendTabTitle}
        sentTabs={sync.sentTabs}
        byocProvider={sync.byocProvider}
        byocPath={sync.byocPath}
        webdavUrl={sync.webdavUrl}
        webdavUsername={sync.webdavUsername}
        webdavPassword={sync.webdavPassword}
        webdavToken={sync.webdavToken}
        hasWebdavPassword={sync.hasWebdavPassword}
        hasWebdavToken={sync.hasWebdavToken}
        onSelectTier={(tier) => void sync.handleSelectTier(tier)}
        onRelayUrlChange={sync.setRelayUrl}
        onRelayAllowLoopbackChange={sync.setRelayAllowLoopback}
        onSaveRelay={() => void sync.handleSaveRelay()}
        onCreatePairing={() => void sync.handleCreatePairing()}
        onRelaySyncNow={() => void sync.handleRunSyncNow()}
        onJoinCodeChange={sync.setJoinCodeInput}
        onJoinRoomIdChange={sync.setJoinRoomIdInput}
        onJoinRoomTokenChange={sync.setJoinRoomTokenInput}
        onJoinPairing={(e) => void sync.handleJoinPairing(e)}
        onSendTabUrlChange={sync.setSendTabUrl}
        onSendTabTitleChange={sync.setSendTabTitle}
        onSendTab={(e) => void sync.handleSendTab(e)}
        onPollSentTabs={() => void sync.handlePollSentTabs()}
        onByocProviderChange={sync.setByocProvider}
        onByocPathChange={sync.setByocPath}
        onWebdavUrlChange={sync.setWebdavUrl}
        onWebdavUsernameChange={sync.setWebdavUsername}
        onWebdavPasswordChange={sync.setWebdavPassword}
        onWebdavTokenChange={sync.setWebdavToken}
        onPickByocFolder={() => void sync.handlePickByocFolder()}
        onApplyByoc={() => void sync.handleApplyByoc()}
        onByocSyncNow={() => void sync.handleByocSyncNow()}
      />

      <SyncKeyCard
        compact={compact}
        configured={sync.status.configured}
        busyAction={sync.busyAction}
        generatedSecret={sync.generatedSecret}
        revealSecret={sync.revealSecret}
        copiedSecret={sync.copiedSecret}
        recoveryInput={sync.recoveryInput}
        passphrase={sync.passphrase}
        passphraseLongEnough={sync.passphraseLongEnough}
        strength={sync.strength}
        onGenerateRecoverySecret={() => void sync.handleGenerateRecoverySecret()}
        onToggleRevealSecret={() => sync.setRevealSecret((v) => !v)}
        onCopySecret={() => void sync.handleCopySecret()}
        onRecoveryInputChange={sync.setRecoveryInput}
        onUseRecoverySecret={(e) => void sync.handleUseRecoverySecret(e)}
        onPassphraseChange={sync.setPassphrase}
        onSetupPassphrase={(e) => void sync.handleSetupPassphrase(e)}
      />

      {sync.selectedTier === 'tier3-byos' && (
        <SyncEndpointCard
          compact={compact}
          status={sync.status}
          hasSavedEndpoint={sync.hasSavedEndpoint}
          showUnauthenticatedWarning={sync.showUnauthenticatedWarning}
          endpointUrl={sync.endpointUrl}
          bearerToken={sync.bearerToken}
          endpointError={sync.endpointError}
          busyAction={sync.busyAction}
          onEndpointUrlChange={(value) => {
            sync.setEndpointUrl(value);
            if (sync.endpointError) sync.setEndpointError(null);
          }}
          onBearerTokenChange={sync.setBearerToken}
          onSaveEndpoint={(e) => void sync.handleSaveEndpoint(e)}
          onRunSyncNow={() => void sync.handleRunSyncNow()}
          onToggleAutoSync={(enabled) => void sync.handleToggleAutoSync(enabled)}
        />
      )}

      <SyncAdvancedSection
        advancedOpen={sync.advancedOpen}
        status={sync.status}
        bundlePassphrase={sync.bundlePassphrase}
        busyAction={sync.busyAction}
        onToggleOpen={() => sync.setAdvancedOpen((v) => !v)}
        onToggleCollection={(key, enabled) => void sync.handleToggleCollection(key, enabled)}
        onBundlePassphraseChange={sync.setBundlePassphrase}
        onExportBundle={() => void sync.handleExportBundle()}
        onImportBundle={() => void sync.handleImportBundle()}
      />
    </div>
  );
};
