import React from 'react';
import { createPortal } from 'react-dom';
import { ExternalLink, Globe, Moon, Shield, Sparkles, Volume2, VolumeX } from 'lucide-react';
import type { Tab, Workspace } from '@shared/types';
import { TAB_GROUP_COLORS } from '@shared/constants';
import { useI18n } from '../i18n';
import { formatKB, getHostname } from '../utils/format';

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
  const title = tab.title || (tab.url.startsWith('aether://') ? 'Aether' : tab.url) || t('tabs.newTab');
  const host = getHostname(tab.url) || tab.url;
  const vw = typeof window !== 'undefined' ? window.innerWidth : 1280;
  const vh = typeof window !== 'undefined' ? window.innerHeight : 800;

  const cardWidth = 264;
  let left = anchorRect.left;
  let top = anchorRect.bottom + 8;

  if (orientation === 'vertical') {
    left = anchorRect.right + 10;
    top = Math.max(8, Math.min(anchorRect.top, vh - 120));
    if (left + cardWidth > vw - 8) {
      left = Math.max(8, anchorRect.left - cardWidth - 10);
    }
  } else {
    left = Math.max(8, Math.min(anchorRect.left, vw - cardWidth - 8));
    top = Math.min(anchorRect.bottom + 6, vh - 120);
  }

  const wsHex = workspace ? TAB_GROUP_COLORS[workspace.color]?.hex ?? '#6366f1' : null;
  const showWs = workspace && workspace.id !== 'ws-default';

  return renderInFloatingLayer(
    <div
      data-aether-cutout="true"
      className="surface-popover pointer-events-none fixed z-50 w-[264px] rounded-xl bg-chrome-surface border border-chrome p-2.5 text-[11px] text-chrome space-y-1.5"
      style={{ left, top }}
    >
      <div className="flex items-start gap-2">
        <div className="w-4 h-4 mt-0.5 shrink-0 flex items-center justify-center">
          {tab.url.startsWith('aether://') ? (
            <Sparkles className="w-3.5 h-3.5 text-accent" />
          ) : tab.favicon ? (
            <img src={tab.favicon} alt="" className="w-3.5 h-3.5 rounded-sm object-contain" />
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
            Split
          </span>
        )}

        {showWs && wsHex && (
          <span className="inline-flex items-center gap-1 ml-auto">
            <span className="w-1.5 h-1.5 rounded-full" style={{ backgroundColor: wsHex }} />
            <span className="truncate max-w-[70px]">{workspace.name}</span>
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
  const left = Math.max(8, Math.min(clientX + 14, vw - 248));
  const top = Math.max(8, Math.min(clientY + 14, vh - 68));
  const title = tab.title || tab.url || t('tabs.newTab');

  return renderInFloatingLayer(
    <div
      data-aether-cutout="true"
      className="surface-popover pointer-events-none fixed z-50 w-60 rounded-xl bg-chrome-surface border border-accent px-3 py-2 text-[11px] text-chrome"
      style={{ left, top }}
    >
      <div className="flex items-center gap-2">
        <ExternalLink className="w-3.5 h-3.5 text-accent shrink-0" />
        <span className="font-semibold truncate flex-1">{title}</span>
      </div>
      <div className="text-[10px] text-accent mt-0.5 truncate">{t('tabs.detachHint')}</div>
    </div>
  );
};
