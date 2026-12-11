import React, { useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { ExternalLink, Globe, Moon, Shield, Sparkles, Volume2, VolumeX } from 'lucide-react';
import type { Tab, Workspace } from '@shared/types';
import { useI18n } from '../i18n';
import { formatKB, getDisplayTabTitle, getHostname, isSafeChromeImageSrc } from '../utils/format';
import { getGroupColorHex } from '../utils/theme';
import { getLocalizedWorkspaceName } from './TabItem';

function renderInFloatingLayer(node: React.ReactNode): React.ReactNode {
  if (typeof document === 'undefined') return node;
  const host = document.getElementById('aether-floating-layer');
  return host ? createPortal(node, host) : node;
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
  const title = getDisplayTabTitle(tab, t);
  const host = getHostname(tab.url) || tab.url;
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
  }, [left, top, tab.id, title, host, measuredHeight]);

  const wsHex = workspace ? getGroupColorHex(workspace.color) : null;
  const showWs = workspace && workspace.id !== 'ws-default';

  return renderInFloatingLayer(
    <div
      ref={cardRef}
      data-aether-cutout="true"
      className="aether-pop-in surface-popover pointer-events-none fixed z-50 w-[268px] rounded-xl bg-chrome-surface border border-chrome-strong p-3 text-[11px] text-chrome space-y-2"
      style={{ left, top }}
    >
      <div className="flex items-start gap-2">
        <div className="w-4 h-4 mt-0.5 shrink-0 flex items-center justify-center">
          {tab.url.startsWith('aether://') ? (
            <Sparkles className="w-3.5 h-3.5 text-accent" />
          ) : isSafeChromeImageSrc(tab.favicon) ? (
            <img
              src={tab.favicon}
              alt=""
              className="w-3.5 h-3.5 rounded-sm object-contain"
              onError={(e) => {
                e.currentTarget.style.display = 'none';
              }}
            />
          ) : (
            <Globe className="w-3.5 h-3.5 text-accent" />
          )}
        </div>
        <div className="min-w-0 flex-1">
          <div className="font-semibold text-[12px] leading-snug line-clamp-2 break-words">
            {title}
          </div>
          {host && host !== title && (
            <div className="text-[10px] text-chrome-muted truncate mt-0.5">{host}</div>
          )}
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-1.5 pt-1 border-t border-chrome text-[10px] text-chrome-muted">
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
        ) : (
          <span className="tabular-nums">
            {t('tabs.ramUsage', { size: formatKB(tab.memoryKB) })}
          </span>
        )}

        {(tab.isAudible || tab.isMuted) && (
          <span
            className={`inline-flex items-center gap-1 ${
              tab.isMuted ? 'text-[var(--aether-danger-fg)]' : 'text-[var(--aether-success-fg)]'
            }`}
          >
            {tab.isMuted ? <VolumeX className="w-2.5 h-2.5" /> : <Volume2 className="w-2.5 h-2.5" />}
            {tab.isMuted ? t('tabs.stateMuted') : t('tabs.stateAudio')}
          </span>
        )}

        {isInSplit && (
          <span className="px-1.5 py-0.5 rounded bg-accent-soft text-accent font-medium">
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
    </div>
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
  if (!isDetaching) return null;

  const vw = typeof window !== 'undefined' ? window.innerWidth : 1280;
  const vh = typeof window !== 'undefined' ? window.innerHeight : 800;
  const cardW = 264;
  const cardH = 124;
  const left = Math.max(8, Math.min(clientX - 48, vw - cardW - 8));
  const top = Math.max(8, Math.min(clientY + 14, vh - cardH - 8));
  const title = getDisplayTabTitle(tab, t);
  const host = getHostname(tab.url) || tab.url;

  return renderInFloatingLayer(
    <div
      data-aether-cutout="true"
      className="surface-popover pointer-events-none fixed z-50 w-[264px] rounded-2xl overflow-hidden bg-chrome-surface border border-accent/70 text-[11px] text-chrome"
      style={{ left, top }}
    >
      {/* Mini Window Chrome Header */}
      <div className="flex items-center gap-2 px-2.5 py-2 bg-chrome-bg border-b border-chrome">
        <div className="flex items-center gap-1 shrink-0" aria-hidden="true">
          <span className="w-2 h-2 rounded-full bg-rose-400/80" />
          <span className="w-2 h-2 rounded-full bg-amber-400/80" />
          <span className="w-2 h-2 rounded-full bg-emerald-400/80" />
        </div>
        <div className="w-3.5 h-3.5 shrink-0 flex items-center justify-center">
          {tab.url.startsWith('aether://') ? (
            <Sparkles className="w-3 h-3 text-accent" />
          ) : isSafeChromeImageSrc(tab.favicon) ? (
            <img
              src={tab.favicon}
              alt=""
              className="w-3 h-3 rounded-sm object-contain"
              onError={(e) => {
                e.currentTarget.style.display = 'none';
              }}
            />
          ) : (
            <Globe className="w-3 h-3 text-accent" />
          )}
        </div>
        <span className="font-semibold text-[11px] truncate flex-1">{title}</span>
      </div>

      {/* Mini Viewport Preview */}
      <div className="relative px-3 py-2.5 bg-gradient-to-br from-[var(--aether-surface)] via-[var(--aether-bg)] to-[var(--aether-elevated)] space-y-2">
        {host && (
          <div className="flex items-center gap-1.5 px-2 py-1 rounded-md bg-chrome-bg/80 border border-chrome text-[10px] text-chrome-muted truncate">
            <Globe className="w-2.5 h-2.5 shrink-0 text-accent" />
            <span className="truncate">{host}</span>
          </div>
        )}
        <div className="flex items-center justify-between gap-2 pt-0.5">
          <div className="space-y-1 flex-1 opacity-40" aria-hidden="true">
            <div className="h-1.5 w-3/4 rounded-full bg-[var(--aether-border-strong)]" />
            <div className="h-1.5 w-1/2 rounded-full bg-[var(--aether-border)]" />
          </div>
          <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-accent-soft text-accent text-[10px] font-semibold shrink-0">
            <ExternalLink className="w-2.5 h-2.5" />
            {t('tabs.detachHint')}
          </span>
        </div>
      </div>
    </div>
  );
};
