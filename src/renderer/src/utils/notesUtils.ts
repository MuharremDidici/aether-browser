import { logIgnoredError } from './logIgnoredError';

export interface QuickNoteItem {
  id: string;
  title: string;
  content: string;
  updatedAt: number;
}

export interface NotesStateV2 {
  notes: QuickNoteItem[];
  activeId: string;
}

interface NotesEnvelope {
  __aetherNotesV2: true;
  activeId?: string;
  notes: QuickNoteItem[];
}

export function createEmptyNote(id?: string): QuickNoteItem {
  return {
    id: id ?? `note-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
    title: '',
    content: '',
    updatedAt: Date.now(),
  };
}

const FORBIDDEN_NOTE_IDS = new Set(['__proto__', 'constructor', 'prototype']);

export function parseNotesPayload(raw: string): NotesStateV2 {
  const safeRaw = typeof raw === 'string' ? raw : '';
  const trimmed = safeRaw.trim();
  if (trimmed.startsWith('{')) {
    try {
      const parsed = JSON.parse(trimmed) as Partial<NotesEnvelope>;
      if (parsed && parsed.__aetherNotesV2 === true && Array.isArray(parsed.notes)) {
        const seenIds = new Set<string>();
        const valid: QuickNoteItem[] = [];
        for (const n of parsed.notes) {
          if (
            !n ||
            typeof n.id !== 'string' ||
            n.id.length === 0 ||
            FORBIDDEN_NOTE_IDS.has(n.id) ||
            seenIds.has(n.id) ||
            typeof n.content !== 'string'
          ) {
            continue;
          }
          seenIds.add(n.id);
          valid.push({
            id: n.id,
            title: typeof n.title === 'string' ? n.title : '',
            content: n.content,
            updatedAt:
              typeof n.updatedAt === 'number' && Number.isFinite(n.updatedAt)
                ? n.updatedAt
                : Date.now(),
          });
        }
        if (valid.length > 0) {
          const activeId =
            typeof parsed.activeId === 'string' && valid.some((n) => n.id === parsed.activeId)
              ? parsed.activeId
              : valid[0]!.id;
          return { notes: valid, activeId };
        }
        const empty = createEmptyNote('note-1');
        return { notes: [empty], activeId: empty.id };
      }
    } catch (err) {
      logIgnoredError('notesUtils.parseLegacyMigration', err);
    }
  }

  const migrated: QuickNoteItem = {
    id: 'note-1',
    title: '',
    content: safeRaw,
    updatedAt: Date.now(),
  };
  return { notes: [migrated], activeId: migrated.id };
}

export function serializeNotesPayload(notes: QuickNoteItem[], activeId: string): string {
  const safeNotes = notes.length > 0 ? notes : [createEmptyNote('note-1')];
  const resolvedActive = safeNotes.some((n) => n.id === activeId) ? activeId : safeNotes[0]!.id;
  const envelope: NotesEnvelope = {
    __aetherNotesV2: true,
    activeId: resolvedActive,
    notes: safeNotes,
  };
  return JSON.stringify(envelope);
}

/**
 * Safely updates the active note's content (and optional title) inside a V2 notes payload
 * without ever stripping sibling notes or overwriting V2 JSON with raw text.
 */
export function updateActiveNoteContent(
  rawOrState: string | NotesStateV2,
  patch: { content?: string; title?: string } | string
): NotesStateV2 & { serialized: string } {
  const state = typeof rawOrState === 'string' ? parseNotesPayload(rawOrState) : rawOrState;
  const normalizedPatch = typeof patch === 'string' ? { content: patch } : patch;
  const targetId = state.activeId || state.notes[0]?.id || 'note-1';
  const baseNotes = state.notes.length > 0 ? state.notes : [createEmptyNote(targetId)];
  const now = Date.now();

  let found = false;
  const nextNotes = baseNotes.map((n) => {
    if (n.id !== targetId) return n;
    found = true;
    return {
      ...n,
      ...(normalizedPatch.title !== undefined ? { title: normalizedPatch.title } : {}),
      ...(normalizedPatch.content !== undefined ? { content: normalizedPatch.content } : {}),
      updatedAt: now,
    };
  });

  if (!found) {
    nextNotes.unshift({
      id: targetId,
      title: normalizedPatch.title ?? '',
      content: normalizedPatch.content ?? '',
      updatedAt: now,
    });
  }

  return {
    notes: nextNotes,
    activeId: targetId,
    serialized: serializeNotesPayload(nextNotes, targetId),
  };
}

export function getDisplayNoteTitle(note: QuickNoteItem, untitledLabel: string): string {
  const explicit = note.title.trim();
  if (explicit) return explicit;
  const firstLine = note.content
    .split(/\r?\n/)
    .map((line) => line.trim())
    .find((line) => line.length > 0);
  if (!firstLine) return untitledLabel;
  return firstLine.replace(/^#{1,6}\s+/, '').slice(0, 48) || untitledLabel;
}

export interface NotesFlushController {
  schedule: (serialized: string, delayMs?: number) => void;
  flush: () => Promise<void>;
  cancel: () => void;
}

/**
 * Creates a debounced notes saver with an explicit flush() method so unmount / blur
 * immediately persists unsaved edits instead of dropping the pending timer.
 */
export function createNotesSaveController(
  saveFn: (serialized: string) => Promise<void>,
  onSaved?: () => void,
  onError?: (err: unknown) => void
): NotesFlushController {
  let timer: ReturnType<typeof setTimeout> | null = null;
  let pendingPayload: string | null = null;
  let inFlight: Promise<void> | null = null;
  let scheduleSeq = 0;
  let lastFailedSeq = -1;

  const drain = async (): Promise<void> => {
    while (pendingPayload !== null) {
      const payload = pendingPayload;
      const seqAtStart = scheduleSeq;
      pendingPayload = null;
      try {
        await saveFn(payload);
        if (pendingPayload === null && scheduleSeq === seqAtStart) {
          onSaved?.();
        }
      } catch (err) {
        lastFailedSeq = seqAtStart;
        if (pendingPayload === null && scheduleSeq === seqAtStart) {
          pendingPayload = payload;
        }
        onError?.(err);
        break;
      }
    }
  };

  const flush = (): Promise<void> => {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
    if (inFlight) {
      return inFlight.then(() =>
        pendingPayload !== null && lastFailedSeq !== scheduleSeq ? flush() : undefined
      );
    }
    if (pendingPayload === null) {
      return Promise.resolve();
    }
    const run = drain().finally(() => {
      if (inFlight === run) {
        inFlight = null;
      }
    });
    inFlight = run;
    return run;
  };

  const schedule = (serialized: string, delayMs = 300): void => {
    scheduleSeq += 1;
    pendingPayload = serialized;
    if (timer !== null) {
      clearTimeout(timer);
    }
    timer = setTimeout(() => {
      timer = null;
      void flush();
    }, delayMs);
  };

  const cancel = (): void => {
    scheduleSeq += 1;
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
    pendingPayload = null;
  };

  return { schedule, flush, cancel };
}
