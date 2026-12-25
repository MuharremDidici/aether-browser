import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Trash2, Ungroup } from 'lucide-react';
import { TAB_GROUP_COLORS } from '@shared/constants';
import type { TabGroup, TabGroupColor } from '@shared/types';
import { useApi, useOverlayActions, useTabsList, useToast } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { useModalInert } from '../hooks/useModalInert';
import { getGroupColorHex } from '../utils/theme';
import { GROUP_COLOR_I18N_KEYS } from '../utils/workspace';
import { FloatingLayerPortal } from './FloatingLayerPortal';

export interface GroupContextMenuState {
  group: TabGroup;
  x: number;
  y: number;
}

export const TabGroupContextMenu: React.FC<{
  state: GroupContextMenuState | null;
  onClose: () => void;
}> = ({ state, onClose }) => {
  const api = useApi();
  const { workspaceTabs } = useTabsList();
  const { registerDismissHandler } = useOverlayActions();
  const { showToast } = useToast();
  const { t } = useI18n();
  const menuRef = useRef<HTMLDivElement>(null);
  const [nameDraft, setNameDraft] = useState('');
  const [confirmCloseGroup, setConfirmCloseGroup] = useState(false);
  const [clampedPos, setClampedPos] = useState<{ left: number; top: number } | null>(null);

  useFocusTrap(Boolean(state), menuRef, { onEscape: onClose });
  useModalInert(Boolean(state), menuRef);

  useEffect(() => {
    if (!registerDismissHandler) return;
    return registerDismissHandler(onClose);
  }, [registerDismissHandler, onClose]);

  useEffect(() => {
    if (state) {
      setNameDraft(state.group.name);
      setConfirmCloseGroup(false);
      setClampedPos(null);
    }
  }, [state]);

  useLayoutEffect(() => {
    if (!state || !menuRef.current) return;
    const r = menuRef.current.getBoundingClientRect();
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    setClampedPos({
      left: Math.max(8, Math.min(state.x, vw - r.width - 8)),
      top: Math.max(8, Math.min(state.y, vh - r.height - 8)),
    });
  }, [state, confirmCloseGroup]);

  if (!state) return null;

  const { group } = state;
  const groupTabs = workspaceTabs.filter((tab) => tab.groupId === group.id);
  const closableIds = groupTabs.filter((x) => !x.isPinned).map((x) => x.id);

  const handleRename = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = nameDraft.trim();
    if (!trimmed) return;
    try {
      await api.groups.update(group.id, { name: trimmed });
      onClose();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleRecolor = async (color: TabGroupColor) => {
    try {
      await api.groups.update(group.id, { color });
      onClose();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleUngroup = async () => {
    try {
      await api.groups.delete(group.id);
      onClose();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleCloseGroup = async () => {
    try {
      if (closableIds.length > 0) {
        await api.tabs.closeMany(closableIds);
      }
      await api.groups.delete(group.id);
      onClose();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const left = clampedPos?.left ?? Math.max(8, Math.min(state.x, window.innerWidth - 248));
  const top = clampedPos?.top ?? Math.max(8, Math.min(state.y, window.innerHeight - 240));

  return (
    <FloatingLayerPortal>
      <div
        className="fixed inset-0 z-popover"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        onClose();
      }}
    >
      <div
        ref={menuRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-label={group.name}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        style={{ left, top }}
        onClick={(e) => e.stopPropagation()}
        className="surface-popover fixed w-56 rounded-ae-2xl bg-[var(--aether-tonal-surface-low)] p-3 text-caption text-chrome space-y-2.5"
      >
        <form onSubmit={(e) => void handleRename(e)} className="space-y-1.5">
          <div className="text-micro font-semibold text-chrome-secondary">
            {t('tabs.tabGroup')}
          </div>
          <div className="flex items-center gap-1.5">
            <input
              autoFocus
              value={nameDraft}
              onChange={(e) => setNameDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Escape') {
                  e.preventDefault();
                  e.stopPropagation();
                  onClose();
                }
              }}
              placeholder={t('tabs.groupNamePlaceholder')}
              aria-label={t('tabs.groupNamePlaceholder')}
              className="flex-1 min-w-0 px-2.5 py-1 rounded-ae-xl bg-tonal-tile shadow-ae-rest text-caption text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-tonal-indigo)]"
            />
            <button
              type="submit"
              className="aether-btn-primary px-2.5 py-1 rounded-ae-xl text-micro shrink-0"
            >
              {t('common.save')}
            </button>
          </div>
        </form>

        <div className="flex items-center gap-0.5 flex-wrap">
          {(Object.keys(TAB_GROUP_COLORS) as TabGroupColor[]).map((c) => {
            const hex = getGroupColorHex(c);
            const label = t(GROUP_COLOR_I18N_KEYS[c]) || TAB_GROUP_COLORS[c]?.label || c;
            return (
              <button
                key={c}
                type="button"
                aria-label={label}
                aria-pressed={group.color === c}
                title={label}
                onClick={() => void handleRecolor(c)}
                className="w-6 h-6 min-w-6 min-h-6 flex items-center justify-center rounded-full focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
              >
                <span
                  aria-hidden="true"
                  className={`w-4 h-4 rounded-full transition-transform ${
                    group.color === c ? 'ring-2 ring-[var(--aether-text)] scale-110' : 'hover:scale-110'
                  }`}
                  style={{ backgroundColor: hex }}
                />
              </button>
            );
          })}
        </div>

        <div className="pt-1.5 border-t border-[var(--aether-tonal-surface-high)] space-y-0.5">
          <button
            type="button"
            onClick={() => void handleUngroup()}
            className="w-full flex items-center gap-2 px-2 py-1.5 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] text-start transition-colors"
          >
            <Ungroup className="w-3.5 h-3.5 text-chrome-muted" />
            <span>{t('islands.ungroup')}</span>
          </button>
          {confirmCloseGroup ? (
            <div className="px-2 py-1.5 rounded-ae-lg bg-[var(--aether-danger-bg)] space-y-1.5">
              <div className="text-micro font-semibold text-[var(--aether-danger-fg)]">
                {t('tabGroup.closeGroupConfirm', { count: closableIds.length })}
              </div>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => void handleCloseGroup()}
                  className="aether-btn-danger flex-1 px-2 py-1 text-micro rounded-ae-md"
                >
                  {t('common.close')}
                </button>
                <button
                  type="button"
                  onClick={() => setConfirmCloseGroup(false)}
                  className="aether-btn-secondary flex-1 px-2 py-1 text-micro rounded-ae-md"
                >
                  {t('common.cancel')}
                </button>
              </div>
            </div>
          ) : (
            <button
              type="button"
              onClick={() => setConfirmCloseGroup(true)}
              className="w-full flex items-center gap-2 px-2 py-1.5 rounded-ae-lg hover:bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-start transition-colors"
            >
              <Trash2 className="w-3.5 h-3.5" />
              <span>
                {t('common.close')} (<span className="font-mono tabular-nums">{closableIds.length}</span>)
              </span>
            </button>
          )}
        </div>
      </div>
    </div>
    </FloatingLayerPortal>
  );
};
