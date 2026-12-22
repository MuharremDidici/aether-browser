import React from 'react';
import { Headphones, Pause, Play, Volume2, VolumeX } from 'lucide-react';
import type { Tab } from '@shared/types';
import { useApi, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { getDisplayTabTitle, getHostname } from '../../../utils/format';
import { SiteFavicon } from '../SiteFavicon';

interface VerticalNowPlayingCardProps {
  nowPlayingTab: Tab;
  verticalTabsCollapsed: boolean;
  isNarrowWidth?: boolean;
  ecoReducedMotion?: boolean;
  isMediaPopoverOpen: boolean;
  onToggleMediaPopover: () => void;
  onActivateTab: (tabId: string) => void;
  onToggleMute: (tabId: string) => void;
}

export const VerticalNowPlayingCard: React.FC<VerticalNowPlayingCardProps> = React.memo(
  ({
    nowPlayingTab,
    verticalTabsCollapsed,
    isNarrowWidth = false,
    ecoReducedMotion = false,
    isMediaPopoverOpen,
    onToggleMediaPopover,
    onActivateTab,
    onToggleMute,
  }) => {
    const api = useApi();
    const { showToast } = useToast();
    const { t } = useI18n();
    const displayTitle = getDisplayTabTitle(nowPlayingTab, t);
    const controlBtnClass = isNarrowWidth ? 'w-6 h-6' : 'w-7 h-7';

    return (
      <div
        className={`border-t border-chrome shrink-0 ${
          verticalTabsCollapsed
            ? 'px-1.5 py-1.5 flex justify-center'
            : isNarrowWidth
              ? 'px-1.5 py-1.5'
              : 'px-2 py-1.5'
        }`}
      >
        {verticalTabsCollapsed ? (
          <button
            type="button"
            aria-label={t('media.title')}
            aria-expanded={isMediaPopoverOpen}
            title={`${displayTitle} — ${t('media.title')}`}
            onClick={onToggleMediaPopover}
            className="btn-ghost w-9 h-8 rounded-[10px] bg-accent-soft text-accent active:scale-[0.94] transition-[background-color,color,transform]"
          >
            <Headphones className="w-4 h-4" strokeWidth={1.75} />
          </button>
        ) : (
          <div className="surface-specular flex items-center gap-1.5 p-1.5 rounded-xl bg-[color-mix(in_srgb,var(--aether-tonal-surface-lowest)_92%,transparent)] border border-[color-mix(in_srgb,var(--aether-border)_86%,transparent)] shadow-[var(--aether-shadow-rest)]">
            <button
              type="button"
              onClick={() => onActivateTab(nowPlayingTab.id)}
              className="flex items-center gap-2 flex-1 min-w-0 text-start rounded-lg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
            >
              <SiteFavicon
                src={nowPlayingTab.favicon}
                url={nowPlayingTab.url}
                title={displayTitle}
                size="md"
                framed
                isLoading={nowPlayingTab.isLoading}
                reducedMotion={ecoReducedMotion}
              />
              <div className="min-w-0 flex-1">
                <div className="text-[11.5px] font-semibold leading-tight text-chrome truncate">
                  {displayTitle}
                </div>
                <div className="text-[11px] leading-tight text-chrome-muted truncate mt-0.5">
                  {nowPlayingTab.mediaPaused
                    ? t('controlCenter.mediaPaused')
                    : t('controlCenter.mediaPlaying')}
                  {!isNarrowWidth && ` · ${getHostname(nowPlayingTab.url)}`}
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
                className={`btn-ghost ${controlBtnClass} rounded-lg bg-accent-soft text-accent active:scale-[0.94] transition-[background-color,color,transform]`}
              >
                {nowPlayingTab.mediaPaused ? (
                  <Play className="w-3.5 h-3.5" strokeWidth={1.75} />
                ) : (
                  <Pause className="w-3.5 h-3.5" strokeWidth={1.75} />
                )}
              </button>
              <button
                type="button"
                aria-label={nowPlayingTab.isMuted ? t('media.unmute') : t('media.mute')}
                title={nowPlayingTab.isMuted ? t('media.unmute') : t('media.mute')}
                onClick={() => onToggleMute(nowPlayingTab.id)}
                className={`btn-ghost ${controlBtnClass} rounded-lg active:scale-[0.94] transition-[background-color,color,transform]`}
              >
                {nowPlayingTab.isMuted ? (
                  <VolumeX
                    className="w-3.5 h-3.5 text-[var(--aether-danger-fg)]"
                    strokeWidth={1.75}
                  />
                ) : (
                  <Volume2
                    className="w-3.5 h-3.5 text-[var(--aether-success-fg)]"
                    strokeWidth={1.75}
                  />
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
