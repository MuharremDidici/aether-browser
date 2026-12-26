import React, { useEffect, useRef, useState } from 'react';
import { Plus, VenetianMask, X } from 'lucide-react';
import {
  useActiveTabMetaSelector,
  useApi,
  useOverlayActions,
  useTabSelector,
  useToast,
  useWorkspacesSelector,
  type TabSelectorState,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { AnchoredPopover } from '../AnchoredPopover';

interface PrivateTabsSummary {
  privateTabIds: string[];
  allTabsPrivate: boolean;
}

function selectPrivateTabsSummary(state: TabSelectorState): PrivateTabsSummary {
  const privateWorkspaceIds = new Set<string>();
  for (const ws of state.workspaces) {
    if (ws.isPrivate) privateWorkspaceIds.add(ws.id);
  }
  const privateTabIds: string[] = [];
  for (const tab of state.tabs) {
    if (tab.isPrivate || privateWorkspaceIds.has(tab.workspaceId)) {
      privateTabIds.push(tab.id);
    }
  }
  const allTabsPrivate =
    state.tabs.length === 0 || (privateTabIds.length > 0 && privateTabIds.length >= state.tabs.length);
  return { privateTabIds, allTabsPrivate };
}

function arePrivateTabsSummariesEqual(a: PrivateTabsSummary, b: PrivateTabsSummary): boolean {
  if (a === b) return true;
  if (a.allTabsPrivate !== b.allTabsPrivate) return false;
  if (a.privateTabIds.length !== b.privateTabIds.length) return false;
  for (let i = 0; i < a.privateTabIds.length; i += 1) {
    if (a.privateTabIds[i] !== b.privateTabIds[i]) return false;
  }
  return true;
}

export interface PrivateModeBadgeProps {
  variant?: 'default' | 'compact' | 'mini';
  align?: 'start' | 'end' | 'center';
  side?: 'bottom' | 'top';
  className?: string;
}

export const PrivateModeBadge: React.FC<PrivateModeBadgeProps> = React.memo(
  ({ variant = 'default', align = 'start', side = 'bottom', className = '' }) => {
    const api = useApi();
    const { activeWorkspace } = useWorkspacesSelector();
    const activeTab = useActiveTabMetaSelector();
    const { privateTabIds, allTabsPrivate } = useTabSelector(
      selectPrivateTabsSummary,
      arePrivateTabsSummariesEqual
    );
    const { focusOmnibox, registerDismissHandler } = useOverlayActions();
    const { showToast } = useToast();
    const { t } = useI18n();

    const [open, setOpen] = useState(false);
    const triggerRef = useRef<HTMLButtonElement>(null);

    const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);

    const privateTabCount = privateTabIds.length;
    const displayTabCount = privateTabCount > 0 ? privateTabCount : isPrivateMode ? 1 : 0;

    useEffect(() => {
      if (!isPrivateMode && open) {
        setOpen(false);
      }
    }, [isPrivateMode, open]);

    useEffect(() => {
      if (!registerDismissHandler) return;
      return registerDismissHandler(() => setOpen(false));
    }, [registerDismissHandler]);

    if (!isPrivateMode) return null;

    const badgeLabel = t('private.badge');
    const isCompact = variant === 'compact' || variant === 'mini';
    const isMini = variant === 'mini';

    const handleNewPrivateTab = async () => {
      setOpen(false);
      try {
        await api.tabs.create({ isPrivate: true, activate: true });
        focusOmnibox();
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    };

    const handleClosePrivateSession = async () => {
      setOpen(false);
      try {
        if (allTabsPrivate) {
          await api.window.close();
        } else if (privateTabIds.length > 0) {
          await api.tabs.closeMany(privateTabIds);
        }
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    };

    return (
      <>
        <button
          ref={triggerRef}
          type="button"
          data-private-mode-badge="true"
          aria-label={badgeLabel}
          aria-expanded={open}
          title={
            displayTabCount > 1
              ? `${badgeLabel} (${t('private.tabsCount', { count: displayTabCount })})`
              : badgeLabel
          }
          onClick={() => setOpen((prev) => !prev)}
          className={`app-no-drag inline-flex items-center justify-center rounded-full bg-[var(--aether-private-bg)] text-[var(--aether-private-fg)] border border-status-private-border hover:bg-[var(--aether-private-bg-hover)] transition-colors shrink-0 ${
            isMini
              ? 'w-5 h-5 p-0'
              : isCompact
                ? 'w-7 h-7 p-0'
                : 'gap-1.5 h-6 px-2.5 text-caption font-semibold'
          } ${className}`}
        >
          <VenetianMask className="w-3.5 h-3.5 text-[var(--aether-private-fg)] shrink-0" strokeWidth={1.75} />
          {!isCompact && (
            <>
              <span className="leading-none">{badgeLabel}</span>
              {privateTabCount > 1 && (
                <span
                  data-private-tab-count="true"
                  className="px-1.5 py-0.5 rounded-full bg-[var(--aether-private-badge-bg)] text-[var(--aether-private-fg)] text-micro font-bold tabular-nums leading-none"
                >
                  {privateTabCount}
                </span>
              )}
            </>
          )}
        </button>

        <AnchoredPopover
          isOpen={open}
          onClose={() => setOpen(false)}
          anchorRef={triggerRef}
          align={align}
          side={side}
          ariaLabel={t('newtab.privateBannerTitle')}
          size="sm"
          className="border border-status-private-border"
        >
          <div className="p-4 space-y-3.5 text-caption">
            <div className="flex items-start gap-3">
              <div className="w-10 h-10 rounded-full bg-[var(--aether-private-bg)] border border-status-private-border text-[var(--aether-private-fg)] flex items-center justify-center shrink-0">
                <VenetianMask className="w-5 h-5" strokeWidth={1.75} />
              </div>
              <div className="min-w-0 flex-1 space-y-1">
                <div className="text-body font-semibold text-chrome leading-tight">
                  {t('newtab.privateBannerTitle')}
                </div>
                <div className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-[var(--aether-private-bg)] text-[var(--aether-private-fg)] border border-status-private-border text-micro font-semibold tabular-nums">
                  {t('private.tabsCount', { count: displayTabCount })}
                </div>
              </div>
            </div>

            <p className="text-caption text-chrome-secondary leading-relaxed">
              {t('private.sessionDesc')}
            </p>

            <div className="flex flex-col gap-1.5 pt-1">
              <button
                type="button"
                onClick={() => void handleNewPrivateTab()}
                className="inline-flex items-center justify-center gap-1.5 w-full h-8 px-3 rounded-ae-xl bg-[var(--aether-private-bg)] hover:bg-[var(--aether-private-bg-hover)] border border-status-private-border text-[var(--aether-private-fg)] text-caption font-semibold transition-colors"
              >
                <Plus className="w-3.5 h-3.5" strokeWidth={1.75} />
                <span>{t('private.newPrivateTab')}</span>
              </button>
              <button
                type="button"
                onClick={() => void handleClosePrivateSession()}
                className="inline-flex items-center justify-center gap-1.5 w-full h-8 px-3 rounded-ae-xl bg-chrome-bg hover:bg-[var(--aether-danger-bg)] border border-chrome hover:border-status-danger-border text-chrome-secondary hover:text-[var(--aether-danger-fg)] text-caption font-medium transition-colors"
              >
                <X className="w-3.5 h-3.5" strokeWidth={1.75} />
                <span>{t('private.closePrivateSession')}</span>
              </button>
            </div>
          </div>
        </AnchoredPopover>
      </>
    );
  }
);

PrivateModeBadge.displayName = 'PrivateModeBadge';
