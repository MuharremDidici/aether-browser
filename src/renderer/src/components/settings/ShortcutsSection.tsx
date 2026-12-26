import React, { useEffect, useMemo, useRef, useState } from 'react';
import { AlertTriangle, Keyboard, RotateCcw, Search, X } from 'lucide-react';
import {
  DEFAULT_SHORTCUT_BINDINGS,
  eventToKeyCombo,
  findShortcutConflict,
  resolveEffectiveShortcuts,
  type ShortcutActionId,
} from '@shared/shortcuts';
import { useApi, useSettingsCore, useToast } from '../../store/useBrowserStore';
import { tl, useI18n } from '../../i18n';
import { fuzzyMatch } from '../../utils/format';
import { fireAndForgetIpc } from '../../utils/ipcHelpers';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { ModalShell } from '../ModalShell';
import { SectionTitle } from './SettingsPrimitives';

/**
 * Matches `is_web_editor_reserved_combo` in `crates/aether-app/src/webview2_hooks/accelerators.rs`.
 * Unless overridden, these combos pass through to focused web editors/terminals.
 */
const WEB_EDITOR_RESERVED_COMBOS: ReadonlySet<string> = new Set([
  'Ctrl+B',
  'Ctrl+U',
  'Ctrl+K',
  'Ctrl+D',
  'Ctrl+E',
  'Ctrl+G',
  'Ctrl+Shift+C',
  'Alt+Z',
  'Alt+Up',
  'Alt+Down',
]);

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
  const [confirmResetAllOpen, setConfirmResetAllOpen] = useState(false);
  const [conflictInfo, setConflictInfo] = useState<{
    actionId: ShortcutActionId;
    combo: string;
    conflictActionId: ShortcutActionId;
  } | null>(null);

  const overrides = settings.shortcutOverrides ?? {};
  const overridesRef = useRef<Record<string, string>>(overrides);
  const wasRecordingRef = useRef(false);

  useEffect(() => {
    overridesRef.current = settings.shortcutOverrides ?? {};
  }, [settings.shortcutOverrides]);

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
      return [
        {
          category: t('settings.scCatTabs'),
          items: [
            { id: 'tab.new', label: t('settings.scNewTab') },
            { id: 'window.new', label: t('settings.scNewWindow') },
            { id: 'tab.close', label: t('settings.scCloseTab') },
            { id: 'tab.reopen', label: t('settings.scReopenTab') },
            { id: 'tab.next', label: t('settings.scNextTab') },
            { id: 'tab.prev', label: t('settings.scPrevTab') },
            { id: 'tab.search', label: t('settings.scTabSearch') },
            { id: 'tab.visual-switcher', label: t('settings.scVisualSwitcher') },
            { id: 'tab.mute', label: t('settings.scMuteTab') },
            { id: 'tab.hibernateAll', label: t('settings.scHibernate') },
            { id: 'tab.pinEssential', label: t('settings.scPinEssential') },
            { id: 'tab.select-1', label: t('settings.scSelectTab', { n: 1 }) },
            { id: 'tab.select-2', label: t('settings.scSelectTab', { n: 2 }) },
            { id: 'tab.select-3', label: t('settings.scSelectTab', { n: 3 }) },
            { id: 'tab.select-4', label: t('settings.scSelectTab', { n: 4 }) },
            { id: 'tab.select-5', label: t('settings.scSelectTab', { n: 5 }) },
            { id: 'tab.select-6', label: t('settings.scSelectTab', { n: 6 }) },
            { id: 'tab.select-7', label: t('settings.scSelectTab', { n: 7 }) },
            { id: 'tab.select-8', label: t('settings.scSelectTab', { n: 8 }) },
            { id: 'tab.select-9', label: t('settings.scSelectTab', { n: 9 }) },
          ],
        },
        {
          category: t('workspace.title'),
          items: [
            { id: 'workspace.select-1', label: t('settings.scSelectWorkspace', { n: 1 }) },
            { id: 'workspace.select-2', label: t('settings.scSelectWorkspace', { n: 2 }) },
            { id: 'workspace.select-3', label: t('settings.scSelectWorkspace', { n: 3 }) },
            { id: 'workspace.select-4', label: t('settings.scSelectWorkspace', { n: 4 }) },
            { id: 'workspace.select-5', label: t('settings.scSelectWorkspace', { n: 5 }) },
            { id: 'workspace.select-6', label: t('settings.scSelectWorkspace', { n: 6 }) },
            { id: 'workspace.select-7', label: t('settings.scSelectWorkspace', { n: 7 }) },
            { id: 'workspace.select-8', label: t('settings.scSelectWorkspace', { n: 8 }) },
            { id: 'workspace.select-9', label: t('settings.scSelectWorkspace', { n: 9 }) },
            { id: 'workspace.next', label: t('settings.scNextWorkspace') },
            { id: 'workspace.prev', label: t('settings.scPrevWorkspace') },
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
    if (recordingId !== null) {
      wasRecordingRef.current = true;
      fireAndForgetIpc(api.shortcuts?.setRecording?.(true), {
        label: 'ShortcutsSection.setRecording.true',
      });
    } else if (wasRecordingRef.current) {
      wasRecordingRef.current = false;
      fireAndForgetIpc(api.shortcuts?.setRecording?.(false), {
        label: 'ShortcutsSection.setRecording.false',
      });
    }
    return () => {
      if (recordingId !== null) {
        wasRecordingRef.current = false;
        fireAndForgetIpc(api.shortcuts?.setRecording?.(false), {
          label: 'ShortcutsSection.setRecording.cleanup',
        });
      }
    };
  }, [api, recordingId]);

  const saveOverrides = async (nextOverrides: Record<string, string>): Promise<boolean> => {
    const prevOverrides = overridesRef.current;
    overridesRef.current = nextOverrides;
    try {
      await api.settings.update({ shortcutOverrides: nextOverrides });
      onSettingSaved?.();
      return true;
    } catch (err) {
      overridesRef.current = prevOverrides;
      logIgnoredError('ShortcutsSection.saveOverrides', err);
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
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
    const nextOverrides = { ...overridesRef.current };
    delete nextOverrides[actionId];
    setConflictInfo(null);
    setDisallowedHintId(null);
    if (recordingId === actionId) setRecordingId(null);
    await saveOverrides(nextOverrides);
  };

  const handleUnbindAction = async (actionId: ShortcutActionId) => {
    const nextOverrides = { ...overridesRef.current, [actionId]: '' };
    setConflictInfo(null);
    setDisallowedHintId(null);
    if (recordingId === actionId) setRecordingId(null);
    await saveOverrides(nextOverrides);
  };

  const handleResetAll = async () => {
    setConfirmResetAllOpen(false);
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
      wasRecordingRef.current = false;
      fireAndForgetIpc(api.shortcuts?.setRecording?.(false), {
        label: 'ShortcutsSection.setRecording.tab',
      });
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

    const nextOverrides = { ...overridesRef.current };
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
      <div role="status" aria-live="polite" className="sr-only">
        {recordingId
          ? t('settings.shortcutRecordingLive', {
              label: labelByActionId.get(recordingId) ?? recordingId,
            })
          : ''}
      </div>
      <div className="flex flex-wrap items-start justify-between gap-3">
        <SectionTitle title={t('settings.shortcuts')} desc={t('settings.shortcutsDesc')} />
        {hasAnyOverride && (
          <button
            type="button"
            onClick={() => setConfirmResetAllOpen(true)}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-lg bg-tonal-surface-low hover:bg-tonal-surface text-caption font-medium text-chrome shrink-0 transition-colors"
          >
            <RotateCcw className="w-3.5 h-3.5" />
            {t('settings.shortcutResetAll')}
          </button>
        )}
      </div>

      {/* Shortcut Filter Input */}
      <div className="flex items-center gap-2 h-10 px-3.5 rounded-ae-lg bg-tonal-surface-low border border-transparent focus-within:bg-tonal-tile focus-within:border-accent focus-within:shadow-ae-rest">
        <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
        <input
          type="text"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder={t('settings.scFilterPlaceholder')}
          aria-label={t('settings.scFilterPlaceholder')}
          className="flex-1 min-w-0 bg-transparent text-caption text-chrome focus-visible:outline-none placeholder:text-chrome-muted"
        />
        {query && (
          <button
            type="button"
            aria-label={t('common.clear')}
            title={t('common.clear')}
            onClick={() => setQuery('')}
            className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-full hover:bg-tonal-surface text-chrome-muted hover:text-chrome shrink-0"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        )}
      </div>

      {filteredGroups.length === 0 ? (
        <div className="rounded-ae-2xl bg-tonal-surface-low py-10 text-center text-caption text-chrome-muted">
          {t('settings.noResults')}
        </div>
      ) : (
        filteredGroups.map((group) => (
          <div
            key={group.category}
            className="rounded-ae-2xl bg-tonal-surface-low p-5 space-y-3"
          >
            <div className="text-caption font-semibold text-chrome-secondary">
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
                const isWebReserved =
                  !isUnbound && !isCustomized && WEB_EDITOR_RESERVED_COMBOS.has(currentCombo);
                const webReservedLabel = tl(
                  t,
                  'shortcuts.webReservedHint',
                  'May pass through to web editors'
                );
                const rowConflict = conflictInfo?.actionId === sc.id ? conflictInfo : null;

                return (
                  <div
                    key={sc.id}
                    className="rounded-ae-lg bg-tonal-tile shadow-ae-rest px-3.5 py-2.5 text-caption space-y-1.5"
                  >
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="flex flex-wrap items-center gap-2 min-w-0">
                        <span className="truncate font-medium">{sc.label}</span>
                        {isWebReserved && (
                          <span
                            title={webReservedLabel}
                            className="px-2 py-0.5 rounded-full bg-tonal-surface text-chrome-muted text-micro font-medium max-w-[220px] truncate shrink-0"
                          >
                            {webReservedLabel}
                          </span>
                        )}
                        {isCustomized && (
                          <span
                            title={DEFAULT_SHORTCUT_BINDINGS[sc.id]}
                            className="px-2 py-0.5 rounded-full bg-tonal-teal-soft text-tonal-on-teal-soft font-mono text-micro font-semibold shrink-0"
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
                          className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-ae-md text-micro transition-[background-color,color,box-shadow] ${
                            isRecording
                              ? 'bg-tonal-indigo text-tonal-on-indigo font-semibold ring-2 ring-[var(--aether-accent-soft)]'
                              : isUnbound
                                ? 'bg-tonal-surface text-chrome-muted italic px-2.5'
                                : isCustomized
                                  ? 'bg-[color-mix(in_srgb,var(--aether-tonal-teal-soft)_50%,transparent)] hover:bg-tonal-teal-soft'
                                  : 'bg-tonal-surface hover:bg-tonal-surface-high'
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
                                    <span className="text-micro text-chrome-muted">+</span>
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
                            className="p-1.5 rounded-ae-md bg-tonal-surface text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)]"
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
                            className="p-1.5 rounded-ae-md bg-tonal-surface text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high"
                          >
                            <RotateCcw className="w-3 h-3" />
                          </button>
                        )}
                      </div>
                    </div>

                    {disallowedHintId === sc.id && isRecording && (
                      <div className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-ae-md bg-tonal-surface text-chrome-muted text-caption">
                        <span>
                          {t('settings.shortcutPressKeys')} {t('settings.shortcutHintKeys')}
                        </span>
                      </div>
                    )}

                    {rowConflict && (
                      <div
                        role="alert"
                        className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-ae-md bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-caption"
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

      <ModalShell
        isOpen={confirmResetAllOpen}
        onClose={() => setConfirmResetAllOpen(false)}
        role="alertdialog"
        ariaLabel={tl(t, 'shortcuts.resetAllConfirmTitle', 'Reset all shortcuts?')}
        title={tl(t, 'shortcuts.resetAllConfirmTitle', 'Reset all shortcuts?')}
        icon={<RotateCcw className="w-4 h-4 text-[var(--aether-warning-fg)]" />}
        maxWidthClassName="max-w-sm"
        footer={
          <div className="flex items-center justify-end gap-2">
            <button
              type="button"
              onClick={() => setConfirmResetAllOpen(false)}
              className="aether-btn-secondary px-3 py-1.5 text-caption"
            >
              {t('common.cancel')}
            </button>
            <button
              type="button"
              onClick={() => void handleResetAll()}
              className="aether-btn-danger px-3 py-1.5 text-caption"
            >
              {t('settings.shortcutResetAll')}
            </button>
          </div>
        }
      >
        <p className="px-5 py-4 text-caption text-chrome-secondary leading-relaxed">
          {tl(
            t,
            'shortcuts.resetAllConfirmMessage',
            'All customized keyboard shortcuts will be restored to their default bindings.'
          )}
        </p>
      </ModalShell>
    </>
  );
};
