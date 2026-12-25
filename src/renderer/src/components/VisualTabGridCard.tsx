import React, { useEffect, useState } from 'react';
import { Columns2, Moon, Shield, Volume2, VolumeX, X } from 'lucide-react';
import type { Tab, Workspace } from '@shared/types';
import { SiteFavicon } from './chrome/SiteFavicon';
import { formatKB, getDisplayTabTitle, getHostname, isSafeChromeImageSrc } from '../utils/format';
import { getGroupColorHex } from '../utils/theme';
import { getLocalizedWorkspaceName } from './TabItem';

const SWITCHER_CARD_CONTAINMENT: React.CSSProperties = {
  contentVisibility: 'auto',
  containIntrinsicSize: 'auto 116px',
};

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

export const SwitcherCardThumbnail: React.FC<{
  thumbnailUrl?: string;
  title: string;
}> = ({ thumbnailUrl, title }) => {
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [thumbnailUrl]);

  if (!isSafeTabThumbnailSrc(thumbnailUrl) || failed) {
    return null;
  }

  return (
    <div className="mt-2.5 w-full aspect-[16/10] rounded-ae-lg overflow-hidden border border-chrome bg-chrome-surface">
      <img
        src={thumbnailUrl}
        alt={title}
        loading="lazy"
        decoding="async"
        className="w-full h-full object-cover object-top"
        onError={() => setFailed(true)}
      />
    </div>
  );
};

export interface VisualTabGridCardProps {
  tab: Tab;
  ws: Workspace | undefined;
  selected: boolean;
  cardRef: (el: HTMLButtonElement | null) => void;
  t: (key: string) => string;
  onSelect: () => void;
  onActivate: () => void;
  onToggleMute: () => void;
  onToggleHibernate: () => void;
  onOpenSplit: () => void;
  onClose: () => void;
}

export const VisualTabGridCard: React.FC<VisualTabGridCardProps> = ({
  tab,
  ws,
  selected,
  cardRef,
  t,
  onSelect,
  onActivate,
  onToggleMute,
  onToggleHibernate,
  onOpenSplit,
  onClose,
}) => {
  const wsColor = ws ? getGroupColorHex(ws.color) : 'var(--aether-tonal-indigo)';
  const displayTitle = getDisplayTabTitle(tab, t);
  const host = getHostname(tab.url);
  const hasMemory = tab.isHibernated || tab.memoryKB > 0;
  const gridMemory = tab.isHibernated
    ? t('tabs.hibernated')
    : tab.memoryKB > 0
      ? formatKB(tab.memoryKB)
      : null;
  const memPct = Math.min(100, Math.max(4, Math.round((tab.memoryKB / (512 * 1024)) * 100)));

  return (
    <div
      style={SWITCHER_CARD_CONTAINMENT}
      onFocus={onSelect}
      onMouseEnter={onSelect}
      className={`relative surface-specular group flex flex-col justify-between p-3.5 rounded-ae-xl border overflow-hidden transition-[background-color,border-color,box-shadow] duration-ae-micro ease-ae-out ${
        selected
          ? 'bg-accent-soft border-accent shadow-ae-rest'
          : 'bg-chrome-bg border-chrome hover:border-chrome-strong hover:bg-chrome-elevated/60'
      } ${tab.isHibernated ? 'opacity-70' : ''}`}
    >
      <span
        aria-hidden="true"
        className="absolute top-0 inset-x-0 h-[2px]"
        style={{ backgroundColor: wsColor }}
      />

      <button
        ref={cardRef}
        type="button"
        tabIndex={selected ? 0 : -1}
        onClick={onActivate}
        className="w-full text-start cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent rounded-ae-md"
      >
        <div className="flex items-start gap-2.5 pt-0.5">
          <SiteFavicon url={tab.url} title={displayTitle} src={tab.favicon} size="md" framed />
          <div className="min-w-0 flex-1">
            <div className="text-body font-semibold truncate">{displayTitle}</div>
            <div className="text-micro text-chrome-muted truncate">{host || tab.url}</div>
          </div>
          {tab.isPrivate && (
            <span
              title={t('tabs.privateBadge')}
              className="inline-flex items-center px-1 py-0.5 rounded-ae-xs bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)] shrink-0"
            >
              <Shield className="w-3 h-3" />
            </span>
          )}
          {tab.isAudible && !tab.isMuted && (
            <Volume2 className="w-3.5 h-3.5 text-[var(--aether-success-fg)] shrink-0" />
          )}
          {tab.isMuted && (
            <VolumeX className="w-3.5 h-3.5 text-[var(--aether-danger-fg)] shrink-0" />
          )}
          {tab.isHibernated && (
            <Moon className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0" />
          )}
        </div>

        <SwitcherCardThumbnail thumbnailUrl={tab.thumbnailUrl} title={displayTitle} />

        {hasMemory && (
          <div className="mt-3 space-y-1.5">
            <div className="h-1 w-full rounded-full bg-chrome-elevated overflow-hidden">
              <div
                className="h-full w-full rounded-full origin-left rtl:origin-right transition-transform duration-ae-state ease-ae-out"
                style={{
                  transform: `scaleX(${(tab.isHibernated ? 4 : memPct) / 100})`,
                  backgroundColor: wsColor,
                  opacity: tab.isHibernated ? 0.35 : 0.85,
                }}
              />
            </div>
          </div>
        )}
      </button>

      <div className="flex items-center justify-between pt-1 mt-1.5 border-t border-chrome text-micro text-chrome-muted gap-1">
        <div className="flex items-center gap-1.5 min-w-0">
          <span className="w-2 h-2 rounded-full shrink-0" style={{ backgroundColor: wsColor }} />
          <span className="truncate">{getLocalizedWorkspaceName(ws, t)}</span>
          {gridMemory && (
            <>
              <span>·</span>
              <span className="tabular-nums shrink-0">{gridMemory}</span>
            </>
          )}
        </div>

        {selected && (
          <div className="flex items-center gap-0.5 opacity-85 group-hover:opacity-100 group-focus-within:opacity-100 focus-within:opacity-100 shrink-0">
            <button
              type="button"
              aria-label={tab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
              title={tab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
              onClick={(e) => {
                e.stopPropagation();
                onToggleMute();
              }}
              className="w-6 h-6 min-w-6 min-h-6 flex items-center justify-center rounded-ae-xs hover:bg-chrome-surface text-chrome-muted hover:text-chrome"
            >
              {tab.isMuted ? (
                <VolumeX className="w-3 h-3 text-[var(--aether-danger-fg)]" />
              ) : (
                <Volume2 className="w-3 h-3" />
              )}
            </button>
            <button
              type="button"
              aria-label={tab.isHibernated ? t('tabs.wake') : t('tabs.hibernate')}
              title={tab.isHibernated ? t('tabs.wake') : t('tabs.hibernate')}
              onClick={(e) => {
                e.stopPropagation();
                onToggleHibernate();
              }}
              className="w-6 h-6 min-w-6 min-h-6 flex items-center justify-center rounded-ae-xs hover:bg-chrome-surface text-[var(--aether-warning-fg)]"
            >
              <Moon className="w-3 h-3" />
            </button>
            <button
              type="button"
              aria-label={t('tabs.openSplit')}
              title={t('tabs.openSplit')}
              onClick={(e) => {
                e.stopPropagation();
                onOpenSplit();
              }}
              className="w-6 h-6 min-w-6 min-h-6 flex items-center justify-center rounded-ae-xs hover:bg-chrome-surface text-accent"
            >
              <Columns2 className="w-3 h-3" />
            </button>
            {!tab.isPinned && (
              <button
                type="button"
                aria-label={t('tabs.closeTab')}
                title={t('tabs.closeTab')}
                onClick={(e) => {
                  e.stopPropagation();
                  onClose();
                }}
                className="w-6 h-6 min-w-6 min-h-6 flex items-center justify-center rounded-ae-xs hover:bg-status-danger-bg text-status-danger-fg"
              >
                <X className="w-3 h-3" />
              </button>
            )}
          </div>
        )}
      </div>
    </div>
  );
};
