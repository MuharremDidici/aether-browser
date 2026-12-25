import React from 'react';
import { StickyNote } from 'lucide-react';
import { getDisplayNoteTitle, type NotesStateV2 } from '../../../utils/notesUtils';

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
  <section className="max-w-xl mx-auto rounded-ae-lg border border-chrome bg-chrome-surface p-3.5 space-y-2">
    <div className="flex items-center justify-between gap-2 text-caption">
      <span className="font-semibold tracking-tight flex items-center gap-2 text-chrome">
        <StickyNote className="w-3.5 h-3.5 text-status-warning-fg" />
        {t('notes.title')}
      </span>
      <div className="flex items-center gap-2">
        {notesState.notes.length > 1 && (
          <select
            aria-label={t('notes.title')}
            value={activeNote.id}
            onChange={(e) => onSelectNote(e.target.value)}
            className="px-2 py-1 rounded-ae-sm bg-chrome-input border border-chrome text-micro text-chrome max-w-[160px] truncate focus-visible:outline-none focus-visible:border-accent"
          >
            {notesState.notes.map((note) => (
              <option key={note.id} value={note.id}>
                {getDisplayNoteTitle(note, t('notes.untitled'))}
              </option>
            ))}
          </select>
        )}
        {noteSaved && (
          <span className="px-2 py-0.5 rounded-ae-sm bg-status-success-bg text-status-success-fg text-micro font-medium">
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
      className="aether-input w-full text-caption leading-relaxed resize-y"
    />
  </section>
);
