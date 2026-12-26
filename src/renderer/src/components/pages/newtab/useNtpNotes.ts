import { useEffect, useMemo, useRef, useState } from 'react';
import type React from 'react';
import type { AetherAPI } from '@shared/ipc';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import {
  createNotesSaveController,
  parseNotesPayload,
  serializeNotesPayload,
  updateActiveNoteContent,
  type NotesStateV2,
} from '../../../utils/notesUtils';

interface UseNtpNotesParams {
  api: AetherAPI;
  apiRef: React.RefObject<AetherAPI>;
  instanceIdRef: React.RefObject<string>;
  showToastRef: React.RefObject<(msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void>;
  tRef: React.RefObject<(key: string, params?: Record<string, string | number>) => string>;
  enabled: boolean;
}

export function useNtpNotes({
  api,
  apiRef,
  instanceIdRef,
  showToastRef,
  tRef,
  enabled,
}: UseNtpNotesParams) {
  const [notesState, setNotesState] = useState<NotesStateV2>(() => parseNotesPayload(''));
  const [notesLoaded, setNotesLoaded] = useState(false);
  const [noteSaved, setNoteSaved] = useState(false);
  const notesLoadedRef = useRef(false);
  const notesSeqRef = useRef(0);

  useEffect(() => {
    notesLoadedRef.current = notesLoaded;
  }, [notesLoaded]);

  const notesSaverRef = useRef(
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
      () => setNoteSaved(true),
      () => showToastRef.current(tRef.current('common.actionFailed'), 'error')
    )
  );

  useEffect(() => {
    if (!enabled) {
      notesSeqRef.current += 1;
      notesLoadedRef.current = false;
      setNotesLoaded(false);
      notesSaverRef.current.cancel();
      return;
    }
    let active = true;
    const initialSeq = ++notesSeqRef.current;
    notesLoadedRef.current = false;
    setNotesLoaded(false);
    api.notes
      .get()
      .then((txt) => {
        if (active && notesSeqRef.current === initialSeq) {
          notesSaverRef.current.cancel();
          setNotesState(parseNotesPayload(txt ?? ''));
          notesLoadedRef.current = true;
          setNotesLoaded(true);
        }
      })
      .catch((err) => {
        logIgnoredError('NewTabPage.loadNotes', err);
        if (active && notesSeqRef.current === initialSeq) {
          showToastRef.current(tRef.current('common.actionFailed'), 'error');
        }
      });

    const onNotesUpdated = (e: Event) => {
      const detail = (e as CustomEvent<{ sourceId?: string; serialized?: string }>).detail;
      if (!detail || detail.sourceId === instanceIdRef.current) return;
      const updateSeq = ++notesSeqRef.current;
      notesSaverRef.current.cancel();
      if (typeof detail.serialized === 'string') {
        setNotesState(parseNotesPayload(detail.serialized));
        notesLoadedRef.current = true;
        setNotesLoaded(true);
        return;
      }
      apiRef.current.notes
        .get()
        .then((txt) => {
          if (active && notesSeqRef.current === updateSeq) {
            notesSaverRef.current.cancel();
            setNotesState(parseNotesPayload(txt ?? ''));
            notesLoadedRef.current = true;
            setNotesLoaded(true);
          }
        })
        .catch((err) => logIgnoredError('NewTabPage.refreshNotes', err));
    };

    window.addEventListener('aether:notes-updated', onNotesUpdated);
    return () => {
      active = false;
      notesSeqRef.current += 1;
      window.removeEventListener('aether:notes-updated', onNotesUpdated);
      if (notesLoadedRef.current) {
        void notesSaverRef.current.flush();
      } else {
        notesSaverRef.current.cancel();
      }
    };
  }, [api, apiRef, instanceIdRef, showToastRef, tRef, enabled]);

  const activeNote = useMemo(
    () => notesState.notes.find((n) => n.id === notesState.activeId) ?? notesState.notes[0],
    [notesState]
  );

  const handleNoteChange = (nextText: string) => {
    if (!notesLoadedRef.current) return;
    const updated = updateActiveNoteContent(notesState, nextText);
    setNotesState({ notes: updated.notes, activeId: updated.activeId });
    setNoteSaved(false);
    notesSaverRef.current.schedule(updated.serialized, 350);
  };

  const handleSelectNote = (noteId: string) => {
    if (!notesLoadedRef.current) return;
    void notesSaverRef.current.flush();
    const nextState: NotesStateV2 = { ...notesState, activeId: noteId };
    setNotesState(nextState);
    notesSaverRef.current.schedule(serializeNotesPayload(nextState.notes, noteId), 150);
  };

  const handleBlurNote = () => {
    if (notesLoadedRef.current) {
      void notesSaverRef.current.flush();
    }
  };

  return {
    notesState,
    activeNote,
    notesLoaded,
    noteSaved,
    handleNoteChange,
    handleSelectNote,
    handleBlurNote,
  };
}
