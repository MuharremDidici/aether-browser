import React from 'react';
import { Globe, Headphones, Pause, Play, Volume2, VolumeX } from 'lucide-react';
import type { Tab } from '@shared/types';
import { useApi, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { getHostname } from '../../../utils/format';
import { SiteFavicon } from '../SiteFavicon';

interface VerticalNowPlayingCardProps {
  nowPlayingTab: Tab;
  verticalTabsCollapsed: boolean;
  isMediaPopoverOpen: boolean;
  onToggleMediaPopover: () => void;
  onActivateTab: (tabId: string) => void;
  onToggleMute: (tabId: string) => void;
}

export const VerticalNowPlayingCard: React.FC<VerticalNowPlayingCardProps> = React.memo(
  ({
    nowPlayingTab,
    verticalTabsCollapsed,
    isMediaPopoverOpen,
    onToggleMediaPopover,
    onActivateTab,
    onToggleMute,
  }) => {
    const api = useApi();
    const { showToast } = useToast();
    const { t } = useI18n();

    return (
      <div
        className={`border-t border-chrome ${
          verticalTabsCollapsed ? 'px-1.5 py-1.5 flex justify-center' : 'px-2 py-1.5'
        }`}
      >
        {verticalTabsCollapsed ? (
          <button
            type="button"
            aria-label={t('media.title')}
            aria-expanded={isMediaPopoverOpen}
            title={`${nowPlayingTab.title || nowPlayingTab.url} — ${t('media.title')}`}
            onClick={onToggleMediaPopover}
            className="btn-ghost w-9 h-8 bg-accent-soft text-accent"
          >
            <Headphones className="w-4 h-4" />
          </button>
        ) : (
          <div className="surface-specular flex items-center gap-2 p-2 rounded-xl bg-chrome-bg/90 border border-chrome">
            <button
              type="button"
              onClick={() => onActivateTab(nowPlayingTab.id)}
              className="flex items-center gap-2 flex-1 min-w-0 text-left"
            >
              <span className="w-7 h-7 rounded-lg bg-chrome-surface border border-chrome flex items-center justify-center shrink-0">
                <SiteFavicon
                  src={nowPlayingTab.favicon}
                  className="w-3.5 h-3.5 rounded-sm object-contain"
                  fallback={<Globe className="w-3.5 h-3.5 text-accent" />}
                />
              </span>
              <div className="min-w-0 flex-1">
                <div className="text-[11px] font-semibold text-chrome truncate">
                  {nowPlayingTab.title || nowPlayingTab.url}
                </div>
                <div className="text-[11px] text-chrome-muted truncate">
                  {nowPlayingTab.mediaPaused
                    ? t('controlCenter.mediaPaused')
                    : t('controlCenter.mediaPlaying')}{' '}
                  · {getHostname(nowPlayingTab.url)}
                </div>
              </div>
            </button>
            <div className="flex items-center gap-0.5 shrink-0">
              <button
                type="button"
                aria-label={nowPlayingTab.mediaPaused ? t('media.play') : t('media.pause')}
                title={nowPlayingTab.mediaPaused ? t('media.play') : t('media.pause')}
                onClick={() =>
                  void api.media
                    .control(nowPlayingTab.id, nowPlayingTab.mediaPaused ? 'play' : 'pause')
                    .catch(() => showToast(t('common.actionFailed'), 'error'))
                }
                className="btn-ghost w-7 h-7 bg-accent-soft text-accent"
              >
                {nowPlayingTab.mediaPaused ? (
                  <Play className="w-3.5 h-3.5" />
                ) : (
                  <Pause className="w-3.5 h-3.5" />
                )}
              </button>
              <button
                type="button"
                aria-label={nowPlayingTab.isMuted ? t('media.unmute') : t('media.mute')}
                title={nowPlayingTab.isMuted ? t('media.unmute') : t('media.mute')}
                onClick={() => onToggleMute(nowPlayingTab.id)}
                className="btn-ghost w-7 h-7"
              >
                {nowPlayingTab.isMuted ? (
                  <VolumeX className="w-3.5 h-3.5 text-[var(--aether-danger-fg)]" />
                ) : (
                  <Volume2 className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />
                )}
              </button>
            </div>
          </div>
        )}
      </div>
    );
  }
);
VerticalNowPlayingCard.displayName = 'VerticalNowPlayingCard';
