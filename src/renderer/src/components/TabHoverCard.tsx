import React, { useContext, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ExternalLink, Globe, Moon, Shield, Volume2, VolumeX } from 'lucide-react';
import type { Tab, Workspace } from '@shared/types';
import { TabMetricsContext, type TabMetricsMap } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { formatKB, getDisplayTabTitle, getHostname, isSafeChromeImageSrc } from '../utils/format';
import { getGroupColorHex } from '../utils/theme';
import { FloatingLayerPortal } from './FloatingLayerPortal';
import { getLocalizedWorkspaceName, renderInternalPageIcon } from './TabItem';

const EMPTY_TAB_METRICS: TabMetricsMap = {};

function useLiveTabMemoryKB(tab: Tab): number {
  const metrics = useContext(TabMetricsContext) ?? EMPTY_TAB_METRICS;
  const live = metrics[tab.id]?.memoryKb;
  return live !== undefined && live > 0 ? live : (tab.memoryKB ?? 0);
}

function isSafeTabThumbnailSrc(src?: string | null): src is string {
  if (typeof src !== 'string') return false;
  const trimmed = src.trim();
  if (!trimmed || /[\u0000-\u001f\u007f]/.test(trimmed)) return false;
  return (
    isSafeChromeImageSrc(trimmed) ||
    /^aether-chrome:\/\//i.test(trimmed) ||
    /^https:\/\/aether-chrome\.localhost\//i.test(trimmed)
  );
}

const TabPreviewFavicon: React.FC<{
  url: string;
  favicon?: string;
  sizeClassName?: string;
}> = ({ url, favicon, sizeClassName = 'w-3.5 h-3.5' }) => {
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [favicon]);

  if (url.startsWith('aether://')) {
    return renderInternalPageIcon(url, `${sizeClassName} text-accent`);
  }
  if (isSafeChromeImageSrc(favicon) && !failed) {
    return (
      <img
        src={favicon}
        alt=""
        className={`${sizeClassName} rounded-sm object-contain`}
        onError={() => setFailed(true)}
      />
    );
  }
  return <Globe className={`${sizeClassName} text-accent`} />;
};

interface TabHoverCardProps {
  tab: Tab;
  anchorRect: DOMRect;
  orientation: 'horizontal' | 'vertical';
  workspace?: Workspace | null;
  isInSplit: boolean;
}

export const TabHoverCard: React.FC<TabHoverCardProps> = ({
  tab,
  anchorRect,
  orientation,
  workspace,
  isInSplit,
}) => {
  const { t } = useI18n();
  const cardRef = useRef<HTMLDivElement>(null);
  const [measuredHeight, setMeasuredHeight] = useState(96);
  const [thumbFailed, setThumbFailed] = useState(false);

  useEffect(() => {
    setThumbFailed(false);
  }, [tab.thumbnailUrl]);

  const title = getDisplayTabTitle(tab, t);
  const host = getHostname(tab.url) || tab.url;
  const showThumbnail = isSafeTabThumbnailSrc(tab.thumbnailUrl) && !thumbFailed;
  const vw = typeof window !== 'undefined' ? window.innerWidth : 1280;
  const vh = typeof window !== 'undefined' ? window.innerHeight : 800;

  const cardWidth = 268;
  let left = anchorRect.left;
  let top = anchorRect.bottom + 8;

  if (orientation === 'vertical') {
    left = anchorRect.right + 10;
    top = Math.max(8, Math.min(anchorRect.top, vh - measuredHeight - 8));
    if (left + cardWidth > vw - 8) {
      left = Math.max(8, anchorRect.left - cardWidth - 10);
    }
  } else {
    left = Math.max(8, Math.min(anchorRect.left, vw - cardWidth - 8));
    top = Math.max(8, Math.min(anchorRect.bottom + 6, vh - measuredHeight - 8));
  }

  useLayoutEffect(() => {
    const el = cardRef.current;
    if (el) {
      const h = Math.ceil(el.getBoundingClientRect().height);
      if (h > 0 && Math.abs(h - measuredHeight) > 1) {
        setMeasuredHeight(h);
      }
    }
    if (typeof window !== 'undefined') {
      window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
    }
  }, [left, top, tab.id, title, host, measuredHeight, showThumbnail, tab.thumbnailUrl]);

  const wsHex = workspace ? getGroupColorHex(workspace.color) : null;
  const showWs = workspace && workspace.id !== 'ws-default';
  const isInternalPage = tab.url.startsWith('aether://');
  const liveMemoryKB = useLiveTabMemoryKB(tab);
  const showRam = !isInternalPage && !tab.isHibernated && !tab.isSuspended && liveMemoryKB > 0;
  const hasFooterMeta =
    tab.isPrivate ||
    tab.isHibernated ||
    tab.isSuspended ||
    showRam ||
    tab.isAudible ||
    tab.isMuted ||
    isInSplit ||
    Boolean(showWs && wsHex);

  return (
    <FloatingLayerPortal>
      <div
        ref={cardRef}
        data-aether-cutout="true"
        className="aether-pop-in surface-popover pointer-events-none fixed z-50 w-[268px] rounded-2xl overflow-hidden bg-[var(--aether-tonal-surface-low)] text-[11px] text-chrome"
        style={{ left, top }}
      >
        {showThumbnail && (
          <div className="w-full aspect-[16/10] overflow-hidden border-b border-[var(--aether-tonal-surface-high)] bg-[var(--aether-tonal-surface)]">
            <img
              src={tab.thumbnailUrl}
              alt={title}
              className="w-full h-full object-cover object-top"
              onError={() => setThumbFailed(true)}
            />
          </div>
        )}
        <div className="p-3 space-y-2">
          <div className="flex items-start gap-2">
            <div className="w-4 h-4 mt-0.5 shrink-0 flex items-center justify-center">
              <TabPreviewFavicon url={tab.url} favicon={tab.favicon} />
            </div>
            <div className="min-w-0 flex-1">
              <div className="font-display font-semibold text-[12.5px] leading-snug line-clamp-2 break-words">
                {title}
              </div>
              {host && host !== title && (
                <div className="font-mono text-[11px] text-[var(--aether-tonal-teal)] truncate mt-0.5">{host}</div>
              )}
            </div>
          </div>

          {hasFooterMeta && (
            <div className="flex flex-wrap items-center gap-1.5 pt-1.5 border-t border-[var(--aether-tonal-surface-high)] text-[11px] text-chrome-muted">
              {tab.isPrivate && (
                <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)] font-medium">
                  <Shield className="w-2.5 h-2.5" />
                  {t('tabs.privateBadge')}
                </span>
              )}
              {tab.isHibernated ? (
                <span className="inline-flex items-center gap-1 text-[var(--aether-warning-fg)] font-medium">
                  <Moon className="w-2.5 h-2.5" />
                  {t('tabs.hibernated')}
                </span>
              ) : tab.isSuspended ? (
                <span className="inline-flex items-center gap-1 text-[var(--aether-warning-fg)]">
                  <Moon className="w-2.5 h-2.5" />
                  {t('eco.sleeping')}
                </span>
              ) : showRam ? (
                <span className="font-mono tabular-nums">
                  {t('tabs.ramUsage', { size: formatKB(liveMemoryKB) })}
                </span>
              ) : null}

              {(tab.isAudible || tab.isMuted) && (
                <span
                  className={`inline-flex items-center gap-1 ${
                    tab.isMuted ? 'text-[var(--aether-danger-fg)]' : 'text-[var(--aether-tonal-teal)]'
                  }`}
                >
                  {tab.isMuted ? <VolumeX className="w-2.5 h-2.5" /> : <Volume2 className="w-2.5 h-2.5" />}
                  {tab.isMuted ? t('tabs.stateMuted') : t('tabs.stateAudio')}
                </span>
              )}

              {isInSplit && (
                <span className="px-1.5 py-0.5 rounded-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-medium">
                  {t('tabs.splitBadge')}
                </span>
              )}

              {showWs && wsHex && (
                <span className="inline-flex items-center gap-1 ml-auto">
                  <span className="w-1.5 h-1.5 rounded-full" style={{ backgroundColor: wsHex }} />
                  <span className="truncate max-w-[70px]">{getLocalizedWorkspaceName(workspace, t)}</span>
                </span>
              )}
            </div>
          )}
        </div>
      </div>
    </FloatingLayerPortal>
  );
};

interface TabDragGhostProps {
  tab: Tab;
  clientX: number;
  clientY: number;
  isDetaching: boolean;
}

export const TabDragGhost: React.FC<TabDragGhostProps> = ({
  tab,
  clientX,
  clientY,
  isDetaching,
}) => {
  const { t } = useI18n();
  const liveMemoryKB = useLiveTabMemoryKB(tab);
  if (!isDetaching) return null;

  const vw = typeof window !== 'undefined' ? window.innerWidth : 1280;
  const vh = typeof window !== 'undefined' ? window.innerHeight : 800;
  const cardW = 276;
  const cardH = 128;
  const left = Math.max(8, Math.min(clientX - 48, vw - cardW - 8));
  const top = Math.max(8, Math.min(clientY + 14, vh - cardH - 8));
  const title = getDisplayTabTitle(tab, t);
  const host = getHostname(tab.url) || tab.url;

  return (
    <FloatingLayerPortal>
      <div
        data-aether-cutout="true"
        className="surface-popover pointer-events-none fixed z-50 w-[276px] rounded-2xl overflow-hidden bg-[var(--aether-tonal-surface-low)] ring-1 ring-[var(--aether-tonal-indigo)]/35 shadow-lg text-[11px] text-chrome p-3 space-y-2.5"
        style={{ left, top }}
      >
        {/* Crisp Elevated Tab Preview Header */}
        <div className="flex items-start gap-2.5">
          <div className="w-7 h-7 rounded-xl bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] flex items-center justify-center shrink-0">
            <TabPreviewFavicon url={tab.url} favicon={tab.favicon} sizeClassName="w-4 h-4" />
          </div>
          <div className="min-w-0 flex-1 space-y-1">
            <div className="font-display font-semibold text-[12px] leading-snug line-clamp-2 break-words text-chrome">
              {title}
            </div>
            {host && (
              <div className="inline-flex items-center gap-1 max-w-full px-1.5 py-0.5 rounded-md bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] font-mono text-[11px] text-[var(--aether-tonal-teal)]">
                <Globe className="w-2.5 h-2.5 shrink-0 text-[var(--aether-tonal-teal)]" />
                <span className="truncate">{host}</span>
              </div>
            )}
          </div>
        </div>

        {/* Real Tab Metadata Footer */}
        <div className="flex flex-wrap items-center justify-between gap-1.5 pt-2 border-t border-[var(--aether-tonal-surface-high)] text-[11px] text-chrome-muted">
          <div className="flex flex-wrap items-center gap-1.5 min-w-0">
            {tab.isPrivate && (
              <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)] font-medium">
                <Shield className="w-2.5 h-2.5" />
                {t('tabs.privateBadge')}
              </span>
            )}
            {(tab.isAudible || tab.isMuted) && (
              <span
                className={`inline-flex items-center gap-1 px-1.5 py-0.5 rounded ${
                  tab.isMuted
                    ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
                    : 'bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)]'
                }`}
              >
                {tab.isMuted ? <VolumeX className="w-2.5 h-2.5" /> : <Volume2 className="w-2.5 h-2.5" />}
                {tab.isMuted ? t('tabs.stateMuted') : t('tabs.stateAudio')}
              </span>
            )}
            {tab.isHibernated ? (
              <span className="inline-flex items-center gap-1 text-[var(--aether-warning-fg)] font-medium">
                <Moon className="w-2.5 h-2.5" />
                {t('tabs.hibernated')}
              </span>
            ) : tab.isSuspended ? (
              <span className="inline-flex items-center gap-1 text-[var(--aether-warning-fg)]">
                <Moon className="w-2.5 h-2.5" />
                {t('eco.sleeping')}
              </span>
            ) : !tab.url.startsWith('aether://') && liveMemoryKB > 0 ? (
              <span className="inline-flex items-center px-1.5 py-0.5 rounded-md bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] font-mono tabular-nums">
                {t('tabs.ramUsage', { size: formatKB(liveMemoryKB) })}
              </span>
            ) : null}
          </div>

          <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold shrink-0 ml-auto">
            <ExternalLink className="w-2.5 h-2.5" />
            {t('tabs.detachHint')}
          </span>
        </div>
      </div>
    </FloatingLayerPortal>
  );
};
