import React, { useEffect, useState } from 'react';
import {
  CornerUpLeft,
  ExternalLink,
  Globe,
  Headphones,
  Pause,
  PictureInPicture2,
  Play,
  Volume2,
  VolumeX,
} from 'lucide-react';
import type { MediaSessionInfo } from '@shared/types';
import {
  useApi,
  useOverlayCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { useMediaSessions } from '../../hooks/useMediaSessions';
import { getHostname, isSafeChromeImageSrc } from '../../utils/format';
import { AnchoredPopover } from '../AnchoredPopover';
import {
  ariaLabelButtonSelector,
  popoverTriggerSelector,
  usePopoverAnchorRect,
} from './usePopoverAnchor';

const MediaFavicon: React.FC<{ favicon?: string }> = ({ favicon }) => {
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [favicon]);

  if (isSafeChromeImageSrc(favicon) && !failed) {
    return (
      <img
        src={favicon}
        alt=""
        onError={() => setFailed(true)}
        className="w-4 h-4 rounded-sm shrink-0 object-contain"
      />
    );
  }
  return <Globe className="w-4 h-4 text-[var(--aether-success-fg)] shrink-0" />;
};

export interface MediaHubPopoverProps {
  onSelectTab?: (tabId: string) => void;
}

export const MediaHubPopover: React.FC<MediaHubPopoverProps> = ({ onSelectTab }) => {
  const api = useApi();
  const { showToast } = useToast();
  const { activePopover, setActivePopover } = useOverlayCore();
  const { activeWorkspaceId } = useTabsCore();
  const { t } = useI18n();

  const isOpen = activePopover === 'media';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    popoverTriggerSelector('media'),
    ariaLabelButtonSelector(t('media.title')),
    ariaLabelButtonSelector(t('controlCenter.title')),
  ]);

  const { sessions, loadSessions } = useMediaSessions(isOpen);

  if (!isOpen) return null;

  const handleControl = async (
    tabId: string,
    action: 'play' | 'pause' | 'toggle' | 'mute' | 'unmute' | 'pip',
    wasPip?: boolean
  ) => {
    try {
      const res = (await api.media.control(tabId, action)) as { ok: boolean; error?: string };
      if (res && res.ok === false) {
        showToast(res.error || t('common.actionFailed'), 'error');
        return;
      }
      if (action === 'pip') {
        showToast(wasPip ? t('media.pipExit') : t('media.pipEnter'), 'info');
      }
      await loadSessions();
    } catch (err) {
      showToast(
        err instanceof Error && err.message ? err.message : t('common.actionFailed'),
        'error'
      );
    }
  };

  const handleJump = async (session: MediaSessionInfo) => {
    try {
      if (session.workspaceId && session.workspaceId !== activeWorkspaceId) {
        await api.workspaces.switch(session.workspaceId);
      }
      if (onSelectTab) {
        onSelectTab(session.tabId);
      } else {
        await api.tabs.activate(session.tabId);
      }
      setActivePopover('none');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleReturnToTab = async (session: MediaSessionInfo, redockPip = true) => {
    try {
      if (redockPip && session.isPip && typeof api.media.redockPip === 'function') {
        await api.media.redockPip(session.tabId);
        if (onSelectTab) {
          onSelectTab(session.tabId);
        }
        setActivePopover('none');
        return;
      }
      if (session.workspaceId && session.workspaceId !== activeWorkspaceId) {
        await api.workspaces.switch(session.workspaceId);
      }
      if (redockPip && session.isPip) {
        await api.media.control(session.tabId, 'pip');
      }
      if (onSelectTab) {
        onSelectTab(session.tabId);
      } else {
        await api.tabs.activate(session.tabId);
      }
      setActivePopover('none');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handlePauseAll = async () => {
    const results = await Promise.allSettled(
      sessions.map((s) => api.media.control(s.tabId, 'pause'))
    );
    if (
      results.some(
        (r) =>
          r.status === 'rejected' ||
          (r.status === 'fulfilled' && (r.value as { ok?: boolean } | undefined)?.ok === false)
      )
    ) {
      showToast(t('common.actionFailed'), 'error');
    }
    await loadSessions();
  };

  const handleMuteAll = async () => {
    const results = await Promise.allSettled(
      sessions.map((s) => api.media.control(s.tabId, 'mute'))
    );
    if (
      results.some(
        (r) =>
          r.status === 'rejected' ||
          (r.status === 'fulfilled' && (r.value as { ok?: boolean } | undefined)?.ok === false)
      )
    ) {
      showToast(t('common.actionFailed'), 'error');
    }
    await loadSessions();
  };

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={() => setActivePopover('none')}
      ariaLabel={t('media.title')}
      anchorRect={anchorRect}
      align="end"
      widthClassName="w-[348px] max-w-[calc(100vw-16px)]"
      closeLabel={t('common.close')}
      icon={
        <div className="w-7 h-7 rounded-[10px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
          <Headphones className="w-3.5 h-3.5" />
        </div>
      }
      title={
        <span className="flex items-center gap-1.5">
          <span className="truncate">{t('media.title')}</span>
          {sessions.length > 0 && (
            <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono tabular-nums shrink-0">
              {sessions.length}
            </span>
          )}
        </span>
      }
    >
      <div className="p-3.5 space-y-2.5">
        {sessions.length > 1 && (
          <div className="grid grid-cols-2 gap-1.5">
            <button
              type="button"
              onClick={() => void handlePauseAll()}
              className="aether-btn-secondary py-1.5 px-2.5 text-[11px]"
            >
              <Pause className="w-3.5 h-3.5 text-chrome-muted" />
              <span className="truncate">{t('media.pauseAll')}</span>
            </button>
            <button
              type="button"
              onClick={() => void handleMuteAll()}
              className="aether-btn-secondary py-1.5 px-2.5 text-[11px]"
            >
              <VolumeX className="w-3.5 h-3.5 text-chrome-muted" />
              <span className="truncate">{t('media.muteAll')}</span>
            </button>
          </div>
        )}

        {sessions.length === 0 ? (
          <div className="py-8 px-4 text-center space-y-2">
            <div className="inline-flex items-center justify-center w-10 h-10 rounded-2xl bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[var(--aether-tonal-teal)] mx-auto">
              <Headphones className="w-5 h-5" />
            </div>
            <div className="text-[12.5px] font-semibold text-chrome">{t('media.empty')}</div>
            <div className="text-[11px] text-chrome-muted leading-snug">{t('media.emptyDesc')}</div>
          </div>
        ) : (
          <div className="space-y-2">
            {sessions.map((s) => (
              <div
                key={s.tabId}
                className="p-3 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] space-y-2.5 transition-colors"
              >
                <div className="flex items-center gap-2.5">
                  <span className="w-8 h-8 rounded-[10px] bg-[var(--aether-tonal-surface)] flex items-center justify-center shrink-0 relative">
                    <MediaFavicon favicon={s.favicon} />
                    {!s.isPaused && !s.isMuted && (
                      <span className="absolute -top-0.5 -right-0.5 w-2 h-2 rounded-full bg-[var(--aether-tonal-teal)] ring-2 ring-[var(--aether-tonal-surface-low)]" />
                    )}
                  </span>
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-1.5 min-w-0">
                      <span className="text-[12px] font-semibold truncate text-chrome">{s.title}</span>
                      {s.isPip && (
                        <span className="aether-badge bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shrink-0">
                          {t('media.pipActive')}
                        </span>
                      )}
                    </div>
                    <div className="text-[11px] text-chrome-muted truncate font-mono">
                      {getHostname(s.url)}
                    </div>
                  </div>
                  <button
                    type="button"
                    aria-label={`${t('omnibox.switchTab')}: ${s.title}`}
                    title={t('omnibox.switchTab')}
                    onClick={() => void handleJump(s)}
                    className="btn-ghost w-7 h-7 shrink-0"
                  >
                    <ExternalLink className="w-3.5 h-3.5" />
                  </button>
                </div>

                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => void handleControl(s.tabId, s.isPaused ? 'play' : 'pause')}
                    className="aether-btn-secondary flex-1 py-1.5 text-[11px] rounded-[10px]"
                  >
                    {s.isPaused ? (
                      <>
                        <Play className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
                        {t('media.play')}
                      </>
                    ) : (
                      <>
                        <Pause className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />
                        {t('media.pause')}
                      </>
                    )}
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleControl(s.tabId, s.isMuted ? 'unmute' : 'mute')}
                    aria-label={s.isMuted ? t('media.unmute') : t('media.mute')}
                    title={s.isMuted ? t('media.unmute') : t('media.mute')}
                    className="aether-btn-secondary px-2.5 py-1.5 text-[11px] rounded-[10px]"
                  >
                    {s.isMuted ? (
                      <VolumeX className="w-3.5 h-3.5 text-[var(--aether-danger-fg)]" />
                    ) : (
                      <Volume2 className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
                    )}
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleControl(s.tabId, 'pip', Boolean(s.isPip))}
                    aria-label={s.isPip ? t('media.pipExit') : t('media.pipEnter')}
                    aria-pressed={Boolean(s.isPip)}
                    title={s.isPip ? t('media.pipExit') : t('media.pipEnter')}
                    className={`inline-flex items-center justify-center gap-1 px-2.5 py-1.5 rounded-[10px] text-[11px] font-semibold transition-colors ${
                      s.isPip
                        ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                        : 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] hover:opacity-90'
                    }`}
                  >
                    <PictureInPicture2 className="w-3.5 h-3.5" />
                    {t('media.pipShort')}
                  </button>
                </div>

                {s.isPip && (
                  <button
                    type="button"
                    onClick={() => void handleReturnToTab(s, true)}
                    aria-label={`Return to Tab: ${s.title}`}
                    className="w-full inline-flex items-center justify-center gap-1.5 px-2.5 py-1.5 rounded-[10px] bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-[11px] font-semibold text-chrome transition-colors"
                  >
                    <CornerUpLeft className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
                    <span>Return to Tab</span>
                  </button>
                )}
              </div>
            ))}
          </div>
        )}
      </div>
    </AnchoredPopover>
  );
};
