import React, { useCallback, useEffect, useState } from 'react';
import {
  ExternalLink,
  Headphones,
  Pause,
  PictureInPicture2,
  Play,
  Volume2,
  VolumeX,
} from 'lucide-react';
import type { MediaSessionInfo } from '@shared/types';
import {
  useOverlay,
  useSettings,
  useTabs,
  useTelemetry,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { getHostname } from '../../utils/format';

export const MediaHubPopover: React.FC = () => {
  const { api } = useSettings();
  const { showToast } = useTelemetry();
  const { activePopover, setActivePopover } = useOverlay();
  const { tabs, activeWorkspaceId } = useTabs();
  const { t } = useI18n();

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
    action: 'play' | 'pause' | 'toggle' | 'mute' | 'unmute' | 'pip'
  ) => {
    try {
      await api.media.control(tabId, action);
      if (action === 'pip') {
        showToast(t('media.pip'), 'info');
      }
      await loadSessions();
    } catch {
      // ignore
    }
  };

  const handleJump = async (session: MediaSessionInfo) => {
    if (session.workspaceId && session.workspaceId !== activeWorkspaceId) {
      await api.workspaces.switch(session.workspaceId);
    }
    await api.tabs.activate(session.tabId);
    setActivePopover('none');
  };

  const handlePauseAll = async () => {
    await Promise.all(sessions.map((s) => api.media.control(s.tabId, 'pause').catch(() => {})));
    await loadSessions();
  };

  const handleMuteAll = async () => {
    await Promise.all(sessions.map((s) => api.media.control(s.tabId, 'mute').catch(() => {})));
    await loadSessions();
  };

  return (
    <div className="fixed inset-0 z-50" onClick={() => setActivePopover('none')}>
      <div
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
            <Headphones className="w-4 h-4 text-emerald-400" />
            <span className="text-[14px] font-semibold">{t('media.title')}</span>
            {sessions.length > 0 && (
              <span className="px-1.5 py-0.5 rounded-full bg-emerald-500/15 text-emerald-400 text-[10px] font-bold tabular-nums">
                {sessions.length}
              </span>
            )}
          </div>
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
                    <Volume2 className="w-4 h-4 text-emerald-400 shrink-0" />
                  )}
                  <div className="min-w-0 flex-1">
                    <div className="text-[12px] font-semibold truncate">{s.title}</div>
                    <div className="text-[10px] text-chrome-muted truncate font-mono">
                      {getHostname(s.url)}
                    </div>
                  </div>
                  <button
                    type="button"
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
                        <Play className="w-3.5 h-3.5 text-emerald-400" />
                        {t('media.play')}
                      </>
                    ) : (
                      <>
                        <Pause className="w-3.5 h-3.5 text-amber-400" />
                        {t('media.pause')}
                      </>
                    )}
                  </button>
                  <button
                    type="button"
                    onClick={() => handleControl(s.tabId, s.isMuted ? 'unmute' : 'mute')}
                    className="flex items-center justify-center gap-1 px-2.5 py-1.5 rounded-lg bg-chrome-surface border border-chrome hover:border-accent text-[11px]"
                    title={s.isMuted ? t('media.unmute') : t('media.mute')}
                  >
                    {s.isMuted ? (
                      <VolumeX className="w-3.5 h-3.5 text-rose-400" />
                    ) : (
                      <Volume2 className="w-3.5 h-3.5 text-emerald-400" />
                    )}
                  </button>
                  <button
                    type="button"
                    onClick={() => handleControl(s.tabId, 'pip')}
                    className="flex items-center justify-center gap-1 px-2.5 py-1.5 rounded-lg bg-accent-soft text-accent hover:opacity-90 text-[11px] font-medium"
                    title={t('media.pip')}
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
