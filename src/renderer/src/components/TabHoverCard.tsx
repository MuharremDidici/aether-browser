import React, { useContext, useLayoutEffect, useRef, useState } from 'react';
import { ExternalLink, Globe, Moon, Shield, Volume2, VolumeX } from 'lucide-react';
import type { Tab, Workspace } from '@shared/types';
import { TabMetricsContext, type TabMetricsMap } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { formatKB, getDisplayTabTitle, getHostname, isSafeChromeImageSrc } from '../utils/format';
import { getGroupColorHex } from '../utils/theme';
import { FloatingLayerPortal } from './FloatingLayerPortal';
import { getLocalizedWorkspaceName } from './TabItem';
import { SiteFavicon } from './chrome/SiteFavicon';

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
  const [failedThumbSrc, setFailedThumbSrc] = useState<string | null>(null);

  const title = getDisplayTabTitle(tab, t);
  const host = getHostname(tab.url) || tab.url;
  const thumbSrc = tab.thumbnailUrl;
  const showThumbnail = isSafeTabThumbnailSrc(thumbSrc) && failedThumbSrc !== thumbSrc;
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
        className="aether-pop-in surface-popover pointer-events-none fixed z-popover w-[268px] rounded-2xl overflow-hidden border border-chrome bg-[var(--aether-tonal-surface-low)] shadow-[var(--aether-shadow-popover)] text-[11px] text-chrome"
        style={{ left, top }}
      >
        {showThumbnail && (
          <div className="w-full aspect-[16/10] overflow-hidden border-b border-[var(--aether-border)] bg-[var(--aether-tonal-surface)]">
            <img
              src={thumbSrc}
              alt={title}
              loading="lazy"
              decoding="async"
              className="w-full h-full object-cover object-top"
              onError={() => setFailedThumbSrc(thumbSrc ?? null)}
            />
          </div>
        )}
        <div className="p-3 space-y-2.5">
          <div className="flex items-start gap-2.5">
            <div className="mt-0.5 shrink-0 flex items-center justify-center">
              <SiteFavicon
                src={tab.favicon}
                url={tab.url}
                title={title}
                size="md"
                framed
                isLoading={tab.isLoading}
                isHibernated={tab.isHibernated}
                isSuspended={tab.isSuspended}
              />
            </div>
            <div className="min-w-0 flex-1">
              <div className="font-display font-semibold text-[12.5px] leading-[1.35] tracking-[-0.01em] line-clamp-2 break-words text-chrome">
                {title}
              </div>
              {host && host !== title && (
                <div className="font-mono text-[11px] text-[var(--aether-tonal-teal)] truncate mt-0.5">
                  {host}
                </div>
              )}
            </div>
          </div>

          {hasFooterMeta && (
            <div className="flex flex-wrap items-center gap-1.5 pt-2 border-t border-[var(--aether-border)] text-[11px] text-chrome-muted">
              {tab.isPrivate && (
                <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md border border-[var(--aether-private-border)] bg-[var(--aether-private-bg)] text-[var(--aether-private-fg)] font-medium">
                  <Shield strokeWidth={1.75} className="w-2.5 h-2.5 shrink-0" />
                  {t('tabs.privateBadge')}
                </span>
              )}
              {tab.isHibernated ? (
                <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md bg-[var(--aether-tonal-surface-high)] text-[var(--aether-warning-fg)] font-medium">
                  <Moon strokeWidth={1.75} className="w-2.5 h-2.5 shrink-0" />
                  {t('tabs.hibernated')}
                </span>
              ) : tab.isSuspended ? (
                <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md bg-[var(--aether-tonal-surface-high)] text-[var(--aether-warning-fg)] font-medium">
                  <Moon strokeWidth={1.75} className="w-2.5 h-2.5 shrink-0" />
                  {t('eco.sleeping')}
                </span>
              ) : showRam ? (
                <span className="inline-flex items-center px-1.5 py-0.5 rounded-md bg-[var(--aether-tonal-surface-high)] font-mono tabular-nums text-chrome-secondary">
                  {t('tabs.ramUsage', { size: formatKB(liveMemoryKB) })}
                </span>
              ) : null}

              {(tab.isAudible || tab.isMuted) && (
                <span
                  className={`inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md font-medium ${
                    tab.isMuted
                      ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
                      : 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                  }`}
                >
                  {tab.isMuted ? (
                    <VolumeX strokeWidth={1.75} className="w-2.5 h-2.5 shrink-0" />
                  ) : (
                    <Volume2 strokeWidth={1.75} className="w-2.5 h-2.5 shrink-0" />
                  )}
                  {tab.isMuted ? t('tabs.stateMuted') : t('tabs.stateAudio')}
                </span>
              )}

              {isInSplit && (
                <span className="inline-flex items-center px-1.5 py-0.5 rounded-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-semibold">
                  {t('tabs.splitBadge')}
                </span>
              )}

              {showWs && wsHex && (
                <span className="inline-flex items-center gap-1.5 ml-auto px-1.5 py-0.5 rounded-md border border-[var(--aether-border)] bg-tonal-tile text-chrome-secondary font-medium">
                  <span className="w-1.5 h-1.5 rounded-full shrink-0" style={{ backgroundColor: wsHex }} />
                  <span className="truncate max-w-[80px]">{getLocalizedWorkspaceName(workspace, t)}</span>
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
        className="surface-popover pointer-events-none fixed z-popover w-[276px] rounded-2xl overflow-hidden border border-chrome bg-[var(--aether-tonal-surface-low)] ring-1 ring-[color-mix(in_srgb,var(--aether-tonal-indigo)_35%,transparent)] shadow-[var(--aether-shadow-popover)] text-[11px] text-chrome p-3 space-y-2.5"
        style={{ left, top }}
      >
        {/* Crisp Elevated Tab Preview Header */}
        <div className="flex items-start gap-2.5">
          <div className="w-8 h-8 rounded-xl bg-tonal-tile border border-chrome shadow-[var(--aether-shadow-rest)] flex items-center justify-center shrink-0">
            <SiteFavicon
              src={tab.favicon}
              url={tab.url}
              title={title}
              size="lg"
              framed={false}
              isLoading={tab.isLoading}
              isHibernated={tab.isHibernated}
              isSuspended={tab.isSuspended}
            />
          </div>
          <div className="min-w-0 flex-1 space-y-1">
            <div className="font-display font-semibold text-[12.5px] leading-[1.35] tracking-[-0.01em] line-clamp-2 break-words text-chrome">
              {title}
            </div>
            {host && (
              <div className="inline-flex items-center gap-1 max-w-full px-1.5 py-0.5 rounded-md border border-[var(--aether-border)] bg-tonal-tile shadow-[var(--aether-shadow-rest)] font-mono text-[11px] text-[var(--aether-tonal-teal)]">
                <Globe strokeWidth={1.75} className="w-2.5 h-2.5 shrink-0 text-[var(--aether-tonal-teal)]" />
                <span className="truncate">{host}</span>
              </div>
            )}
          </div>
        </div>

        {/* Real Tab Metadata Footer */}
        <div className="flex flex-wrap items-center justify-between gap-1.5 pt-2 border-t border-[var(--aether-border)] text-[11px] text-chrome-muted">
          <div className="flex flex-wrap items-center gap-1.5 min-w-0">
            {tab.isPrivate && (
              <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md border border-[var(--aether-private-border)] bg-[var(--aether-private-bg)] text-[var(--aether-private-fg)] font-medium">
                <Shield strokeWidth={1.75} className="w-2.5 h-2.5 shrink-0" />
                {t('tabs.privateBadge')}
              </span>
            )}
            {(tab.isAudible || tab.isMuted) && (
              <span
                className={`inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md font-medium ${
                  tab.isMuted
                    ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
                    : 'bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)]'
                }`}
              >
                {tab.isMuted ? (
                  <VolumeX strokeWidth={1.75} className="w-2.5 h-2.5 shrink-0" />
                ) : (
                  <Volume2 strokeWidth={1.75} className="w-2.5 h-2.5 shrink-0" />
                )}
                {tab.isMuted ? t('tabs.stateMuted') : t('tabs.stateAudio')}
              </span>
            )}
            {tab.isHibernated ? (
              <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md bg-[var(--aether-tonal-surface-high)] text-[var(--aether-warning-fg)] font-medium">
                <Moon strokeWidth={1.75} className="w-2.5 h-2.5 shrink-0" />
                {t('tabs.hibernated')}
              </span>
            ) : tab.isSuspended ? (
              <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md bg-[var(--aether-tonal-surface-high)] text-[var(--aether-warning-fg)] font-medium">
                <Moon strokeWidth={1.75} className="w-2.5 h-2.5 shrink-0" />
                {t('eco.sleeping')}
              </span>
            ) : !tab.url.startsWith('aether://') && liveMemoryKB > 0 ? (
              <span className="inline-flex items-center px-1.5 py-0.5 rounded-md border border-[var(--aether-border)] bg-tonal-tile shadow-[var(--aether-shadow-rest)] font-mono tabular-nums text-chrome-secondary">
                {t('tabs.ramUsage', { size: formatKB(liveMemoryKB) })}
              </span>
            ) : null}
          </div>

          <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold shrink-0 ml-auto">
            <ExternalLink strokeWidth={1.75} className="w-2.5 h-2.5 shrink-0" />
            {t('tabs.detachHint')}
          </span>
        </div>
      </div>
    </FloatingLayerPortal>
  );
};
