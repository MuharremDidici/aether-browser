import React from 'react';
import { Globe, RotateCcw, StickyNote } from 'lucide-react';
import type { ClosedTabEntry, HistoryEntry } from '@shared/types';
import { getHostname, isSafeChromeImageSrc } from '../../../utils/format';
import { getDisplayNoteTitle, type NotesStateV2 } from '../../../utils/notesUtils';

interface NtpRecentStripProps {
  recentHistory: HistoryEntry[];
  closedTabs: ClosedTabEntry[];
  failedFavicons: Record<string, boolean>;
  onOpenUrl: (url: string) => void;
  onReopenClosed: () => void;
  onOpenHistory: () => void;
  onFaviconError: (id: string) => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const NtpRecentStrip: React.FC<NtpRecentStripProps> = ({
  recentHistory,
  closedTabs,
  failedFavicons,
  onOpenUrl,
  onReopenClosed,
  onOpenHistory,
  onFaviconError,
  t,
}) => (
  <section className="max-w-2xl mx-auto space-y-2">
    <div className="flex items-center justify-between gap-2 text-[11.5px] text-chrome-muted px-1">
      <span className="font-medium">{t('newtab.jumpBackIn')}</span>
      <div className="flex items-center gap-3">
        {closedTabs.length > 0 && (
          <button
            type="button"
            onClick={onReopenClosed}
            className="inline-flex items-center gap-1 text-[11px] font-medium text-accent hover:underline"
          >
            <RotateCcw className="w-3 h-3" />
            {t('newtab.reopen')}
          </button>
        )}
        <button
          type="button"
          onClick={onOpenHistory}
          className="text-[11px] font-medium text-accent hover:underline"
        >
          {t('menu.history')}
        </button>
      </div>
    </div>
    <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
      {recentHistory.slice(0, 4).map((entry) => (
        <button
          key={entry.id}
          type="button"
          onClick={() => onOpenUrl(entry.url)}
          className="flex items-center gap-2 px-2.5 py-2 rounded-r-md hover:bg-chrome-hover text-start transition-colors"
        >
          {isSafeChromeImageSrc(entry.favicon) && !failedFavicons[`hist-${entry.id}`] ? (
            <img
              src={entry.favicon}
              alt=""
              onError={() => onFaviconError(entry.id)}
              className="w-4 h-4 rounded-sm shrink-0 object-contain"
            />
          ) : (
            <Globe className="w-4 h-4 text-chrome-muted shrink-0" />
          )}
          <span className="text-[12px] text-chrome-secondary hover:text-chrome truncate">
            {entry.title || getHostname(entry.url) || entry.url}
          </span>
        </button>
      ))}
    </div>
  </section>
);

interface NtpNotesWidgetProps {
  notesState: NotesStateV2;
  activeNote: NotesStateV2['notes'][number];
  notesLoaded: boolean;
  noteSaved: boolean;
  onSelectNote: (noteId: string) => void;
  onNoteChange: (text: string) => void;
  onBlur: () => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const NtpNotesWidget: React.FC<NtpNotesWidgetProps> = ({
  notesState,
  activeNote,
  notesLoaded,
  noteSaved,
  onSelectNote,
  onNoteChange,
  onBlur,
  t,
}) => (
  <section className="max-w-xl mx-auto rounded-r-lg border border-chrome bg-chrome-surface p-3.5 space-y-2">
    <div className="flex items-center justify-between gap-2 text-[12px]">
      <span className="font-semibold tracking-tight flex items-center gap-2 text-chrome">
        <StickyNote className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />
        {t('notes.title')}
      </span>
      <div className="flex items-center gap-2">
        {notesState.notes.length > 1 && (
          <select
            aria-label={t('notes.title')}
            value={activeNote.id}
            onChange={(e) => onSelectNote(e.target.value)}
            className="px-2 py-1 rounded-r-sm bg-chrome-input border border-chrome text-[11px] text-chrome max-w-[160px] truncate focus-visible:outline-none focus-visible:border-accent"
          >
            {notesState.notes.map((note) => (
              <option key={note.id} value={note.id}>
                {getDisplayNoteTitle(note, t('notes.untitled'))}
              </option>
            ))}
          </select>
        )}
        {noteSaved && (
          <span className="px-2 py-0.5 rounded-full bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] text-[11px] font-medium">
            {t('notes.saved')}
          </span>
        )}
      </div>
    </div>
    <textarea
      rows={2}
      aria-label={t('notes.title')}
      readOnly={!notesLoaded}
      value={activeNote.content}
      onChange={(e) => onNoteChange(e.target.value)}
      onBlur={onBlur}
      placeholder={t('notes.placeholder')}
      className="aether-input w-full text-[12.5px] leading-relaxed resize-y"
    />
  </section>
);
