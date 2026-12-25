import React, { useState } from 'react';
import { Check, Cloud, Copy, Eye, EyeOff, FolderOpen, Link2, RefreshCw, Send } from 'lucide-react';
import type { ByocProvider, SyncTier } from '@shared/types';
import { useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { clipboardAutoClear } from '../../../utils/clipboard';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import { loadClipboardTimeoutSecs } from '../../vault/vaultUtils';
import { Checkbox } from '../../Checkbox';
import { SettingCard } from '../SettingsPrimitives';
import { BYOC_PROVIDERS, type RelaySendTabItem } from './syncConstants';

export const SyncTierCard: React.FC<{
  compact: boolean;
  selectedTier: SyncTier;
  busyAction: string | null;
  syncing: boolean;
  relayUrl: string;
  relayAllowLoopback: boolean;
  pairingCode: string | null;
  pairingRoomId: string | null;
  pairingRoomToken: string | null;
  pairingMode: string | null;
  pairingExpiresAt: number | null;
  joinCodeInput: string;
  joinRoomIdInput: string;
  joinRoomTokenInput: string;
  sendTabUrl: string;
  sendTabTitle: string;
  sentTabs: RelaySendTabItem[];
  byocProvider: ByocProvider;
  byocPath: string;
  webdavUrl: string;
  webdavUsername: string;
  webdavPassword: string;
  webdavToken: string;
  hasWebdavPassword: boolean;
  hasWebdavToken: boolean;
  onSelectTier: (tier: SyncTier) => void;
  onRelayUrlChange: (value: string) => void;
  onRelayAllowLoopbackChange: (value: boolean) => void;
  onSaveRelay: () => void;
  onCreatePairing: () => void;
  onRelaySyncNow: () => void;
  onJoinCodeChange: (value: string) => void;
  onJoinRoomIdChange: (value: string) => void;
  onJoinRoomTokenChange: (value: string) => void;
  onJoinPairing: (e: React.FormEvent) => void;
  onSendTabUrlChange: (value: string) => void;
  onSendTabTitleChange: (value: string) => void;
  onSendTab: (e: React.FormEvent) => void;
  onPollSentTabs: () => void;
  onByocProviderChange: (provider: ByocProvider) => void;
  onByocPathChange: (path: string) => void;
  onWebdavUrlChange: (value: string) => void;
  onWebdavUsernameChange: (value: string) => void;
  onWebdavPasswordChange: (value: string) => void;
  onWebdavTokenChange: (value: string) => void;
  onPickByocFolder: () => void;
  onApplyByoc: () => void;
  onByocSyncNow: () => void;
}> = ({
  compact,
  selectedTier,
  busyAction,
  syncing,
  relayUrl,
  relayAllowLoopback,
  pairingCode,
  pairingRoomId,
  pairingRoomToken,
  pairingMode,
  pairingExpiresAt,
  joinCodeInput,
  joinRoomIdInput,
  joinRoomTokenInput,
  sendTabUrl,
  sendTabTitle,
  sentTabs,
  byocProvider,
  byocPath,
  webdavUrl,
  webdavUsername,
  webdavPassword,
  webdavToken,
  hasWebdavPassword,
  hasWebdavToken,
  onSelectTier,
  onRelayUrlChange,
  onRelayAllowLoopbackChange,
  onSaveRelay,
  onCreatePairing,
  onRelaySyncNow,
  onJoinCodeChange,
  onJoinRoomIdChange,
  onJoinRoomTokenChange,
  onJoinPairing,
  onSendTabUrlChange,
  onSendTabTitleChange,
  onSendTab,
  onPollSentTabs,
  onByocProviderChange,
  onByocPathChange,
  onWebdavUrlChange,
  onWebdavUsernameChange,
  onWebdavPasswordChange,
  onWebdavTokenChange,
  onPickByocFolder,
  onApplyByoc,
  onByocSyncNow,
}) => {
  const { t, lang } = useI18n();
  const { showToast } = useToast();
  const [revealRoomToken, setRevealRoomToken] = useState(false);
  const effectiveBusy = busyAction !== null;

  const handleCopyValue = async (value: string, label: string, isSecret: boolean) => {
    try {
      let ok = false;
      if (isSecret) {
        ok = await clipboardAutoClear(value, loadClipboardTimeoutSecs() * 1000);
      } else if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(value);
        ok = true;
      } else {
        ok = await clipboardAutoClear(value, 0);
      }
      if (ok) {
        showToast(t('sync.copiedValue', { label }), 'success');
      } else {
        showToast(t('common.actionFailed'), 'error');
      }
    } catch (err) {
      logIgnoredError('SyncTierCard.copyValue', err);
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const formattedExpiry = pairingExpiresAt
    ? new Intl.DateTimeFormat(lang, {
        hour: '2-digit',
        minute: '2-digit',
        second: '2-digit',
      }).format(new Date(pairingExpiresAt))
    : null;

  const tierOptions = [
    {
      id: 'tier1-spake2' as SyncTier,
      title: t('sync.tier1Title'),
      desc: t('sync.tier1Desc'),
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
              className={`flex flex-col gap-1 p-3 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-start transition-colors ${
                active
                  ? 'ring-2 ring-[var(--aether-tonal-indigo)]'
                  : 'hover:bg-[var(--aether-tonal-surface)]'
              }`}
            >
              <div className="flex items-center justify-between gap-1.5">
                <span
                  className={`text-caption font-semibold ${
                    active ? 'text-[var(--aether-tonal-indigo)]' : 'text-chrome'
                  }`}
                >
                  {tierOpt.title}
                </span>
                {active && (
                  <Check className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
                )}
              </div>
              <p className="text-micro text-chrome-muted leading-snug">{tierOpt.desc}</p>
            </button>
          );
        })}
      </div>

      {selectedTier === 'tier1-spake2' && (
        <div className="pt-2.5 border-t border-[var(--aether-border)] space-y-3">
          <div className="space-y-2">
            <label className="block space-y-1">
              <span className="text-caption font-medium text-chrome-secondary">
                {t('sync.relayUrlLabel')}
              </span>
              <div className="flex flex-col sm:flex-row gap-2">
                <input
                  type="url"
                  dir="ltr"
                  value={relayUrl}
                  onChange={(e) => onRelayUrlChange(e.target.value)}
                  placeholder={t('sync.relayUrlPlaceholder')}
                  aria-label={t('sync.relayUrlAria')}
                  className="aether-input flex-1 text-caption font-mono [unicode-bidi:isolate]"
                />
                <button
                  type="button"
                  disabled={effectiveBusy}
                  onClick={onSaveRelay}
                  className="aether-btn-secondary shrink-0"
                >
                  {t('common.save')}
                </button>
              </div>
            </label>
            <Checkbox
              checked={relayAllowLoopback}
              onChange={onRelayAllowLoopbackChange}
              label={t('sync.allowLoopbackHttp')}
            />
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                disabled={effectiveBusy}
                onClick={onCreatePairing}
                className="aether-btn-primary"
              >
                <Link2 className="w-3.5 h-3.5" />
                {t('sync.pairCreateBtn')}
              </button>
              {relayUrl.trim() && (
                <button
                  type="button"
                  disabled={effectiveBusy || syncing}
                  onClick={onRelaySyncNow}
                  className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-ae-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-caption font-semibold hover:opacity-90 disabled:opacity-50"
                >
                  <RefreshCw
                    className={`w-3.5 h-3.5 ${busyAction === 'run' || syncing ? 'animate-spin' : ''}`}
                  />
                  {t('sync.syncNowBtn')}
                </button>
              )}
            </div>
            {pairingCode && (
              <div
                data-testid="sync-pairing-code"
                className="inline-flex flex-wrap items-center gap-2 px-3 py-1 rounded-ae-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono text-body font-bold tracking-widest"
              >
                <span dir="ltr" className="break-all [unicode-bidi:isolate]">
                  {pairingCode}
                </span>
                <button
                  type="button"
                  aria-label={t('sync.pairCodeCopy')}
                  title={t('sync.pairCodeCopy')}
                  onClick={() => void handleCopyValue(pairingCode, t('sync.pairCodeLabel'), false)}
                  className="min-w-6 min-h-6 inline-flex items-center justify-center p-1 rounded-ae-sm hover:bg-[color-mix(in_srgb,var(--aether-tonal-on-teal-soft)_14%,transparent)] shrink-0"
                >
                  <Copy className="w-3.5 h-3.5" />
                </button>
                {formattedExpiry && (
                  <span className="text-micro font-sans font-normal tracking-normal opacity-85 shrink-0">
                    {t('sync.pairExpiresAt', { time: formattedExpiry })}
                  </span>
                )}
              </div>
            )}
          </div>

          {(pairingRoomId || pairingRoomToken || pairingMode) && (
            <div className="text-micro font-mono text-chrome-muted flex flex-col gap-1.5">
              <div className="flex flex-wrap items-center gap-3">
                {pairingRoomId && (
                  <span className="inline-flex items-center gap-1.5">
                    <span dir="ltr" className="[unicode-bidi:isolate]">
                      {t('sync.roomIdMeta', { id: pairingRoomId })}
                    </span>
                    <button
                      type="button"
                      aria-label={t('sync.roomIdCopy')}
                      title={t('sync.roomIdCopy')}
                      onClick={() =>
                        void handleCopyValue(pairingRoomId, t('sync.roomIdAria'), false)
                      }
                      className="min-w-6 min-h-6 inline-flex items-center justify-center p-0.5 rounded-ae-sm hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome"
                    >
                      <Copy className="w-3 h-3" />
                    </button>
                  </span>
                )}
                {pairingMode && (
                  <span>{t('sync.pairingModeMeta', { mode: pairingMode })}</span>
                )}
              </div>
              {pairingRoomToken && (
                <div className="flex flex-wrap items-center gap-1.5" data-testid="sync-pairing-room-token">
                  <span dir="ltr" className="break-all [unicode-bidi:isolate]">
                    {t('sync.roomTokenMeta', {
                      token: revealRoomToken ? pairingRoomToken : '••••••••••••',
                    })}
                  </span>
                  <button
                    type="button"
                    aria-label={revealRoomToken ? t('sync.roomTokenHide') : t('sync.roomTokenShow')}
                    title={revealRoomToken ? t('sync.roomTokenHide') : t('sync.roomTokenShow')}
                    onClick={() => setRevealRoomToken((v) => !v)}
                    className="min-w-6 min-h-6 inline-flex items-center justify-center p-0.5 rounded-ae-sm hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome"
                  >
                    {revealRoomToken ? <EyeOff className="w-3 h-3" /> : <Eye className="w-3 h-3" />}
                  </button>
                  <button
                    type="button"
                    aria-label={t('sync.roomTokenCopy')}
                    title={t('sync.roomTokenCopy')}
                    onClick={() =>
                      void handleCopyValue(pairingRoomToken, t('sync.roomTokenLabel'), true)
                    }
                    className="min-w-6 min-h-6 inline-flex items-center justify-center p-0.5 rounded-ae-sm hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome"
                  >
                    <Copy className="w-3 h-3" />
                  </button>
                </div>
              )}
            </div>
          )}

          <form onSubmit={onJoinPairing} className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            {relayUrl.trim() && (
              <>
                <input
                  type="text"
                  dir="ltr"
                  value={joinRoomIdInput}
                  onChange={(e) => onJoinRoomIdChange(e.target.value.trim())}
                  placeholder={t('sync.roomIdPlaceholder')}
                  aria-label={t('sync.roomIdAria')}
                  className="aether-input text-caption font-mono [unicode-bidi:isolate]"
                />
                <input
                  type="password"
                  dir="ltr"
                  autoComplete="off"
                  value={joinRoomTokenInput}
                  onChange={(e) => onJoinRoomTokenChange(e.target.value.trim())}
                  placeholder={t('sync.roomTokenPlaceholder')}
                  aria-label={t('sync.roomTokenAria')}
                  className="aether-input text-caption font-mono [unicode-bidi:isolate]"
                />
              </>
            )}
            <input
              type="text"
              dir="ltr"
              value={joinCodeInput}
              onChange={(e) => onJoinCodeChange(e.target.value)}
              placeholder={
                relayUrl.trim()
                  ? t('sync.pairJoinPlaceholder')
                  : t('sync.pairCodePlaceholder')
              }
              aria-label={t('sync.pairCodeLabel')}
              className="aether-input sm:col-span-2 text-body font-mono tracking-wider [unicode-bidi:isolate]"
            />
            <button
              type="submit"
              disabled={joinCodeInput.trim().length < 12 || effectiveBusy}
              className="aether-btn-secondary sm:col-span-2 justify-center"
            >
              <Link2 className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
              {t('sync.pairJoinBtn')}
            </button>
          </form>

          {relayUrl.trim() && (
            <div className="pt-2 border-t border-[var(--aether-border)] space-y-2">
              <div className="text-caption font-medium text-chrome-secondary">
                {t('sync.sendTabTitle')}
              </div>
              <form onSubmit={onSendTab} className="flex flex-col sm:flex-row gap-2">
                <input
                  type="url"
                  dir="ltr"
                  value={sendTabUrl}
                  onChange={(e) => onSendTabUrlChange(e.target.value)}
                  placeholder={t('sync.sendTabUrlPlaceholder')}
                  aria-label={t('sync.sendTabUrlAria')}
                  className="aether-input flex-1 text-caption font-mono [unicode-bidi:isolate]"
                />
                <input
                  type="text"
                  value={sendTabTitle}
                  onChange={(e) => onSendTabTitleChange(e.target.value)}
                  placeholder={t('sync.sendTabTitlePlaceholder')}
                  aria-label={t('sync.sendTabTitleAria')}
                  className="aether-input sm:w-44 text-caption"
                />
                <button
                  type="submit"
                  disabled={effectiveBusy || !sendTabUrl.trim()}
                  className="aether-btn-primary shrink-0"
                >
                  <Send className="w-3.5 h-3.5" />
                  {t('sync.sendTabBtn')}
                </button>
                <button
                  type="button"
                  disabled={effectiveBusy}
                  onClick={onPollSentTabs}
                  className="aether-btn-secondary shrink-0"
                >
                  <RefreshCw
                    className={`w-3.5 h-3.5 ${busyAction === 'poll-tabs' ? 'animate-spin' : ''}`}
                  />
                  {t('sync.sendTabInbox')}
                </button>
              </form>
              {sentTabs.length > 0 && (
                <ul className="space-y-1 text-caption font-mono text-chrome-secondary">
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
          <div className="text-caption font-medium text-chrome-secondary">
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
                  className={`flex items-center gap-1.5 px-3 py-2 rounded-ae-lg text-caption font-medium transition-colors shadow-ae-rest ${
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
                  dir="ltr"
                  value={webdavUrl || byocPath}
                  onChange={(e) => {
                    onWebdavUrlChange(e.target.value);
                    onByocPathChange(e.target.value);
                  }}
                  placeholder={t('sync.webdavUrlPlaceholder')}
                  aria-label={t('sync.webdavUrlAria')}
                  className="aether-input sm:col-span-2 text-caption font-mono [unicode-bidi:isolate]"
                />
                <input
                  type="text"
                  autoComplete="username"
                  value={webdavUsername}
                  onChange={(e) => onWebdavUsernameChange(e.target.value)}
                  placeholder={t('sync.webdavUsernamePlaceholder')}
                  aria-label={t('sync.webdavUsernameAria')}
                  className="aether-input text-caption"
                />
                <input
                  type="password"
                  autoComplete="current-password"
                  value={webdavPassword}
                  onChange={(e) => onWebdavPasswordChange(e.target.value)}
                  placeholder={
                    hasWebdavPassword
                      ? t('sync.webdavPasswordSaved')
                      : t('sync.webdavPasswordPlaceholder')
                  }
                  aria-label={t('sync.webdavPasswordAria')}
                  className="aether-input text-caption"
                />
                <input
                  type="password"
                  autoComplete="off"
                  value={webdavToken}
                  onChange={(e) => onWebdavTokenChange(e.target.value)}
                  placeholder={
                    hasWebdavToken
                      ? t('sync.webdavTokenSaved')
                      : t('sync.webdavTokenPlaceholder')
                  }
                  aria-label={t('sync.webdavTokenAria')}
                  className="aether-input sm:col-span-2 text-caption"
                />
              </div>
              <div className="flex flex-wrap gap-2">
                <button
                  type="button"
                  disabled={effectiveBusy}
                  onClick={onApplyByoc}
                  className="aether-btn-primary"
                >
                  <Cloud className="w-3.5 h-3.5" />
                  {t('common.save')}
                </button>
                <button
                  type="button"
                  disabled={effectiveBusy || syncing}
                  onClick={onByocSyncNow}
                  className="inline-flex items-center justify-center gap-1.5 px-3.5 py-1.5 rounded-ae-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-caption font-semibold hover:opacity-90 disabled:opacity-50"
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
                dir="ltr"
                value={byocPath}
                onChange={(e) => onByocPathChange(e.target.value)}
                placeholder={t('sync.byocPathPlaceholder')}
                aria-label={t('sync.byocProviderLabel')}
                className="aether-input flex-1 text-caption font-mono [unicode-bidi:isolate]"
              />
              <button
                type="button"
                disabled={effectiveBusy}
                onClick={onPickByocFolder}
                className="aether-btn-secondary shrink-0"
              >
                <FolderOpen className="w-3.5 h-3.5" />
                {t('settings.browseFolder')}
              </button>
              <button
                type="button"
                disabled={effectiveBusy}
                onClick={onApplyByoc}
                className="aether-btn-primary shrink-0"
              >
                <Cloud className="w-3.5 h-3.5" />
                {t('common.save')}
              </button>
              <button
                type="button"
                disabled={effectiveBusy || syncing}
                onClick={onByocSyncNow}
                className="inline-flex items-center justify-center gap-1.5 px-3.5 py-1.5 rounded-ae-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-caption font-semibold hover:opacity-90 disabled:opacity-50"
              >
                <RefreshCw
                  className={`w-3.5 h-3.5 ${busyAction === 'byoc-sync' ? 'animate-spin' : ''}`}
                />
                {t('sync.syncNowBtn')}
              </button>
            </div>
          )}
        </div>
      )}
    </SettingCard>
  );
};
