import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Download, Eye, Pencil, Plus, StickyNote, Trash2 } from 'lucide-react';
import { aetherExtras } from '../../services/aetherClient';
import { useSettings, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';

export interface QuickNoteItem {
  id: string;
  title: string;
  content: string;
  updatedAt: number;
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

export function parseNotesPayload(raw: string): { notes: QuickNoteItem[]; activeId: string } {
  const trimmed = raw.trim();
  if (trimmed.startsWith('{')) {
    try {
      const parsed = JSON.parse(trimmed) as Partial<NotesEnvelope>;
      if (parsed && parsed.__aetherNotesV2 === true && Array.isArray(parsed.notes)) {
        const valid = parsed.notes
          .filter(
            (n): n is QuickNoteItem =>
              Boolean(n) &&
              typeof n.id === 'string' &&
              typeof n.content === 'string'
          )
          .map((n) => ({
            id: n.id,
            title: typeof n.title === 'string' ? n.title : '',
            content: n.content,
            updatedAt: typeof n.updatedAt === 'number' ? n.updatedAt : Date.now(),
          }));
        if (valid.length > 0) {
          const activeId =
            typeof parsed.activeId === 'string' && valid.some((n) => n.id === parsed.activeId)
              ? parsed.activeId
              : valid[0].id;
          return { notes: valid, activeId };
        }
      }
    } catch {
      // fall through to legacy plain-text migration
    }
  }

  const migrated: QuickNoteItem = {
    id: 'note-1',
    title: '',
    content: raw,
    updatedAt: Date.now(),
  };
  return { notes: [migrated], activeId: migrated.id };
}

export function serializeNotesPayload(notes: QuickNoteItem[], activeId: string): string {
  const envelope: NotesEnvelope = {
    __aetherNotesV2: true,
    activeId,
    notes,
  };
  return JSON.stringify(envelope);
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

export function isSafeHttpUrl(rawUrl: string): boolean {
  const trimmed = rawUrl.trim();
  if (!/^https?:\/\//i.test(trimmed)) return false;
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === 'http:' || parsed.protocol === 'https:';
  } catch {
    return false;
  }
}

export function renderInlineMarkdown(
  text: string,
  onOpenLink?: (url: string) => void
): React.ReactNode[] {
  const nodes: React.ReactNode[] = [];
  const tokenRegex =
    /(`[^`\n]+`|\[[^\]\n]+\]\([^)\n]+\)|\*\*[^*\n]+\*\*|__[^_\n]+__|\*[^*\n]+\*|_[^_\n]+_)/g;
  let lastIndex = 0;
  let keyIdx = 0;

  for (const match of text.matchAll(tokenRegex)) {
    const idx = match.index ?? 0;
    if (idx > lastIndex) {
      nodes.push(text.slice(lastIndex, idx));
    }
    const token = match[0];

    if (token.startsWith('`') && token.endsWith('`') && token.length >= 2) {
      nodes.push(
        <code
          key={`ic-${keyIdx++}`}
          className="px-1 py-0.5 rounded bg-chrome-bg border border-chrome font-mono text-[11.5px] text-chrome"
        >
          {token.slice(1, -1)}
        </code>
      );
    } else if (token.startsWith('[')) {
      const sep = token.indexOf('](');
      const label = token.slice(1, sep);
      const url = token.slice(sep + 2, -1).trim();
      if (isSafeHttpUrl(url)) {
        nodes.push(
          <a
            key={`lnk-${keyIdx++}`}
            href={url}
            target="_blank"
            rel="noopener noreferrer"
            onClick={(e) => {
              if (onOpenLink) {
                e.preventDefault();
                onOpenLink(url);
              }
            }}
            className="text-accent underline underline-offset-2 hover:opacity-85 break-all"
          >
            {label}
          </a>
        );
      } else {
        nodes.push(token);
      }
    } else if (
      (token.startsWith('**') && token.endsWith('**')) ||
      (token.startsWith('__') && token.endsWith('__'))
    ) {
      nodes.push(
        <strong key={`b-${keyIdx++}`} className="font-semibold text-chrome">
          {token.slice(2, -2)}
        </strong>
      );
    } else if (
      (token.startsWith('*') && token.endsWith('*')) ||
      (token.startsWith('_') && token.endsWith('_'))
    ) {
      nodes.push(
        <em key={`i-${keyIdx++}`} className="italic">
          {token.slice(1, -1)}
        </em>
      );
    } else {
      nodes.push(token);
    }

    lastIndex = idx + token.length;
  }

  if (lastIndex < text.length) {
    nodes.push(text.slice(lastIndex));
  }

  return nodes;
}

export const SafeMarkdownPreview: React.FC<{
  content: string;
  emptyPlaceholder?: string;
  onOpenLink?: (url: string) => void;
}> = ({ content, emptyPlaceholder = '', onOpenLink }) => {
  const blocks = useMemo(() => {
    const lines = content.replace(/\r\n/g, '\n').split('\n');
    const out: React.ReactNode[] = [];
    let i = 0;
    let key = 0;

    while (i < lines.length) {
      const line = lines[i];
      const trimmed = line.trim();

      if (!trimmed) {
        i++;
        continue;
      }

      if (trimmed.startsWith('```')) {
        const codeLines: string[] = [];
        i++;
        while (i < lines.length && !lines[i].trim().startsWith('```')) {
          codeLines.push(lines[i]);
          i++;
        }
        if (i < lines.length) i++;
        out.push(
          <pre
            key={`pre-${key++}`}
            className="rounded-lg bg-chrome-bg border border-chrome p-2.5 overflow-x-auto text-[11.5px] font-mono text-chrome"
          >
            <code>{codeLines.join('\n')}</code>
          </pre>
        );
        continue;
      }

      const headingMatch = /^(#{1,3})\s+(.+)$/.exec(trimmed);
      if (headingMatch) {
        const level = headingMatch[1].length;
        const text = headingMatch[2];
        if (level === 1) {
          out.push(
            <h1 key={`h1-${key++}`} className="text-[15px] font-bold text-chrome pt-1">
              {renderInlineMarkdown(text, onOpenLink)}
            </h1>
          );
        } else if (level === 2) {
          out.push(
            <h2 key={`h2-${key++}`} className="text-[14px] font-semibold text-chrome pt-0.5">
              {renderInlineMarkdown(text, onOpenLink)}
            </h2>
          );
        } else {
          out.push(
            <h3 key={`h3-${key++}`} className="text-[13px] font-semibold text-chrome">
              {renderInlineMarkdown(text, onOpenLink)}
            </h3>
          );
        }
        i++;
        continue;
      }

      if (/^(-{3,}|\*{3,})$/.test(trimmed)) {
        out.push(<hr key={`hr-${key++}`} className="border-chrome my-2" />);
        i++;
        continue;
      }

      if (trimmed.startsWith('> ')) {
        const quoteLines: string[] = [];
        while (i < lines.length && lines[i].trim().startsWith('> ')) {
          quoteLines.push(lines[i].trim().slice(2));
          i++;
        }
        out.push(
          <blockquote
            key={`bq-${key++}`}
            className="border-l-2 border-[var(--aether-accent)] pl-2.5 text-chrome-muted italic space-y-1"
          >
            {quoteLines.map((ql, idx) => (
              <p key={idx}>{renderInlineMarkdown(ql, onOpenLink)}</p>
            ))}
          </blockquote>
        );
        continue;
      }

      if (/^[-*+]\s+/.test(trimmed)) {
        const items: string[] = [];
        while (i < lines.length && /^[-*+]\s+/.test(lines[i].trim())) {
          items.push(lines[i].trim().replace(/^[-*+]\s+/, ''));
          i++;
        }
        out.push(
          <ul key={`ul-${key++}`} className="list-disc pl-5 space-y-1">
            {items.map((item, idx) => (
              <li key={idx}>{renderInlineMarkdown(item, onOpenLink)}</li>
            ))}
          </ul>
        );
        continue;
      }

      if (/^\d+\.\s+/.test(trimmed)) {
        const items: string[] = [];
        while (i < lines.length && /^\d+\.\s+/.test(lines[i].trim())) {
          items.push(lines[i].trim().replace(/^\d+\.\s+/, ''));
          i++;
        }
        out.push(
          <ol key={`ol-${key++}`} className="list-decimal pl-5 space-y-1">
            {items.map((item, idx) => (
              <li key={idx}>{renderInlineMarkdown(item, onOpenLink)}</li>
            ))}
          </ol>
        );
        continue;
      }

      const paraLines: string[] = [trimmed];
      i++;
      while (
        i < lines.length &&
        lines[i].trim() !== '' &&
        !/^(#{1,3}\s+|```|>\s+|[-*+]\s+|\d+\.\s+|-{3,}$|\*{3,}$)/.test(lines[i].trim())
      ) {
        paraLines.push(lines[i].trim());
        i++;
      }
      out.push(
        <p key={`p-${key++}`} className="leading-relaxed">
          {renderInlineMarkdown(paraLines.join(' '), onOpenLink)}
        </p>
      );
    }

    return out;
  }, [content, onOpenLink]);

  if (!content.trim()) {
    return (
      <div className="text-[12px] text-chrome-muted italic">{emptyPlaceholder}</div>
    );
  }

  return <div className="space-y-2 text-[12.5px] text-chrome select-text">{blocks}</div>;
};

export const QuickNotesPanel: React.FC = () => {
  const { api } = useSettings();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [notes, setNotes] = useState<QuickNoteItem[]>(() => [createEmptyNote('note-1')]);
  const [activeId, setActiveId] = useState<string>('note-1');
  const [previewMode, setPreviewMode] = useState(false);
  const [savedIndicator, setSavedIndicator] = useState(false);
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    let active = true;
    aetherExtras.notes
      .get()
      .then((raw) => {
        if (!active) return;
        const parsed = parseNotesPayload(raw);
        setNotes(parsed.notes);
        setActiveId(parsed.activeId);
      })
      .catch(() => {
        if (active) showToast(t('common.actionFailed'), 'error');
      });
    return () => {
      active = false;
      if (timerRef.current) window.clearTimeout(timerRef.current);
    };
  }, [showToast, t]);

  const scheduleSave = useCallback(
    (nextNotes: QuickNoteItem[], nextActiveId: string) => {
      setSavedIndicator(false);
      if (timerRef.current) window.clearTimeout(timerRef.current);
      timerRef.current = window.setTimeout(async () => {
        try {
          await aetherExtras.notes.save(serializeNotesPayload(nextNotes, nextActiveId));
          setSavedIndicator(true);
        } catch {
          showToast(t('common.actionFailed'), 'error');
        }
      }, 300);
    },
    [showToast, t]
  );

  const activeNote = useMemo(
    () => notes.find((n) => n.id === activeId) ?? notes[0],
    [notes, activeId]
  );

  const handleUpdateActive = (patch: Partial<Pick<QuickNoteItem, 'title' | 'content'>>) => {
    if (!activeNote) return;
    const nextNotes = notes.map((n) =>
      n.id === activeNote.id ? { ...n, ...patch, updatedAt: Date.now() } : n
    );
    setNotes(nextNotes);
    scheduleSave(nextNotes, activeNote.id);
  };

  const handleSelectNote = (id: string) => {
    setActiveId(id);
    scheduleSave(notes, id);
  };

  const handleNewNote = () => {
    const created = createEmptyNote();
    const nextNotes = [created, ...notes];
    setNotes(nextNotes);
    setActiveId(created.id);
    setPreviewMode(false);
    scheduleSave(nextNotes, created.id);
  };

  const handleDeleteNote = (id: string) => {
    const remaining = notes.filter((n) => n.id !== id);
    const nextNotes = remaining.length > 0 ? remaining : [createEmptyNote()];
    const nextActiveId = nextNotes.some((n) => n.id === activeId) ? activeId : nextNotes[0].id;
    setNotes(nextNotes);
    setActiveId(nextActiveId);
    scheduleSave(nextNotes, nextActiveId);
  };

  const handleExportMd = () => {
    if (!activeNote) return;
    const title = getDisplayNoteTitle(activeNote, t('notes.untitled'));
    const mdBody = activeNote.title.trim()
      ? `# ${activeNote.title.trim()}\n\n${activeNote.content}`
      : activeNote.content;
    const safeFile =
      title
        .toLowerCase()
        .replace(/[^a-z0-9-_]+/gi, '-')
        .replace(/^-+|-+$/g, '') || 'quick-note';
    const blob = new Blob([mdBody], { type: 'text/markdown;charset=utf-8' });
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = `${safeFile}.md`;
    link.click();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  };

  return (
    <div className="h-full flex flex-col bg-chrome-bg text-chrome p-3 gap-2.5">
      <div className="flex items-center justify-between gap-2">
        <h2 className="text-[14px] font-bold flex items-center gap-2 min-w-0">
          <StickyNote className="w-4 h-4 text-[var(--aether-warning-fg)] shrink-0" />
          <span className="truncate">{t('notes.title')}</span>
        </h2>

        <div className="flex items-center gap-1 shrink-0">
          {savedIndicator && (
            <span className="text-[10px] text-[var(--aether-success-fg)] font-medium mr-1">
              {t('notes.saved')}
            </span>
          )}
          <button
            type="button"
            aria-label={t('notes.newNote')}
            title={t('notes.newNote')}
            onClick={handleNewNote}
            className="btn-ghost w-7 h-7"
          >
            <Plus className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            aria-label={previewMode ? t('notes.edit') : t('notes.preview')}
            title={previewMode ? t('notes.edit') : t('notes.preview')}
            aria-pressed={previewMode}
            onClick={() => setPreviewMode((p) => !p)}
            className={`btn-ghost w-7 h-7 ${previewMode ? 'bg-accent-soft text-accent' : ''}`}
          >
            {previewMode ? <Pencil className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
          </button>
          <button
            type="button"
            aria-label={t('notes.exportMd')}
            title={t('notes.exportMd')}
            onClick={handleExportMd}
            className="btn-ghost w-7 h-7"
          >
            <Download className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>

      {/* Multi-note selector */}
      <div className="flex items-center gap-1 overflow-x-auto no-scrollbar pb-0.5 shrink-0">
        {notes.map((note) => {
          const isSelected = note.id === activeNote?.id;
          const label = getDisplayNoteTitle(note, t('notes.untitled'));
          return (
            <div
              key={note.id}
              className={`group flex items-center gap-1 h-7 pl-2 pr-1 rounded-lg border text-[11px] shrink-0 max-w-[140px] transition-colors ${
                isSelected
                  ? 'bg-accent-soft border-accent text-accent font-semibold'
                  : 'bg-chrome-surface border-chrome text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
              }`}
            >
              <button
                type="button"
                onClick={() => handleSelectNote(note.id)}
                className="truncate text-left flex-1 min-w-0"
                title={label}
              >
                {label}
              </button>
              <button
                type="button"
                aria-label={t('notes.deleteNote')}
                title={t('notes.deleteNote')}
                onClick={(e) => {
                  e.stopPropagation();
                  handleDeleteNote(note.id);
                }}
                className="p-0.5 rounded text-chrome-muted hover:text-[var(--aether-danger-fg)] shrink-0"
              >
                <Trash2 className="w-2.5 h-2.5" />
              </button>
            </div>
          );
        })}
      </div>

      {/* Note Title */}
      {activeNote && (
        <input
          type="text"
          value={activeNote.title}
          onChange={(e) => handleUpdateActive({ title: e.target.value })}
          placeholder={t('notes.untitled')}
          aria-label={t('notes.untitled')}
          className="w-full h-8 px-2.5 rounded-lg bg-chrome-surface border border-chrome text-[12px] font-medium text-chrome outline-none focus:border-accent placeholder:text-chrome-muted shrink-0"
        />
      )}

      {/* Editor or Safe Markdown Preview */}
      {previewMode ? (
        <div className="flex-1 w-full overflow-y-auto rounded-xl bg-chrome-surface border border-chrome p-3">
          <SafeMarkdownPreview
            content={activeNote?.content ?? ''}
            emptyPlaceholder={t('notes.placeholder')}
            onOpenLink={(url) => void api.tabs.create({ url, activate: true })}
          />
        </div>
      ) : (
        <textarea
          value={activeNote?.content ?? ''}
          onChange={(e) => handleUpdateActive({ content: e.target.value })}
          placeholder={t('notes.placeholder')}
          className="flex-1 w-full resize-none rounded-xl bg-chrome-surface border border-chrome p-3 text-[13px] leading-relaxed text-chrome outline-none focus:border-accent placeholder:text-chrome-muted select-text"
        />
      )}
    </div>
  );
};
