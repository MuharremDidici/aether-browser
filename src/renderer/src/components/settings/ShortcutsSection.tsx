import React, { useMemo, useState } from 'react';
import { Keyboard, RotateCcw, AlertTriangle } from 'lucide-react';
import {
  DEFAULT_SHORTCUT_BINDINGS,
  eventToKeyCombo,
  findShortcutConflict,
  resolveEffectiveShortcuts,
  type ShortcutActionId,
} from '@shared/shortcuts';
import { useSettings, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { SectionTitle } from './SettingsPrimitives';

interface ShortcutItemMeta {
  id: ShortcutActionId;
  label: string;
}

interface ShortcutGroupMeta {
  category: string;
  items: ShortcutItemMeta[];
}

export const ShortcutsSection: React.FC = () => {
  const { api, settings } = useSettings();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [recordingId, setRecordingId] = useState<ShortcutActionId | null>(null);
  const [conflictInfo, setConflictInfo] = useState<{
    actionId: ShortcutActionId;
    combo: string;
    conflictActionId: ShortcutActionId;
  } | null>(null);

  const overrides = settings.shortcutOverrides ?? {};
  const effectiveBindings = useMemo(
    () => resolveEffectiveShortcuts(overrides),
    [overrides]
  );

  const hasAnyOverride = Object.keys(overrides).length > 0;

  const groups: ShortcutGroupMeta[] = useMemo(
    () => [
      {
        category: t('settings.scCatTabs'),
        items: [
          { id: 'tab.new', label: t('settings.scNewTab') },
          { id: 'window.new', label: t('settings.scNewWindow') },
          { id: 'tab.close', label: t('settings.scCloseTab') },
          { id: 'tab.reopen', label: t('settings.scReopenTab') },
          { id: 'tab.next', label: `${t('settings.scNextPrev')} (→)` },
          { id: 'tab.prev', label: `${t('settings.scNextPrev')} (←)` },
          { id: 'tab.search', label: t('settings.scTabSearch') },
          { id: 'tab.visual-switcher', label: t('settings.scVisualSwitcher') },
          { id: 'tab.hibernateAll', label: t('settings.scHibernate') },
        ],
      },
      {
        category: t('settings.scCatNav'),
        items: [
          { id: 'nav.focusOmnibox', label: t('settings.scFocusOmnibox') },
          { id: 'nav.reload', label: t('settings.scReload') },
          { id: 'nav.hardReload', label: t('settings.scHardReload') },
          { id: 'nav.back', label: t('toolbar.back') },
          { id: 'nav.forward', label: t('toolbar.forward') },
          { id: 'nav.home', label: t('settings.scHome') },
          { id: 'nav.copy-clean-url', label: t('settings.scCleanUrl') },
        ],
      },
      {
        category: t('settings.scCatView'),
        items: [
          { id: 'view.commandPalette', label: t('settings.scCommandPalette') },
          { id: 'view.splitView', label: t('settings.scSplitView') },
          { id: 'view.sidebar', label: t('settings.scSidebar') },
          { id: 'view.bookmarksBar', label: t('settings.scBookmarksBar') },
          { id: 'view.verticalTabs', label: t('settings.scVerticalTabs') },
          { id: 'view.readerMode', label: t('settings.scReaderMode') },
          { id: 'ui.toggle-zen-mode', label: t('settings.scZenMode') },
          { id: 'view.zoomIn', label: `${t('menu.zoom')} +` },
          { id: 'view.zoomOut', label: `${t('menu.zoom')} -` },
          { id: 'view.zoomReset', label: `${t('menu.zoom')} 100%` },
          { id: 'window.fullscreen', label: t('settings.scFullscreen') },
        ],
      },
      {
        category: t('settings.scCatTools'),
        items: [
          { id: 'app.settings', label: t('settings.scSettings') },
          { id: 'tools.findInPage', label: t('settings.scFind') },
          { id: 'tools.bookmark', label: t('settings.scBookmark') },
          { id: 'tools.history', label: t('settings.scHistory') },
          { id: 'tools.downloads', label: t('settings.scDownloads') },
          { id: 'tools.screenshot', label: t('settings.scScreenshot') },
          { id: 'tools.print', label: t('settings.scPrint') },
          { id: 'tools.viewSource', label: t('settings.scViewSource') },
          { id: 'tools.devTools', label: t('settings.scDevTools') },
          { id: 'privacy.privateTab', label: t('settings.scPrivateTab') },
          { id: 'privacy.shieldPanel', label: t('settings.scShield') },
          { id: 'privacy.clear-data', label: t('settings.scClearData') },
        ],
      },
    ],
    [t]
  );

  const labelByActionId = useMemo(() => {
    const map = new Map<ShortcutActionId, string>();
    for (const g of groups) {
      for (const item of g.items) {
        map.set(item.id, item.label);
      }
    }
    return map;
  }, [groups]);

  const saveOverrides = async (nextOverrides: Record<string, string>) => {
    try {
      await api.settings.update({ shortcutOverrides: nextOverrides });
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleResetAction = async (actionId: ShortcutActionId) => {
    const nextOverrides = { ...overrides };
    delete nextOverrides[actionId];
    setConflictInfo(null);
    if (recordingId === actionId) setRecordingId(null);
    await saveOverrides(nextOverrides);
  };

  const handleResetAll = async () => {
    setRecordingId(null);
    setConflictInfo(null);
    await saveOverrides({});
    showToast(t('settings.shortcutResetAll'), 'info');
  };

  const handleKeyDown = (actionId: ShortcutActionId, e: React.KeyboardEvent<HTMLButtonElement>) => {
    if (recordingId !== actionId) return;
    e.preventDefault();
    e.stopPropagation();

    if (e.key === 'Escape' && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey) {
      setRecordingId(null);
      setConflictInfo(null);
      return;
    }

    const combo = eventToKeyCombo(e.nativeEvent);
    if (!combo) return;

    const conflictActionId = findShortcutConflict(combo, actionId, effectiveBindings);
    if (conflictActionId) {
      setConflictInfo({ actionId, combo, conflictActionId });
      return;
    }

    const nextOverrides = { ...overrides };
    if (combo === DEFAULT_SHORTCUT_BINDINGS[actionId]) {
      delete nextOverrides[actionId];
    } else {
      nextOverrides[actionId] = combo;
    }

    setRecordingId(null);
    setConflictInfo(null);
    void saveOverrides(nextOverrides);
  };

  return (
    <>
      <div className="flex flex-wrap items-start justify-between gap-3">
        <SectionTitle title={t('settings.shortcuts')} desc={t('settings.shortcutsDesc')} />
        {hasAnyOverride && (
          <button
            type="button"
            onClick={() => void handleResetAll()}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[12px] font-medium text-chrome shrink-0"
          >
            <RotateCcw className="w-3.5 h-3.5" />
            {t('settings.shortcutResetAll')}
          </button>
        )}
      </div>

      {conflictInfo && (
        <div
          role="alert"
          className="flex items-center gap-2 px-3.5 py-2.5 rounded-xl bg-[var(--aether-warning-bg)] border border-amber-500/40 text-[var(--aether-warning-fg)] text-[12px]"
        >
          <AlertTriangle className="w-4 h-4 shrink-0" />
          <span className="flex-1 min-w-0">
            {t('settings.shortcutConflict')} ({conflictInfo.combo} →{' '}
            {labelByActionId.get(conflictInfo.conflictActionId) ?? conflictInfo.conflictActionId})
          </span>
        </div>
      )}

      {groups.map((group) => (
        <div
          key={group.category}
          className="rounded-2xl bg-chrome-surface border border-chrome overflow-hidden"
        >
          <div className="px-4 py-2 bg-chrome-elevated border-b border-chrome text-[11px] font-semibold uppercase tracking-wider text-chrome-muted">
            {group.category}
          </div>
          <div className="divide-y divide-[var(--aether-border)]">
            {group.items.map((sc) => {
              const isRecording = recordingId === sc.id;
              const currentCombo = effectiveBindings[sc.id];
              const isCustomized = currentCombo !== DEFAULT_SHORTCUT_BINDINGS[sc.id];

              return (
                <div
                  key={sc.id}
                  className="flex items-center justify-between gap-3 px-4 py-2.5 text-[12px]"
                >
                  <span className="min-w-0 truncate">{sc.label}</span>
                  <div className="flex items-center gap-1.5 shrink-0">
                    <button
                      type="button"
                      aria-label={`${sc.label}: ${currentCombo}`}
                      onClick={() => {
                        setConflictInfo(null);
                        setRecordingId((prev) => (prev === sc.id ? null : sc.id));
                      }}
                      onBlur={() => {
                        if (recordingId === sc.id) {
                          setRecordingId(null);
                        }
                      }}
                      onKeyDown={(e) => handleKeyDown(sc.id, e)}
                      className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg border font-mono text-[11px] transition-colors ${
                        isRecording
                          ? 'border-accent bg-accent-soft text-accent font-semibold'
                          : isCustomized
                            ? 'border-accent/60 bg-chrome-bg text-accent font-semibold hover:border-accent'
                            : 'border-chrome bg-chrome-bg text-accent hover:border-accent/60'
                      }`}
                    >
                      {isRecording && <Keyboard className="w-3 h-3 shrink-0" />}
                      <span>{isRecording ? t('settings.shortcutPressKeys') : currentCombo}</span>
                    </button>
                    {isCustomized && (
                      <button
                        type="button"
                        aria-label={`${t('settings.shortcutReset')}: ${sc.label}`}
                        title={t('settings.shortcutReset')}
                        onClick={() => void handleResetAction(sc.id)}
                        className="p-1 rounded-lg border border-chrome bg-chrome-bg text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
                      >
                        <RotateCcw className="w-3 h-3" />
                      </button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      ))}
    </>
  );
};
