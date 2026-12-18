import React, { useEffect, useMemo, useState } from 'react';
import { AlertTriangle, Keyboard, RotateCcw, Search, X } from 'lucide-react';
import {
  DEFAULT_SHORTCUT_BINDINGS,
  eventToKeyCombo,
  findShortcutConflict,
  resolveEffectiveShortcuts,
  type ShortcutActionId,
} from '@shared/shortcuts';
import { KEYBOARD_SHORTCUTS } from '@shared/constants';
import { useApi, useSettingsCore, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { fuzzyMatch } from '../../utils/format';
import { SectionTitle } from './SettingsPrimitives';

interface ShortcutItemMeta {
  id: ShortcutActionId;
  label: string;
}

interface ShortcutGroupMeta {
  category: string;
  items: ShortcutItemMeta[];
}

function splitShortcutCombo(combo: string): string[] {
  if (!combo) return [];
  const parts: string[] = [];
  let current = '';
  for (let i = 0; i < combo.length; i++) {
    const ch = combo[i]!;
    if (ch === '+') {
      if (current === '') {
        current = '+';
      } else {
        parts.push(current);
        current = '';
      }
    } else {
      current += ch;
    }
  }
  if (current !== '') parts.push(current);
  return parts;
}

export const ShortcutsSection: React.FC<{ onSettingSaved?: () => void }> = ({
  onSettingSaved,
}) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [query, setQuery] = useState('');
  const [recordingId, setRecordingId] = useState<ShortcutActionId | null>(null);
  const [disallowedHintId, setDisallowedHintId] = useState<ShortcutActionId | null>(null);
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

  const activeBindingsForConflict = useMemo(() => {
    const out: Record<string, string> = {};
    for (const [id, combo] of Object.entries(effectiveBindings)) {
      if (Object.prototype.hasOwnProperty.call(overrides, id) && overrides[id] === '') {
        continue;
      }
      out[id] = combo;
    }
    return out;
  }, [effectiveBindings, overrides]);

  const hasAnyOverride = Object.keys(overrides).length > 0;

  const groups: ShortcutGroupMeta[] = useMemo(
    () => {
      const labelFromConstant = (id: ShortcutActionId, fallback: string) =>
        KEYBOARD_SHORTCUTS.find((s) => s.id === id)?.label ?? fallback;
      return [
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
            { id: 'tab.mute', label: t('settings.scMuteTab') },
            { id: 'tab.hibernateAll', label: t('settings.scHibernate') },
            { id: 'tab.pinEssential', label: t('settings.scPinEssential') },
            { id: 'tab.select-1', label: labelFromConstant('tab.select-1', 'Select Tab 1') },
            { id: 'tab.select-2', label: labelFromConstant('tab.select-2', 'Select Tab 2') },
            { id: 'tab.select-3', label: labelFromConstant('tab.select-3', 'Select Tab 3') },
            { id: 'tab.select-4', label: labelFromConstant('tab.select-4', 'Select Tab 4') },
            { id: 'tab.select-5', label: labelFromConstant('tab.select-5', 'Select Tab 5') },
            { id: 'tab.select-6', label: labelFromConstant('tab.select-6', 'Select Tab 6') },
            { id: 'tab.select-7', label: labelFromConstant('tab.select-7', 'Select Tab 7') },
            { id: 'tab.select-8', label: labelFromConstant('tab.select-8', 'Select Tab 8') },
            { id: 'tab.select-9', label: labelFromConstant('tab.select-9', 'Select Tab 9') },
          ],
        },
        {
          category: t('workspace.title'),
          items: [
            {
              id: 'workspace.select-1',
              label: labelFromConstant('workspace.select-1', 'Switch to Workspace 1'),
            },
            {
              id: 'workspace.select-2',
              label: labelFromConstant('workspace.select-2', 'Switch to Workspace 2'),
            },
            {
              id: 'workspace.select-3',
              label: labelFromConstant('workspace.select-3', 'Switch to Workspace 3'),
            },
            {
              id: 'workspace.select-4',
              label: labelFromConstant('workspace.select-4', 'Switch to Workspace 4'),
            },
            {
              id: 'workspace.select-5',
              label: labelFromConstant('workspace.select-5', 'Switch to Workspace 5'),
            },
            {
              id: 'workspace.select-6',
              label: labelFromConstant('workspace.select-6', 'Switch to Workspace 6'),
            },
            {
              id: 'workspace.select-7',
              label: labelFromConstant('workspace.select-7', 'Switch to Workspace 7'),
            },
            {
              id: 'workspace.select-8',
              label: labelFromConstant('workspace.select-8', 'Switch to Workspace 8'),
            },
            {
              id: 'workspace.select-9',
              label: labelFromConstant('workspace.select-9', 'Switch to Workspace 9'),
            },
            {
              id: 'workspace.next',
              label: labelFromConstant('workspace.next', 'Next Workspace'),
            },
            {
              id: 'workspace.prev',
              label: labelFromConstant('workspace.prev', 'Previous Workspace'),
            },
            { id: 'workspace.lock', label: t('settings.scWorkspaceLock') },
          ],
        },
        {
          category: t('settings.scCatNav'),
          items: [
            { id: 'nav.focusOmnibox', label: t('settings.scFocusOmnibox') },
            { id: 'nav.focusSearch', label: t('settings.scFocusSearch') },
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
            { id: 'view.splitCycleLayout', label: t('settings.scSplitCycleLayout') },
            { id: 'view.sidebar', label: t('settings.scSidebar') },
            { id: 'view.compactSidebar', label: t('settings.scCompactSidebar') },
            { id: 'view.glance', label: t('settings.scGlance') },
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
            { id: 'tools.globalLauncher', label: t('settings.scGlobalLauncher') },
            { id: 'tools.findInPage', label: t('settings.scFind') },
            { id: 'tools.findNext', label: t('settings.scFindNext') },
            { id: 'tools.findPrev', label: t('settings.scFindPrev') },
            { id: 'tools.bookmark', label: t('settings.scBookmark') },
            { id: 'tools.bookmarks', label: t('settings.scBookmarks') },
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
      ];
    },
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

  const filteredGroups = useMemo(() => {
    const q = query.trim();
    if (!q) return groups;
    return groups
      .map((g) => ({
        category: g.category,
        items: g.items.filter((item) => {
          const isUnbound =
            Object.prototype.hasOwnProperty.call(overrides, item.id) &&
            overrides[item.id] === '';
          const combo = isUnbound ? t('settings.scUnbound') : effectiveBindings[item.id];
          return (
            fuzzyMatch(q, item.label) > 0 ||
            fuzzyMatch(q, combo) > 0 ||
            fuzzyMatch(q, item.id) > 0
          );
        }),
      }))
      .filter((g) => g.items.length > 0);
  }, [groups, query, overrides, effectiveBindings, t]);

  useEffect(() => {
    void api.shortcuts?.setRecording?.(recordingId !== null);
    return () => {
      if (recordingId !== null) {
        void api.shortcuts?.setRecording?.(false);
      }
    };
  }, [api, recordingId]);

  const saveOverrides = async (nextOverrides: Record<string, string>): Promise<boolean> => {
    try {
      await api.settings.update({ shortcutOverrides: nextOverrides });
      onSettingSaved?.();
      return true;
    } catch {
      showToast(t('common.actionFailed'), 'error');
      return false;
    }
  };

  const handleResetAction = async (actionId: ShortcutActionId) => {
    const defaultCombo = DEFAULT_SHORTCUT_BINDINGS[actionId];
    const conflictActionId = findShortcutConflict(defaultCombo, actionId, activeBindingsForConflict);
    if (conflictActionId) {
      setDisallowedHintId(null);
      if (recordingId === actionId) setRecordingId(null);
      setConflictInfo({ actionId, combo: defaultCombo, conflictActionId });
      return;
    }
    const nextOverrides = { ...overrides };
    delete nextOverrides[actionId];
    setConflictInfo(null);
    setDisallowedHintId(null);
    if (recordingId === actionId) setRecordingId(null);
    await saveOverrides(nextOverrides);
  };

  const handleUnbindAction = async (actionId: ShortcutActionId) => {
    const nextOverrides = { ...overrides, [actionId]: '' };
    setConflictInfo(null);
    setDisallowedHintId(null);
    if (recordingId === actionId) setRecordingId(null);
    await saveOverrides(nextOverrides);
  };

  const handleResetAll = async () => {
    setRecordingId(null);
    setConflictInfo(null);
    setDisallowedHintId(null);
    if (await saveOverrides({})) {
      showToast(t('settings.shortcutResetAll'), 'info');
    }
  };

  const handleKeyDown = (actionId: ShortcutActionId, e: React.KeyboardEvent<HTMLButtonElement>) => {
    if (recordingId !== actionId) return;
    if (e.key === 'Tab' && !e.ctrlKey && !e.metaKey && !e.altKey) {
      setRecordingId(null);
      setConflictInfo(null);
      setDisallowedHintId(null);
      void api.shortcuts?.setRecording?.(false);
      return;
    }
    e.preventDefault();
    e.stopPropagation();

    if (e.key === 'Escape' && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey) {
      setRecordingId(null);
      setConflictInfo(null);
      setDisallowedHintId(null);
      return;
    }

    const isFunctionKey = /^F([1-9]|1[0-2])$/i.test(e.key);
    if (!e.ctrlKey && !e.metaKey && !e.altKey && !isFunctionKey) {
      if (!['Control', 'Shift', 'Alt', 'Meta'].includes(e.key)) {
        setDisallowedHintId(actionId);
      }
      return;
    }
    setDisallowedHintId(null);

    const combo = eventToKeyCombo(e.nativeEvent);
    if (!combo) return;

    const conflictActionId = findShortcutConflict(combo, actionId, activeBindingsForConflict);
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
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-[12px] font-medium text-chrome shrink-0 transition-colors"
          >
            <RotateCcw className="w-3.5 h-3.5" />
            {t('settings.shortcutResetAll')}
          </button>
        )}
      </div>

      {/* Shortcut Filter Input */}
      <div className="flex items-center gap-2 h-10 px-3.5 rounded-[12px] bg-[var(--aether-tonal-surface-low)] border border-transparent focus-within:bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] focus-within:border-accent focus-within:shadow-[var(--aether-shadow-rest)]">
        <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
        <input
          type="text"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder={t('settings.scFilterPlaceholder')}
          aria-label={t('settings.scFilterPlaceholder')}
          className="flex-1 min-w-0 bg-transparent text-[12px] text-chrome outline-none placeholder:text-chrome-muted"
        />
        {query && (
          <button
            type="button"
            aria-label={t('common.clear')}
            title={t('common.clear')}
            onClick={() => setQuery('')}
            className="p-0.5 rounded-full hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        )}
      </div>

      {filteredGroups.length === 0 ? (
        <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] py-10 text-center text-[12px] text-chrome-muted">
          {t('settings.noResults')}
        </div>
      ) : (
        filteredGroups.map((group) => (
          <div
            key={group.category}
            className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-5 space-y-3"
          >
            <div className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
              {group.category}
            </div>
            <div className="space-y-2">
              {group.items.map((sc) => {
                const isRecording = recordingId === sc.id;
                const isUnbound =
                  Object.prototype.hasOwnProperty.call(overrides, sc.id) &&
                  overrides[sc.id] === '';
                const currentCombo = isUnbound ? t('settings.scUnbound') : effectiveBindings[sc.id];
                const isCustomized =
                  isUnbound || currentCombo !== DEFAULT_SHORTCUT_BINDINGS[sc.id];
                const rowConflict = conflictInfo?.actionId === sc.id ? conflictInfo : null;

                return (
                  <div
                    key={sc.id}
                    className="rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] px-3.5 py-2.5 text-[12px] space-y-1.5"
                  >
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="flex items-center gap-2 min-w-0">
                        <span className="truncate font-medium">{sc.label}</span>
                        {isCustomized && (
                          <span
                            title={DEFAULT_SHORTCUT_BINDINGS[sc.id]}
                            className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono text-[10px] font-semibold shrink-0"
                          >
                            {t('settings.scModified')}
                          </span>
                        )}
                      </div>
                      <div className="flex items-center gap-1.5 shrink-0">
                        <button
                          type="button"
                          aria-label={`${sc.label}: ${currentCombo}`}
                          onClick={() => {
                            setConflictInfo(null);
                            setDisallowedHintId(null);
                            setRecordingId((prev) => (prev === sc.id ? null : sc.id));
                          }}
                          onBlur={() => {
                            setDisallowedHintId(null);
                            if (recordingId === sc.id) {
                              setRecordingId(null);
                            }
                          }}
                          onKeyDown={(e) => handleKeyDown(sc.id, e)}
                          className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-[10px] text-[11px] transition-[background-color,color,box-shadow] ${
                            isRecording
                              ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold ring-2 ring-[var(--aether-accent-soft)]'
                              : isUnbound
                                ? 'bg-[var(--aether-tonal-surface)] text-chrome-muted italic px-2.5'
                                : isCustomized
                                  ? 'bg-[var(--aether-tonal-teal-soft)]/50 hover:bg-[var(--aether-tonal-teal-soft)]'
                                  : 'bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)]'
                          }`}
                        >
                          {isRecording ? (
                            <>
                              <Keyboard className="w-3 h-3 shrink-0" />
                              <span className="font-mono">{t('settings.shortcutPressKeys')}</span>
                            </>
                          ) : isUnbound ? (
                            <span>{currentCombo}</span>
                          ) : (
                            <span className="inline-flex items-center gap-1">
                              {splitShortcutCombo(currentCombo).map((part, idx) => (
                                <React.Fragment key={`${part}-${idx}`}>
                                  {idx > 0 && (
                                    <span className="text-[10px] text-chrome-muted">+</span>
                                  )}
                                  <kbd
                                    className={`aether-kbd ${
                                      isCustomized
                                        ? 'text-[var(--aether-tonal-indigo)] font-semibold'
                                        : 'text-chrome'
                                    }`}
                                  >
                                    {part}
                                  </kbd>
                                </React.Fragment>
                              ))}
                            </span>
                          )}
                        </button>
                        {!isUnbound && (
                          <button
                            type="button"
                            aria-label={`${t('settings.scUnbind')}: ${sc.label}`}
                            title={t('settings.scUnbind')}
                            onClick={() => void handleUnbindAction(sc.id)}
                            className="p-1.5 rounded-[10px] bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)]"
                          >
                            <X className="w-3 h-3" />
                          </button>
                        )}
                        {isCustomized && (
                          <button
                            type="button"
                            aria-label={`${t('settings.shortcutReset')}: ${sc.label}`}
                            title={`${t('settings.shortcutReset')} (${DEFAULT_SHORTCUT_BINDINGS[sc.id]})`}
                            onClick={() => void handleResetAction(sc.id)}
                            className="p-1.5 rounded-[10px] bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)]"
                          >
                            <RotateCcw className="w-3 h-3" />
                          </button>
                        )}
                      </div>
                    </div>

                    {disallowedHintId === sc.id && isRecording && (
                      <div className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-surface)] text-chrome-muted text-[11px]">
                        <span>{t('settings.shortcutPressKeys')} (Ctrl / Alt / F1–F12)</span>
                      </div>
                    )}

                    {rowConflict && (
                      <div
                        role="alert"
                        className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-[10px] bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-[11px]"
                      >
                        <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
                        <span>
                          {t('settings.shortcutConflict')} ({rowConflict.combo} →{' '}
                          {labelByActionId.get(rowConflict.conflictActionId) ??
                            rowConflict.conflictActionId}
                          )
                        </span>
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          </div>
        ))
      )}
    </>
  );
};
