import React from 'react';
import { Copy, ExternalLink, FilterX, Globe, Trash2 } from 'lucide-react';
import type { HistoryEntry, Workspace } from '@shared/types';
import { formatTime, getHostname, isInternalUrl, isSafeChromeImageSrc } from '../../../utils/format';
import { getGroupColorHex } from '../../../utils/theme';
import { Checkbox } from '../../Checkbox';
import { getLocalizedWorkspaceName } from '../../TabItem';

interface HistoryEntryRowProps {
  item: HistoryEntry;
  compact: boolean;
  showWorkspaceBadge: boolean;
  workspace?: Workspace;
  isChecked: boolean;
  isConfirmingDomain: boolean;
  faviconFailed: boolean;
  lang: string;
  onToggleSelect: (id: string) => void;
  onOpenUrl: (url: string, background: boolean) => void;
  onFaviconError: (id: string) => void;
  onRequestDeleteDomain: (id: string) => void;
  onConfirmDeleteDomain: (host: string) => void;
  onCancelDeleteDomain: () => void;
  onCopyUrl: (url: string) => void;
  onDeleteEntry: (id: string) => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const HistoryEntryRow: React.FC<HistoryEntryRowProps> = React.memo(
  ({
    item,
    compact,
    showWorkspaceBadge,
    workspace,
    isChecked,
    isConfirmingDomain,
    faviconFailed,
    lang,
    onToggleSelect,
    onOpenUrl,
    onFaviconError,
    onRequestDeleteDomain,
    onConfirmDeleteDomain,
    onCancelDeleteDomain,
    onCopyUrl,
    onDeleteEntry,
    t,
  }) => {
    const host = isInternalUrl(item.url) ? '' : getHostname(item.url).toLowerCase();
    const showFavicon = isSafeChromeImageSrc(item.favicon) && !faviconFailed;

    return (
      <div
        className={`group flex items-center gap-2.5 px-3.5 py-2.5 rounded-ae-lg transition-colors ${
          isChecked
            ? 'bg-tonal-surface ring-2 ring-[var(--aether-tonal-indigo)]'
            : 'bg-tonal-surface-low hover:bg-tonal-surface'
        }`}
      >
        <Checkbox
          checked={isChecked}
          ariaLabel={`${t('history.selectEntry')}: ${item.title || item.url}`}
          onChange={() => onToggleSelect(item.id)}
        />
        <button
          type="button"
          onClick={(e) => onOpenUrl(item.url, e.ctrlKey || e.metaKey)}
          onAuxClick={(e) => {
            if (e.button === 1) {
              e.preventDefault();
              onOpenUrl(item.url, true);
            }
          }}
          className="flex-1 min-w-0 flex items-center gap-2.5 text-start cursor-pointer rounded-ae-lg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent-ring)]"
        >
          {showFavicon && item.favicon ? (
            <img
              src={item.favicon}
              alt=""
              className="w-4 h-4 rounded-ae-xs shrink-0 object-contain"
              onError={() => onFaviconError(item.id)}
            />
          ) : (
            <Globe className="w-4 h-4 text-chrome-muted shrink-0" />
          )}
          <div className="flex-1 min-w-0">
            <div className="text-body font-medium truncate">{item.title || item.url}</div>
            <div className="text-micro text-chrome-muted truncate">{item.url}</div>
          </div>
        </button>
        {showWorkspaceBadge && workspace && (
          <span className="flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-tonal-tile shadow-ae-rest text-micro text-chrome-muted shrink-0">
            <span
              className="w-1.5 h-1.5 rounded-full shrink-0"
              style={{ backgroundColor: getGroupColorHex(workspace.color) }}
            />
            {getLocalizedWorkspaceName(workspace, t)}
          </span>
        )}
        {item.visitCount > 1 && !compact && (
          <span className="px-2 py-0.5 rounded-full bg-tonal-tile shadow-ae-rest text-micro font-mono text-tonal-teal tabular-nums shrink-0">
            {item.visitCount}×
          </span>
        )}
        <span className="text-micro text-chrome-muted tabular-nums shrink-0">
          {formatTime(item.lastVisitedAt, lang, {
            hour: '2-digit',
            minute: '2-digit',
          })}
        </span>
        <div
          className={`flex items-center gap-0.5 shrink-0 ${
            isConfirmingDomain
              ? 'opacity-100'
              : 'opacity-70 sm:opacity-0 sm:group-hover:opacity-100 group-focus-within:opacity-100 focus-within:opacity-100'
          }`}
        >
          {host &&
            (isConfirmingDomain ? (
              <div
                className="inline-flex items-center gap-1 me-1"
                onClick={(e) => e.stopPropagation()}
              >
                <button
                  type="button"
                  onClick={() => onConfirmDeleteDomain(host)}
                  className="aether-btn-danger px-2 py-0.5 rounded-ae-md text-micro"
                >
                  {t('common.confirm')}
                </button>
                <button
                  type="button"
                  onClick={onCancelDeleteDomain}
                  className="aether-btn-secondary px-2 py-0.5 rounded-ae-md text-micro"
                >
                  {t('common.cancel')}
                </button>
              </div>
            ) : (
              <button
                type="button"
                aria-label={t('history.deleteDomain', { domain: host })}
                title={t('history.deleteDomain', { domain: host })}
                onClick={(e) => {
                  e.stopPropagation();
                  onRequestDeleteDomain(item.id);
                }}
                className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-status-danger-bg text-chrome-muted hover:text-status-danger-fg"
              >
                <FilterX className="w-3.5 h-3.5" />
              </button>
            ))}
          {!compact && (
            <>
              <button
                type="button"
                aria-label={t('bookmarks.openNewTab')}
                title={t('bookmarks.openNewTab')}
                onClick={(e) => {
                  e.stopPropagation();
                  onOpenUrl(item.url, true);
                }}
                className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
              >
                <ExternalLink className="w-3.5 h-3.5" />
              </button>
              <button
                type="button"
                aria-label={t('bookmarks.copyUrl')}
                title={t('bookmarks.copyUrl')}
                onClick={(e) => {
                  e.stopPropagation();
                  onCopyUrl(item.url);
                }}
                className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
              >
                <Copy className="w-3.5 h-3.5" />
              </button>
            </>
          )}
          <button
            type="button"
            aria-label={t('common.delete')}
            title={t('common.delete')}
            onClick={(e) => {
              e.stopPropagation();
              onDeleteEntry(item.id);
            }}
            className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-status-danger-bg text-chrome-muted hover:text-status-danger-fg"
          >
            <Trash2 className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>
    );
  }
);
HistoryEntryRow.displayName = 'HistoryEntryRow';
