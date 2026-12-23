import React, { useEffect, useState } from 'react';
import { Check, Cloud, FolderOpen, Link2, RefreshCw, Send } from 'lucide-react';
import type { ByocProvider, SyncTier } from '@shared/types';
import { useI18n } from '../../../i18n';
import { useApi, useToast } from '../../../store/useBrowserStore';
import { SettingCard } from '../SettingsPrimitives';
import {
  BYOC_PROVIDERS,
  type ExtendedSyncBridge,
  type ExtendedSyncStatus,
  type RelaySendTabItem,
} from './syncConstants';

export const SyncTierCard: React.FC<{
  compact: boolean;
  selectedTier: SyncTier;
  busyAction: string | null;
  syncing: boolean;
  pairingCode: string | null;
  pairingExpiresAt: number | null;
  joinCodeInput: string;
  byocProvider: ByocProvider;
  byocPath: string;
  onSelectTier: (tier: SyncTier) => void;
  onCreatePairing: () => void;
  onJoinCodeChange: (value: string) => void;
  onJoinPairing: (e: React.FormEvent) => void;
  onByocProviderChange: (provider: ByocProvider) => void;
  onByocPathChange: (path: string) => void;
  onPickByocFolder: () => void;
  onApplyByoc: () => void;
  onByocSyncNow: () => void;
}> = ({
  compact,
  selectedTier,
  busyAction,
  syncing,
  pairingCode,
  pairingExpiresAt,
  joinCodeInput,
  byocProvider,
  byocPath,
  onSelectTier,
  onCreatePairing,
  onJoinCodeChange,
  onJoinPairing,
  onByocProviderChange,
  onByocPathChange,
  onPickByocFolder,
  onApplyByoc,
  onByocSyncNow,
}) => {
  const { t } = useI18n();
  const api = useApi();
  const { showToast } = useToast();
  const bridge = api.sync as ExtendedSyncBridge;

  // Local self-contained state for Tier 1 Relay v2 & Tier 2 WebDAV controls
  // so SyncSection.tsx remains compatible without Wave 2 prop changes.
  const [relayUrl, setRelayUrl] = useState('');
  const [allowLoopback, setAllowLoopback] = useState(false);
  const [localPairingCode, setLocalPairingCode] = useState<string | null>(null);
  const [localPairingRoomId, setLocalPairingRoomId] = useState<string | null>(null);
  const [localPairingMode, setLocalPairingMode] = useState<string | null>(null);
  const [localPairingExpiresAt, setLocalPairingExpiresAt] = useState<number | null>(null);
  const [joinRoomId, setJoinRoomId] = useState('');
  const [sendTabUrl, setSendTabUrl] = useState('');
  const [sendTabTitle, setSendTabTitle] = useState('');
  const [sentTabs, setSentTabs] = useState<RelaySendTabItem[]>([]);
  const [webdavUrl, setWebdavUrl] = useState('');
  const [webdavUsername, setWebdavUsername] = useState('');
  const [webdavPassword, setWebdavPassword] = useState('');
  const [webdavToken, setWebdavToken] = useState('');
  const [hasWebdavPassword, setHasWebdavPassword] = useState(false);
  const [hasWebdavToken, setHasWebdavToken] = useState(false);
  const [cardBusy, setCardBusy] = useState<string | null>(null);

  const applyStatusMeta = (next: ExtendedSyncStatus) => {
    if (typeof next.relayUrl === 'string') setRelayUrl(next.relayUrl);
    if (typeof next.relayAllowLoopbackHttp === 'boolean') {
      setAllowLoopback(next.relayAllowLoopbackHttp);
    }
    if (typeof next.pairingRoomId === 'string') setLocalPairingRoomId(next.pairingRoomId);
    if (typeof next.pairingMode === 'string') setLocalPairingMode(next.pairingMode);
    if (typeof next.webdavUrl === 'string') {
      setWebdavUrl(next.webdavUrl);
      if (byocProvider === 'webdav' && !byocPath) onByocPathChange(next.webdavUrl);
    }
    if (typeof next.webdavUsername === 'string') setWebdavUsername(next.webdavUsername);
    if (typeof next.hasWebdavPassword === 'boolean') setHasWebdavPassword(next.hasWebdavPassword);
    if (typeof next.hasWebdavToken === 'boolean') setHasWebdavToken(next.hasWebdavToken);
  };

  useEffect(() => {
    let active = true;
    void api.sync
      .getStatus()
      .then((s) => {
        if (active) applyStatusMeta(s as ExtendedSyncStatus);
      })
      .catch(() => {});
    const unsub = api.on.syncStatusUpdated((s) => {
      if (active) applyStatusMeta(s as ExtendedSyncStatus);
    });
    return () => {
      active = false;
      unsub();
    };
  }, [api]);

  const effectiveBusy = busyAction !== null || cardBusy !== null;
  const displayedCode = localPairingCode ?? pairingCode;
  const displayedExpiry = localPairingExpiresAt ?? pairingExpiresAt;

  const handleSaveRelay = async () => {
    if (effectiveBusy || typeof bridge.setTier !== 'function') return;
    setCardBusy('relay-save');
    try {
      const next = await bridge.setTier('tier1-spake2', {
        relayUrl: relayUrl.trim() || null,
        relayAllowLoopbackHttp: allowLoopback,
      });
      applyStatusMeta(next);
      showToast(t('settings.savedToast'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    } finally {
      setCardBusy(null);
    }
  };

  const handleCreateRelayPairing = async () => {
    if (effectiveBusy) return;
    if (!relayUrl.trim()) {
      onCreatePairing();
      return;
    }
    if (typeof bridge.createPairing !== 'function') return;
    setCardBusy('pair-create');
    try {
      const res = await bridge.createPairing({
        relayUrl: relayUrl.trim(),
        allowLoopbackHttp: allowLoopback,
      });
      const code = res.code ?? res.pairingCode;
      if (res.ok && code) {
        setLocalPairingCode(code);
        setLocalPairingRoomId(res.roomId ?? null);
        setLocalPairingMode(res.mode ?? null);
        setLocalPairingExpiresAt(res.expiresAt ?? res.expiresAtMs ?? null);
        if (res.status) applyStatusMeta(res.status);
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    } finally {
      setCardBusy(null);
    }
  };

  const handleJoinRelayPairing = async (e: React.FormEvent) => {
    e.preventDefault();
    if (effectiveBusy) return;
    const cleanCode = joinCodeInput.trim().toUpperCase();
    if (cleanCode.length < 6) return;
    if (!relayUrl.trim() && !joinRoomId.trim()) {
      onJoinPairing(e);
      return;
    }
    if (typeof bridge.joinPairing !== 'function') return;
    setCardBusy('pair-join');
    try {
      const res = await bridge.joinPairing({
        code: cleanCode,
        ...(joinRoomId.trim() ? { roomId: joinRoomId.trim() } : {}),
        ...(relayUrl.trim()
          ? { relayUrl: relayUrl.trim(), allowLoopbackHttp: allowLoopback }
          : {}),
      });
      if (res.status) applyStatusMeta(res.status);
      if (res.ok) {
        onJoinCodeChange('');
        setJoinRoomId('');
        setLocalPairingCode(null);
        setLocalPairingRoomId(res.roomId ?? null);
        setLocalPairingMode(res.mode ?? null);
        showToast(t('sync.pairSuccessToast'), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    } finally {
      setCardBusy(null);
    }
  };

  const handleRelaySyncNow = async () => {
    if (effectiveBusy) return;
    setCardBusy('relay-sync');
    try {
      const res = await api.sync.runNow();
      if (res.ok) {
        showToast(t('sync.syncSuccessToast', { rev: res.revision }), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    } finally {
      setCardBusy(null);
    }
  };

  const handleSendTab = async (e: React.FormEvent) => {
    e.preventDefault();
    if (effectiveBusy || !sendTabUrl.trim()) return;
    if (typeof bridge.sendTab !== 'function') {
      showToast('Send-Tab IPC bridge not yet connected', 'error');
      return;
    }
    setCardBusy('send-tab');
    try {
      const res = await bridge.sendTab({
        url: sendTabUrl.trim(),
        title: sendTabTitle.trim() || undefined,
      });
      if (res.ok) {
        setSendTabUrl('');
        setSendTabTitle('');
        showToast('Tab sent via E2EE relay', 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    } finally {
      setCardBusy(null);
    }
  };

  const handlePollSentTabs = async () => {
    if (effectiveBusy) return;
    if (typeof bridge.pollSentTabs !== 'function') {
      showToast('Send-Tab IPC bridge not yet connected', 'error');
      return;
    }
    setCardBusy('poll-tabs');
    try {
      const res = await bridge.pollSentTabs({ consume: false, openInTabs: false });
      if (res.ok) {
        setSentTabs(res.items ?? []);
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    } finally {
      setCardBusy(null);
    }
  };

  const handleSaveWebDav = async () => {
    if (effectiveBusy || typeof bridge.setTier !== 'function') return;
    setCardBusy('webdav-save');
    try {
      const next = await bridge.setTier('tier2-byoc', {
        byocProvider: 'webdav',
        webdavUrl: (webdavUrl.trim() || byocPath.trim()) || null,
        webdavUsername: webdavUsername.trim() || null,
        ...(webdavPassword.trim() ? { webdavPassword: webdavPassword.trim() } : {}),
        ...(webdavToken.trim() ? { webdavToken: webdavToken.trim() } : {}),
      });
      applyStatusMeta(next);
      setWebdavPassword('');
      setWebdavToken('');
      showToast(t('settings.savedToast'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    } finally {
      setCardBusy(null);
    }
  };

  const tierOptions = [
    {
      id: 'tier1-spake2' as SyncTier,
      title: 'Tier 1 · Account-Free Pairing (E2EE Code-Room)',
      desc: 'Zero-knowledge pairing via scrypt + AES-256-GCM code-room relay or offline code.',
    },
    {
      id: 'tier2-byoc' as SyncTier,
      title: t('sync.tier2Byoc'),
      desc: t('sync.tier2Desc'),
    },
    {
      id: 'tier3-byos' as SyncTier,
      title: t('sync.tier3Byos'),
      desc: t('sync.tier3Desc'),
    },
  ] as const;

  return (
    <SettingCard title={t('sync.tierLabel')}>
      <div
        role="group"
        aria-label={t('sync.tierLabel')}
        className={`grid gap-2.5 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-3'}`}
      >
        {tierOptions.map((tierOpt) => {
          const active = selectedTier === tierOpt.id;
          return (
            <button
              key={tierOpt.id}
              type="button"
              aria-pressed={active}
              onClick={() => onSelectTier(tierOpt.id)}
              className={`flex flex-col gap-1 p-3 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-left transition-colors ${
                active
                  ? 'ring-2 ring-[var(--aether-tonal-indigo)]'
                  : 'hover:bg-[var(--aether-tonal-surface)]'
              }`}
            >
              <div className="flex items-center justify-between gap-1.5">
                <span
                  className={`text-[12px] font-semibold ${
                    active ? 'text-[var(--aether-tonal-indigo)]' : 'text-chrome'
                  }`}
                >
                  {tierOpt.title}
                </span>
                {active && (
                  <Check className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
                )}
              </div>
              <p className="text-[11px] text-chrome-muted leading-snug">{tierOpt.desc}</p>
            </button>
          );
        })}
      </div>

      {selectedTier === 'tier1-spake2' && (
        <div className="pt-2.5 border-t border-[var(--aether-border)] space-y-3">
          <div className="space-y-2">
            <label className="block space-y-1">
              <span className="text-[11.5px] font-medium text-chrome-secondary">
                Relay Server URL (optional — leave empty for offline code pairing)
              </span>
              <div className="flex flex-col sm:flex-row gap-2">
                <input
                  type="url"
                  value={relayUrl}
                  onChange={(e) => setRelayUrl(e.target.value)}
                  placeholder="https://relay.example.com (or http://127.0.0.1:8787)"
                  aria-label="Relay Server URL"
                  className="flex-1 px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
                />
                <button
                  type="button"
                  disabled={effectiveBusy}
                  onClick={() => void handleSaveRelay()}
                  className="inline-flex items-center justify-center gap-1.5 px-3.5 py-1.5 rounded-r-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-semibold text-chrome disabled:opacity-50"
                >
                  {t('common.save')}
                </button>
              </div>
            </label>
            <label className="inline-flex items-center gap-2 text-[11px] text-chrome-secondary cursor-pointer">
              <input
                type="checkbox"
                checked={allowLoopback}
                onChange={(e) => setAllowLoopback(e.target.checked)}
                className="rounded border-[var(--aether-border)]"
              />
              <span>Allow plaintext HTTP on localhost / 127.0.0.1 (self-hosted testing)</span>
            </label>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                disabled={effectiveBusy}
                onClick={() => void handleCreateRelayPairing()}
                className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-50"
              >
                <Link2 className="w-3.5 h-3.5" />
                {t('sync.pairCreateBtn')}
              </button>
              {relayUrl.trim() && (
                <button
                  type="button"
                  disabled={effectiveBusy || syncing}
                  onClick={() => void handleRelaySyncNow()}
                  className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[12px] font-semibold hover:opacity-90 disabled:opacity-50"
                >
                  <RefreshCw
                    className={`w-3.5 h-3.5 ${cardBusy === 'relay-sync' || syncing ? 'animate-spin' : ''}`}
                  />
                  {t('sync.syncNowBtn')}
                </button>
              )}
            </div>
            {displayedCode && (
              <div
                data-testid="sync-pairing-code"
                className="inline-flex items-center gap-2 px-3 py-1 rounded-r-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono text-[13px] font-bold tracking-widest"
              >
                <span>{displayedCode}</span>
                {displayedExpiry && (
                  <span className="text-[11px] font-normal opacity-80">
                    {new Date(displayedExpiry).toLocaleTimeString()}
                  </span>
                )}
              </div>
            )}
          </div>

          {(localPairingRoomId || localPairingMode) && (
            <div className="text-[11px] font-mono text-chrome-muted flex flex-wrap gap-3">
              {localPairingRoomId && <span>Room ID: {localPairingRoomId}</span>}
              {localPairingMode && <span>Mode: {localPairingMode}</span>}
            </div>
          )}

          <form
            onSubmit={(e) => void handleJoinRelayPairing(e)}
            className="flex flex-col sm:flex-row gap-2"
          >
            <input
              type="text"
              value={joinRoomId}
              onChange={(e) => setJoinRoomId(e.target.value.trim())}
              placeholder="Room ID (for relay pairing)"
              aria-label="Pairing Room ID"
              className="sm:w-52 px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            />
            <input
              type="text"
              maxLength={6}
              value={joinCodeInput}
              onChange={(e) => onJoinCodeChange(e.target.value.toUpperCase())}
              placeholder={t('sync.pairJoinPlaceholder')}
              aria-label={t('sync.pairCodeLabel')}
              className="flex-1 px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12.5px] font-mono uppercase tracking-widest focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            />
            <button
              type="submit"
              disabled={joinCodeInput.trim().length < 6 || effectiveBusy}
              className="inline-flex items-center justify-center gap-1.5 px-3.5 py-1.5 rounded-r-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-semibold text-chrome disabled:opacity-50"
            >
              <Link2 className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
              {t('sync.pairJoinBtn')}
            </button>
          </form>

          {relayUrl.trim() && (
            <div className="pt-2 border-t border-[var(--aether-border)] space-y-2">
              <div className="text-[11.5px] font-medium text-chrome-secondary">
                Send Tab via E2EE Relay
              </div>
              <form
                onSubmit={(e) => void handleSendTab(e)}
                className="flex flex-col sm:flex-row gap-2"
              >
                <input
                  type="url"
                  value={sendTabUrl}
                  onChange={(e) => setSendTabUrl(e.target.value)}
                  placeholder="https://example.com"
                  aria-label="Send Tab URL"
                  className="flex-1 px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono"
                />
                <input
                  type="text"
                  value={sendTabTitle}
                  onChange={(e) => setSendTabTitle(e.target.value)}
                  placeholder="Title (optional)"
                  aria-label="Send Tab Title"
                  className="sm:w-44 px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px]"
                />
                <button
                  type="submit"
                  disabled={effectiveBusy || !sendTabUrl.trim()}
                  className="inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold disabled:opacity-50"
                >
                  <Send className="w-3.5 h-3.5" />
                  Send Tab
                </button>
                <button
                  type="button"
                  disabled={effectiveBusy}
                  onClick={() => void handlePollSentTabs()}
                  className="inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-r-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium text-chrome disabled:opacity-50"
                >
                  <RefreshCw className={`w-3.5 h-3.5 ${cardBusy === 'poll-tabs' ? 'animate-spin' : ''}`} />
                  Inbox
                </button>
              </form>
              {sentTabs.length > 0 && (
                <ul className="space-y-1 text-[11.5px] font-mono text-chrome-secondary">
                  {sentTabs.map((item) => (
                    <li key={item.id} className="truncate">
                      {item.title} — {item.url}
                    </li>
                  ))}
                </ul>
              )}
            </div>
          )}
        </div>
      )}

      {selectedTier === 'tier2-byoc' && (
        <div className="pt-2.5 border-t border-[var(--aether-border)] space-y-2.5">
          <div className="text-[11.5px] font-medium text-chrome-secondary">
            {t('sync.byocProviderLabel')}
          </div>
          <div className="grid grid-cols-2 sm:grid-cols-3 gap-2">
            {BYOC_PROVIDERS.map((prov) => {
              const active = byocProvider === prov.id;
              return (
                <button
                  key={prov.id}
                  type="button"
                  aria-pressed={active}
                  onClick={() => onByocProviderChange(prov.id)}
                  className={`flex items-center gap-1.5 px-3 py-2 rounded-r-lg text-[12px] font-medium transition-colors shadow-[var(--aether-shadow-rest)] ${
                    active
                      ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold'
                      : 'bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome'
                  }`}
                >
                  <Cloud className="w-3.5 h-3.5 shrink-0" />
                  <span className="truncate">{prov.label}</span>
                </button>
              );
            })}
          </div>

          {byocProvider === 'webdav' ? (
            <div className="space-y-2">
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                <input
                  type="url"
                  value={webdavUrl || byocPath}
                  onChange={(e) => {
                    setWebdavUrl(e.target.value);
                    onByocPathChange(e.target.value);
                  }}
                  placeholder="https://cloud.example.com/remote.php/dav/files/user/Aether"
                  aria-label="WebDAV HTTPS URL"
                  className="sm:col-span-2 px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
                />
                <input
                  type="text"
                  value={webdavUsername}
                  onChange={(e) => setWebdavUsername(e.target.value)}
                  placeholder="Username (for Basic auth)"
                  aria-label="WebDAV Username"
                  className="px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px]"
                />
                <input
                  type="password"
                  value={webdavPassword}
                  onChange={(e) => setWebdavPassword(e.target.value)}
                  placeholder={hasWebdavPassword ? 'Password saved (DPAPI)' : 'App password (Basic auth)'}
                  aria-label="WebDAV Password"
                  className="px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px]"
                />
                <input
                  type="password"
                  value={webdavToken}
                  onChange={(e) => setWebdavToken(e.target.value)}
                  placeholder={hasWebdavToken ? 'Bearer token saved (DPAPI)' : 'Bearer token (optional, overrides Basic)'}
                  aria-label="WebDAV Bearer Token"
                  className="sm:col-span-2 px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px]"
                />
              </div>
              <div className="flex flex-wrap gap-2">
                <button
                  type="button"
                  disabled={effectiveBusy}
                  onClick={() => void handleSaveWebDav()}
                  className="inline-flex items-center justify-center gap-1.5 px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-50"
                >
                  <Cloud className="w-3.5 h-3.5" />
                  {t('common.save')}
                </button>
                <button
                  type="button"
                  disabled={effectiveBusy || syncing}
                  onClick={onByocSyncNow}
                  className="inline-flex items-center justify-center gap-1.5 px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[12px] font-semibold hover:opacity-90 disabled:opacity-50"
                >
                  <RefreshCw
                    className={`w-3.5 h-3.5 ${busyAction === 'byoc-sync' ? 'animate-spin' : ''}`}
                  />
                  {t('sync.syncNowBtn')}
                </button>
              </div>
            </div>
          ) : (
            <div className="flex flex-col sm:flex-row gap-2">
              <input
                type="text"
                value={byocPath}
                onChange={(e) => onByocPathChange(e.target.value)}
                placeholder={
                  byocProvider === 's3'
                    ? 'https://bucket.example.com/aether-sync'
                    : 'C:\\Users\\...\\OneDrive\\Apps\\Aether'
                }
                aria-label={t('sync.byocProviderLabel')}
                className="flex-1 px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
              />
              {byocProvider !== 's3' && (
                <button
                  type="button"
                  disabled={effectiveBusy}
                  onClick={onPickByocFolder}
                  className="inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-r-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium text-chrome disabled:opacity-50"
                >
                  <FolderOpen className="w-3.5 h-3.5" />
                  {t('settings.browseFolder')}
                </button>
              )}
              <button
                type="button"
                disabled={effectiveBusy}
                onClick={onApplyByoc}
                className="inline-flex items-center justify-center gap-1.5 px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-50"
              >
                <Cloud className="w-3.5 h-3.5" />
                {t('common.save')}
              </button>
              {byocProvider !== 's3' && (
                <button
                  type="button"
                  disabled={effectiveBusy || syncing}
                  onClick={onByocSyncNow}
                  className="inline-flex items-center justify-center gap-1.5 px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[12px] font-semibold hover:opacity-90 disabled:opacity-50"
                >
                  <RefreshCw
                    className={`w-3.5 h-3.5 ${busyAction === 'byoc-sync' ? 'animate-spin' : ''}`}
                  />
                  {t('sync.syncNowBtn')}
                </button>
              )}
            </div>
          )}
        </div>
      )}
    </SettingCard>
  );
};
