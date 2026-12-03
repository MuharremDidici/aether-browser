import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  ExternalLink,
  Headphones,
  Pause,
  PictureInPicture2,
  Play,
  Volume2,
  VolumeX,
  X,
} from 'lucide-react';
import type { MediaSessionInfo } from '@shared/types';
import {
  useOverlay,
  useSettings,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { useFocusTrap } from '../../hooks/useFocusTrap';
import { getHostname } from '../../utils/format';

export const MediaHubPopover: React.FC = () => {
  const { api } = useSettings();
  const { showToast } = useToast();
  const { activePopover, setActivePopover } = useOverlay();
  const { tabs, activeWorkspaceId } = useTabsCore();
  const { t } = useI18n();
  const dialogRef = useRef<HTMLDivElement>(null);

  useFocusTrap(activePopover === 'media', dialogRef, {
    onEscape: () => setActivePopover('none'),
  });

  const [sessions, setSessions] = useState<MediaSessionInfo[]>([]);

  const loadSessions = useCallback(async () => {
    try {
      const remote = await api.media.list();
      if (remote && remote.length > 0) {
        setSessions(remote);
        return;
      }
    } catch {
      // fallback to tabs snapshot
    }
    const local: MediaSessionInfo[] = tabs
      .filter((tab) => tab.isAudible || tab.isMuted || tab.mediaPaused)
      .map((tab) => ({
        tabId: tab.id,
        title: tab.title || tab.url,
        url: tab.url,
        favicon: tab.favicon,
        isAudible: tab.isAudible,
        isMuted: tab.isMuted,
        isPaused: Boolean(tab.mediaPaused),
        workspaceId: tab.workspaceId,
      }));
    setSessions(local);
  }, [api, tabs]);

  useEffect(() => {
    if (activePopover !== 'media') return;
    loadSessions();
  }, [activePopover, loadSessions]);

  if (activePopover !== 'media') return null;

  const handleControl = async (
    tabId: string,
    action: 'play' | 'pause' | 'toggle' | 'mute' | 'unmute' | 'pip',
    wasPip?: boolean
  ) => {
    try {
      await api.media.control(tabId, action);
      if (action === 'pip') {
        showToast(wasPip ? t('media.pipExit') : t('media.pipEnter'), 'info');
      }
      await loadSessions();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleJump = async (session: MediaSessionInfo) => {
    try {
      if (session.workspaceId && session.workspaceId !== activeWorkspaceId) {
        await api.workspaces.switch(session.workspaceId);
      }
      await api.tabs.activate(session.tabId);
      setActivePopover('none');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handlePauseAll = async () => {
    const results = await Promise.allSettled(
      sessions.map((s) => api.media.control(s.tabId, 'pause'))
    );
    if (results.some((r) => r.status === 'rejected')) {
      showToast(t('common.actionFailed'), 'error');
    }
    await loadSessions();
  };

  const handleMuteAll = async () => {
    const results = await Promise.allSettled(
      sessions.map((s) => api.media.control(s.tabId, 'mute'))
    );
    if (results.some((r) => r.status === 'rejected')) {
      showToast(t('common.actionFailed'), 'error');
    }
    await loadSessions();
  };

  return (
    <div className="fixed inset-0 z-50" onClick={() => setActivePopover('none')}>
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('media.title')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover fixed top-[calc(var(--aether-chrome-top)+2px)] right-2 sm:right-28 w-[340px] max-w-[calc(100vw-16px)] max-h-[75vh] overflow-y-auto rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Headphones className="w-4 h-4 text-[var(--aether-success-fg)]" />
            <span className="text-[14px] font-semibold">{t('media.title')}</span>
            {sessions.length > 0 && (
              <span className="px-1.5 py-0.5 rounded-full bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] text-[10px] font-bold tabular-nums">
                {sessions.length}
              </span>
            )}
          </div>
          <div className="flex items-center gap-1.5">
            {sessions.length > 1 && (
              <div className="flex items-center gap-1">
                <button
                  type="button"
                  onClick={handlePauseAll}
                  className="px-2 py-0.5 rounded-md bg-chrome-bg border border-chrome text-[10px] text-chrome-muted hover:text-chrome"
                >
                  {t('media.pauseAll')}
                </button>
                <button
                  type="button"
                  onClick={handleMuteAll}
                  className="px-2 py-0.5 rounded-md bg-chrome-bg border border-chrome text-[10px] text-chrome-muted hover:text-chrome"
                >
                  {t('media.muteAll')}
                </button>
              </div>
            )}
            <button
              type="button"
              aria-label={t('common.close')}
              onClick={() => setActivePopover('none')}
              className="btn-ghost w-7 h-7 shrink-0"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        {sessions.length === 0 ? (
          <div className="py-6 text-center text-[12px] text-chrome-muted">{t('media.empty')}</div>
        ) : (
          <div className="space-y-2">
            {sessions.map((s) => (
              <div
                key={s.tabId}
                className="p-2.5 rounded-xl bg-chrome-bg border border-chrome space-y-2"
              >
                <div className="flex items-center gap-2">
                  {s.favicon ? (
                    <img src={s.favicon} alt="" className="w-4 h-4 rounded-sm shrink-0" />
                  ) : (
                    <Volume2 className="w-4 h-4 text-[var(--aether-success-fg)] shrink-0" />
                  )}
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-1.5 min-w-0">
                      <span className="text-[12px] font-semibold truncate">{s.title}</span>
                      {s.isPip && (
                        <span className="px-1.5 py-0.5 rounded-full bg-accent text-[var(--aether-accent-fg)] text-[9px] font-semibold shrink-0">
                          {t('media.pipActive')}
                        </span>
                      )}
                    </div>
                    <div className="text-[10px] text-chrome-muted truncate font-mono">
                      {getHostname(s.url)}
                    </div>
                  </div>
                  <button
                    type="button"
                    aria-label={`${t('omnibox.switchTab')}: ${s.title}`}
                    title={t('omnibox.switchTab')}
                    onClick={() => handleJump(s)}
                    className="p-1.5 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome shrink-0"
                  >
                    <ExternalLink className="w-3.5 h-3.5" />
                  </button>
                </div>

                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => handleControl(s.tabId, s.isPaused ? 'play' : 'pause')}
                    className="flex-1 flex items-center justify-center gap-1 py-1.5 rounded-lg bg-chrome-surface border border-chrome hover:border-accent text-[11px] font-medium"
                  >
                    {s.isPaused ? (
                      <>
                        <Play className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />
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
                    onClick={() => handleControl(s.tabId, s.isMuted ? 'unmute' : 'mute')}
                    aria-label={s.isMuted ? t('media.unmute') : t('media.mute')}
                    className="flex items-center justify-center gap-1 px-2.5 py-1.5 rounded-lg bg-chrome-surface border border-chrome hover:border-accent text-[11px]"
                    title={s.isMuted ? t('media.unmute') : t('media.mute')}
                  >
                    {s.isMuted ? (
                      <VolumeX className="w-3.5 h-3.5 text-[var(--aether-danger-fg)]" />
                    ) : (
                      <Volume2 className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />
                    )}
                  </button>
                  <button
                    type="button"
                    onClick={() => handleControl(s.tabId, 'pip', Boolean(s.isPip))}
                    aria-label={s.isPip ? t('media.pipExit') : t('media.pipEnter')}
                    aria-pressed={Boolean(s.isPip)}
                    className={`flex items-center justify-center gap-1 px-2.5 py-1.5 rounded-lg text-[11px] font-medium transition-colors ${
                      s.isPip
                        ? 'bg-accent text-[var(--aether-accent-fg)]'
                        : 'bg-accent-soft text-accent hover:opacity-90'
                    }`}
                    title={s.isPip ? t('media.pipExit') : t('media.pipEnter')}
                  >
                    <PictureInPicture2 className="w-3.5 h-3.5" />
                    PiP
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
};
