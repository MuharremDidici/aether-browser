import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Check,
  Download,
  Eye,
  Link2,
  Pencil,
  Plus,
  RotateCcw,
  Search,
  StickyNote,
  Trash2,
  X,
} from 'lucide-react';
import { useActiveTab, useApi, useToast } from '../../store/useBrowserStore';
import { useLatestRef } from '../../hooks/useLatestRef';
import { useI18n } from '../../i18n';
import { isInternalUrl, isSafeNavigationUrl } from '../../utils/format';
import { fireAndForgetIpc } from '../../utils/ipcHelpers';
import { logIgnoredError } from '../../utils/logIgnoredError';
import {
  createEmptyNote,
  createNotesSaveController,
  getDisplayNoteTitle,
  parseNotesPayload,
  serializeNotesPayload,
  type QuickNoteItem,
} from '../../utils/notesUtils';
import { SafeMarkdownPreview, isSafeHttpUrl } from './SafeMarkdownPreview';
import { EmptyState } from '../ui/EmptyState';

export {
  SafeMarkdownPreview,
  createEmptyNote,
  getDisplayNoteTitle,
  isSafeHttpUrl,
  parseNotesPayload,
  serializeNotesPayload,
  type QuickNoteItem,
};

export const QuickNotesPanel: React.FC = () => {
  const api = useApi();
  const { activeTab } = useActiveTab();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [notes, setNotes] = useState<QuickNoteItem[]>(() => [createEmptyNote('note-1')]);
  const [activeId, setActiveId] = useState<string>('note-1');
  const [notesLoaded, setNotesLoaded] = useState(false);
  const [loadError, setLoadError] = useState(false);
  const [previewMode, setPreviewMode] = useState(false);
  const [savedIndicator, setSavedIndicator] = useState(false);
  const [searchQuery, setSearchQuery] = useState('');
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [deletedUndo, setDeletedUndo] = useState<{
    note: QuickNoteItem;
    index: number;
    placeholderId: string | null;
  } | null>(null);

  const apiRef = useLatestRef(api);
  const showToastRef = useLatestRef(showToast);
  const tRef = useLatestRef(t);
  const notesRef = useRef(notes);
  const activeIdRef = useRef(activeId);
  const notesLoadedRef = useRef(notesLoaded);
  const mountedRef = useRef(true);
  const undoTimerRef = useRef<number | null>(null);
  const instanceIdRef = useRef(`panel-${Math.random().toString(36).slice(2)}`);

  useEffect(() => {
    notesRef.current = notes;
  }, [notes]);
  useEffect(() => {
    activeIdRef.current = activeId;
  }, [activeId]);
  useEffect(() => {
    notesLoadedRef.current = notesLoaded;
  }, [notesLoaded]);

  const saveControllerRef = useRef(
    createNotesSaveController(
      async (serialized) => {
        await apiRef.current.notes.save(serialized);
        if (typeof window !== 'undefined') {
          window.dispatchEvent(
            new CustomEvent('aether:notes-updated', {
              detail: { sourceId: instanceIdRef.current, serialized },
            })
          );
        }
      },
      () => setSavedIndicator(true),
      () => showToastRef.current(tRef.current('common.actionFailed'), 'error')
    )
  );

  const loadNotes = useCallback(async () => {
    setLoadError(false);
    try {
      const raw = await api.notes.get();
      if (!mountedRef.current) return;
      const parsed = parseNotesPayload(raw);
      notesRef.current = parsed.notes;
      activeIdRef.current = parsed.activeId;
      notesLoadedRef.current = true;
      setNotes(parsed.notes);
      setActiveId(parsed.activeId);
      setNotesLoaded(true);
      setLoadError(false);
    } catch {
      if (!mountedRef.current) return;
      setLoadError(true);
      showToastRef.current(tRef.current('common.actionFailed'), 'error');
    }
  }, [api, showToastRef, tRef]);

  useEffect(() => {
    mountedRef.current = true;
    let active = true;
    const controller = saveControllerRef.current;
    api.notes
      .get()
      .then((raw) => {
        if (!active) return;
        const parsed = parseNotesPayload(raw);
        notesRef.current = parsed.notes;
        activeIdRef.current = parsed.activeId;
        notesLoadedRef.current = true;
        setNotes(parsed.notes);
        setActiveId(parsed.activeId);
        setNotesLoaded(true);
        setLoadError(false);
      })
      .catch(() => {
        if (active) {
          setLoadError(true);
          showToastRef.current(tRef.current('common.actionFailed'), 'error');
        }
      });

    const onNotesUpdated = (e: Event) => {
      const detail = (e as CustomEvent<{ sourceId?: string; serialized?: string }>).detail;
      if (!detail || detail.sourceId === instanceIdRef.current) return;
      controller.cancel();
      if (typeof detail.serialized === 'string') {
        const parsed = parseNotesPayload(detail.serialized);
        notesRef.current = parsed.notes;
        activeIdRef.current = parsed.activeId;
        notesLoadedRef.current = true;
        setNotes(parsed.notes);
        setActiveId(parsed.activeId);
        setNotesLoaded(true);
        return;
      }
      apiRef.current.notes
        .get()
        .then((raw) => {
          if (!active) return;
          const parsed = parseNotesPayload(raw);
          notesRef.current = parsed.notes;
          activeIdRef.current = parsed.activeId;
          notesLoadedRef.current = true;
          setNotes(parsed.notes);
          setActiveId(parsed.activeId);
          setNotesLoaded(true);
        })
        .catch((err) => logIgnoredError('QuickNotesPanel.syncReload', err));
    };

    window.addEventListener('aether:notes-updated', onNotesUpdated);
    return () => {
      active = false;
      mountedRef.current = false;
      window.removeEventListener('aether:notes-updated', onNotesUpdated);
      if (undoTimerRef.current !== null) {
        window.clearTimeout(undoTimerRef.current);
      }
      if (notesLoadedRef.current) {
        void controller.flush();
      } else {
        controller.cancel();
      }
    };
  }, [api, apiRef, showToastRef, tRef]);

  const scheduleSave = useCallback((nextNotes: QuickNoteItem[], nextActiveId: string) => {
    if (!notesLoadedRef.current) return;
    setSavedIndicator(false);
    saveControllerRef.current.schedule(serializeNotesPayload(nextNotes, nextActiveId), 300);
  }, []);

  const activeNote = useMemo(
    () => notes.find((n) => n.id === activeId) ?? notes[0],
    [notes, activeId]
  );

  const filteredNotes = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return notes;
    return notes.filter(
      (n) => n.title.toLowerCase().includes(q) || n.content.toLowerCase().includes(q)
    );
  }, [notes, searchQuery]);

  const wordCount = useMemo(() => {
    const raw = activeNote?.content.trim() ?? '';
    if (!raw) return 0;
    return raw.split(/\s+/).filter(Boolean).length;
  }, [activeNote?.content]);

  const canInsertPageLink = Boolean(
    activeTab && activeTab.url && !isInternalUrl(activeTab.url) && isSafeHttpUrl(activeTab.url)
  );

  const handleUpdateActive = (patch: Partial<Pick<QuickNoteItem, 'title' | 'content'>>) => {
    if (!notesLoaded || !activeNote) return;
    const nextNotes = notesRef.current.map((n) =>
      n.id === activeNote.id ? { ...n, ...patch, updatedAt: Date.now() } : n
    );
    notesRef.current = nextNotes;
    setNotes(nextNotes);
    scheduleSave(nextNotes, activeNote.id);
  };

  const handleSelectNote = (id: string) => {
    if (!notesLoaded) return;
    activeIdRef.current = id;
    setActiveId(id);
    setConfirmDeleteId(null);
    scheduleSave(notesRef.current, id);
  };

  const handleNewNote = () => {
    if (!notesLoaded) return;
    const created = createEmptyNote();
    const nextNotes = [created, ...notesRef.current];
    notesRef.current = nextNotes;
    activeIdRef.current = created.id;
    setNotes(nextNotes);
    setActiveId(created.id);
    setSearchQuery('');
    setPreviewMode(false);
    setConfirmDeleteId(null);
    scheduleSave(nextNotes, created.id);
  };

  const handleDeleteNote = (id: string) => {
    if (!notesLoaded) return;
    const currentNotes = notesRef.current;
    const idx = currentNotes.findIndex((n) => n.id === id);
    const removed = idx >= 0 ? currentNotes[idx] : undefined;
    const remaining = currentNotes.filter((n) => n.id !== id);
    const placeholder = remaining.length === 0 ? createEmptyNote() : null;
    const nextNotes = placeholder ? [placeholder] : remaining;
    const currentActiveId = activeIdRef.current;
    const nextActiveId = nextNotes.some((n) => n.id === currentActiveId)
      ? currentActiveId
      : (nextNotes[0]?.id ?? 'note-1');
    notesRef.current = nextNotes;
    activeIdRef.current = nextActiveId;
    setNotes(nextNotes);
    setActiveId(nextActiveId);
    setConfirmDeleteId(null);
    scheduleSave(nextNotes, nextActiveId);

    if (removed) {
      setDeletedUndo({
        note: removed,
        index: Math.max(0, idx),
        placeholderId: placeholder?.id ?? null,
      });
      if (undoTimerRef.current !== null) {
        window.clearTimeout(undoTimerRef.current);
      }
      undoTimerRef.current = window.setTimeout(() => {
        if (mountedRef.current) setDeletedUndo(null);
      }, 6000);
    }
  };

  const handleUndoDelete = () => {
    if (!deletedUndo) return;
    let base = notesRef.current;
    if (
      deletedUndo.placeholderId &&
      base.length === 1 &&
      base[0]?.id === deletedUndo.placeholderId &&
      !base[0].title.trim() &&
      !base[0].content.trim()
    ) {
      base = [];
    }
    const nextNotes = [...base];
    if (!nextNotes.some((n) => n.id === deletedUndo.note.id)) {
      const insertAt = Math.min(deletedUndo.index, nextNotes.length);
      nextNotes.splice(insertAt, 0, deletedUndo.note);
    }
    notesRef.current = nextNotes;
    activeIdRef.current = deletedUndo.note.id;
    setNotes(nextNotes);
    setActiveId(deletedUndo.note.id);
    setSearchQuery('');
    setDeletedUndo(null);
    if (undoTimerRef.current !== null) {
      window.clearTimeout(undoTimerRef.current);
      undoTimerRef.current = null;
    }
    scheduleSave(nextNotes, deletedUndo.note.id);
  };

  const handleInsertCurrentPageLink = () => {
    if (!activeNote || !activeTab || !canInsertPageLink) return;
    const rawTitle = (activeTab.title || activeTab.url).replace(/[\[\]\r\n]/g, ' ').trim();
    const linkMd = `[${rawTitle || activeTab.url}](${activeTab.url})`;
    const sep = activeNote.content && !activeNote.content.endsWith('\n') ? '\n' : '';
    handleUpdateActive({ content: `${activeNote.content}${sep}${linkMd}` });
    setPreviewMode(false);
  };

  const handleExportMd = () => {
    if (!activeNote) return;
    const title = getDisplayNoteTitle(activeNote, t('notes.untitled'));
    const mdBody = activeNote.title.trim()
      ? `# ${activeNote.title.trim()}\n\n${activeNote.content}`
      : activeNote.content;
    const safeFile =
      title
        .normalize('NFC')
        .replace(/[^\p{L}\p{N}_-]+/gu, '-')
        .replace(/^-+|-+$/g, '')
        .slice(0, 80) || 'quick-note';
    const blob = new Blob([mdBody], { type: 'text/markdown;charset=utf-8' });
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = `${safeFile}.md`;
    link.click();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  };

  return (
    <div className="h-full flex flex-col bg-tonal-surface-low text-chrome">
      {/* Header */}
      <div className="px-3 py-2.5 border-b border-[var(--aether-border)] bg-tonal-surface-lowest/75 flex items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-2 min-w-0">
          <div className="w-7 h-7 rounded-ae-md bg-tonal-teal-soft text-tonal-on-teal-soft flex items-center justify-center shrink-0">
            <StickyNote className="w-3.5 h-3.5" />
          </div>
          <h2 className="text-body font-bold truncate">{t('notes.title')}</h2>
        </div>

        <div className="flex items-center gap-1 shrink-0">
          {savedIndicator && (
            <span className="px-2 py-0.5 rounded-ae-sm text-micro font-semibold bg-tonal-teal-soft text-tonal-on-teal-soft me-0.5">
              {t('notes.saved')}
            </span>
          )}
          <button
            type="button"
            disabled={!notesLoaded}
            aria-label={t('notes.newNote')}
            title={t('notes.newNote')}
            onClick={handleNewNote}
            className="w-7 h-7 rounded-ae-md text-chrome-muted hover:text-chrome hover:bg-tonal-surface flex items-center justify-center transition-colors disabled:opacity-45"
          >
            <Plus className="w-3.5 h-3.5" />
          </button>
          {canInsertPageLink && (
            <button
              type="button"
              disabled={!notesLoaded}
              aria-label={t('notes.insertPageLink')}
              title={`${t('notes.insertPageLink')}: ${activeTab?.title || activeTab?.url || ''}`}
              onClick={handleInsertCurrentPageLink}
              className="w-7 h-7 rounded-ae-md text-chrome-muted hover:text-tonal-teal hover:bg-tonal-surface flex items-center justify-center transition-colors disabled:opacity-45"
            >
              <Link2 className="w-3.5 h-3.5" />
            </button>
          )}
          <button
            type="button"
            disabled={!notesLoaded}
            aria-label={t('notes.exportMd')}
            title={t('notes.exportMd')}
            onClick={handleExportMd}
            className="w-7 h-7 rounded-ae-md text-chrome-muted hover:text-chrome hover:bg-tonal-surface flex items-center justify-center transition-colors disabled:opacity-45"
          >
            <Download className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>

      {/* Main Content */}
      <div className="flex-1 min-h-0 flex flex-col p-3 gap-2.5">
        {loadError && !notesLoaded && (
          <div className="flex items-center justify-between gap-2 px-3 py-2 rounded-ae-lg bg-status-danger-bg border border-status-danger-border text-status-danger-fg text-micro shrink-0">
            <span>{t('common.actionFailed')}</span>
            <button
              type="button"
              onClick={() => void loadNotes()}
              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-ae-md bg-tonal-tile text-chrome font-semibold shadow-ae-rest shrink-0"
            >
              <RotateCcw className="w-3 h-3" />
              {t('common.retry')}
            </button>
          </div>
        )}

        {/* Note Search */}
        {notes.length > 1 && (
          <div className="flex items-center gap-2 h-8 px-2.5 rounded-ae-lg bg-tonal-tile border border-transparent focus-within:border-accent shadow-ae-rest shrink-0">
            <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
            <input
              type="text"
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder={t('common.search')}
              aria-label={t('common.search')}
              className="flex-1 min-w-0 bg-transparent text-caption focus-visible:outline-none placeholder:text-chrome-muted"
            />
            {searchQuery && (
              <button
                type="button"
                aria-label={t('common.clear')}
                onClick={() => setSearchQuery('')}
                className="min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-tonal-surface text-chrome-muted hover:text-chrome"
              >
                <X className="w-3 h-3" />
              </button>
            )}
          </div>
        )}

        {/* Undo Deleted Note Banner */}
        {deletedUndo && (
          <div className="flex items-center justify-between gap-2 px-3 py-1.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-micro shrink-0">
            <span className="truncate text-chrome-secondary">
              {getDisplayNoteTitle(deletedUndo.note, t('notes.untitled'))}
            </span>
            <button
              type="button"
              onClick={handleUndoDelete}
              className="inline-flex items-center gap-1 text-tonal-teal font-semibold hover:underline shrink-0"
            >
              <RotateCcw className="w-3 h-3" />
              {t('common.undo')}
            </button>
          </div>
        )}

        {/* Multi-note selector */}
        {filteredNotes.length === 0 ? (
          <EmptyState
            compact
            icon={<Search className="w-4 h-4" />}
            title={t('notes.noMatches')}
            className="py-3 shrink-0"
          />
        ) : (
          <div className="flex items-center gap-1.5 overflow-x-auto no-scrollbar pb-0.5 shrink-0">
            {filteredNotes.map((note) => {
              const isSelected = note.id === activeNote?.id;
              const isConfirming = confirmDeleteId === note.id;
              const label = getDisplayNoteTitle(note, t('notes.untitled'));
              return (
                <div
                  key={note.id}
                  className={`group flex items-center gap-1 h-7 ps-2.5 pe-1 rounded-ae-md text-micro shrink-0 max-w-[168px] transition-colors shadow-ae-rest ${
                    isSelected
                      ? 'bg-tonal-indigo text-tonal-on-indigo font-semibold'
                      : 'bg-tonal-tile text-chrome-secondary hover:text-chrome'
                  }`}
                >
                  <button
                    type="button"
                    onClick={() => handleSelectNote(note.id)}
                    className="truncate text-start flex-1 min-w-0"
                    title={label}
                  >
                    {label}
                  </button>
                  {isConfirming ? (
                    <div className="flex items-center gap-0.5 shrink-0">
                      <button
                        type="button"
                        aria-label={t('common.delete')}
                        title={t('common.delete')}
                        onClick={(e) => {
                          e.stopPropagation();
                          handleDeleteNote(note.id);
                        }}
                        className="min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs bg-status-danger-bg text-status-danger-fg"
                      >
                        <Check className="w-3 h-3" />
                      </button>
                      <button
                        type="button"
                        aria-label={t('common.cancel')}
                        title={t('common.cancel')}
                        onClick={(e) => {
                          e.stopPropagation();
                          setConfirmDeleteId(null);
                        }}
                        className="min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs opacity-75 hover:opacity-100"
                      >
                        <X className="w-3 h-3" />
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      aria-label={t('notes.deleteNote')}
                      title={t('notes.deleteNote')}
                      onClick={(e) => {
                        e.stopPropagation();
                        setConfirmDeleteId(note.id);
                      }}
                      className={`min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs shrink-0 ${
                        isSelected
                          ? 'opacity-75 hover:opacity-100'
                          : 'text-chrome-muted hover:text-status-danger-fg'
                      }`}
                    >
                      <Trash2 className="w-3 h-3" />
                    </button>
                  )}
                </div>
              );
            })}
          </div>
        )}

        {/* Note Title + Edit/Preview Segmented Control */}
        {activeNote && (
          <div className="flex items-center gap-1.5 shrink-0">
            <input
              type="text"
              readOnly={!notesLoaded}
              value={activeNote.title}
              onChange={(e) => handleUpdateActive({ title: e.target.value })}
              placeholder={t('notes.untitled')}
              aria-label={t('notes.untitled')}
              className="flex-1 min-w-0 h-8 px-2.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent text-caption font-semibold text-chrome placeholder:text-chrome-muted focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 shadow-ae-rest"
            />
            <div className="flex items-center p-0.5 rounded-ae-md bg-tonal-tile shadow-ae-rest shrink-0">
              <button
                type="button"
                aria-label={t('notes.edit')}
                title={t('notes.edit')}
                aria-pressed={!previewMode}
                onClick={() => setPreviewMode(false)}
                className={`p-1.5 rounded-ae-sm transition-colors ${
                  !previewMode
                    ? 'bg-tonal-indigo text-tonal-on-indigo'
                    : 'text-chrome-muted hover:text-chrome'
                }`}
              >
                <Pencil className="w-3.5 h-3.5" />
              </button>
              <button
                type="button"
                aria-label={t('notes.preview')}
                title={t('notes.preview')}
                aria-pressed={previewMode}
                onClick={() => setPreviewMode(true)}
                className={`p-1.5 rounded-ae-sm transition-colors ${
                  previewMode
                    ? 'bg-tonal-indigo text-tonal-on-indigo'
                    : 'text-chrome-muted hover:text-chrome'
                }`}
              >
                <Eye className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>
        )}

        {/* Editor or Safe Markdown Preview */}
        {previewMode ? (
          <div className="flex-1 w-full overflow-y-auto rounded-ae-lg bg-tonal-tile shadow-ae-rest p-3.5">
            <SafeMarkdownPreview
              content={activeNote?.content ?? ''}
              emptyPlaceholder={t('notes.placeholder')}
              copyLabel={t('markdown.copyCode')}
              copiedLabel={t('markdown.copied')}
              onOpenLink={(url) => {
                if (!isSafeNavigationUrl(url)) return;
                fireAndForgetIpc(api.tabs.create({ url, activate: true }), {
                  label: 'QuickNotesPanel.openLink',
                  notify: showToast,
                  errorMessage: t('common.actionFailed'),
                });
              }}
            />
          </div>
        ) : (
          <textarea
            aria-label={t('notes.title')}
            readOnly={!notesLoaded}
            value={activeNote?.content ?? ''}
            onChange={(e) => handleUpdateActive({ content: e.target.value })}
            onBlur={() => {
              if (notesLoadedRef.current) {
                void saveControllerRef.current.flush();
              }
            }}
            placeholder={t('notes.placeholder')}
            className="flex-1 w-full resize-none rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest p-3.5 text-caption leading-relaxed text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 placeholder:text-chrome-muted select-text"
          />
        )}

        {/* Footer stats */}
        <div className="flex items-center justify-between gap-2 text-micro text-chrome-muted px-0.5 shrink-0">
          <span className="font-mono tabular-nums font-medium">
            {wordCount} {t('reader.words')}
          </span>
          {canInsertPageLink && (
            <button
              type="button"
              onClick={handleInsertCurrentPageLink}
              className="inline-flex items-center gap-1 text-micro font-medium text-tonal-teal hover:underline min-w-0"
            >
              <Link2 className="w-3 h-3 shrink-0" />
              <span className="truncate max-w-[170px]">
                {activeTab?.title || t('notes.insertPageLink')}
              </span>
            </button>
          )}
        </div>
      </div>
    </div>
  );
};
