import React from 'react';
import { RotateCcw, Save, Trash2 } from 'lucide-react';
import type { SessionSnapshot } from '@shared/types';
import { formatDate } from '../../../utils/format';

interface WorkspaceSessionsSectionProps {
  sessions: SessionSnapshot[];
  sessionName: string;
  isPrivateWorkspace: boolean;
  confirmDeleteSessionId: string | null;
  lang: string;
  onSessionNameChange: (value: string) => void;
  onSaveSession: (e: React.FormEvent) => void;
  onRestoreSession: (session: SessionSnapshot) => void;
  onRequestDeleteSession: (sessionId: string | null) => void;
  onConfirmDeleteSession: (sessionId: string) => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const WorkspaceSessionsSection: React.FC<WorkspaceSessionsSectionProps> = ({
  sessions,
  sessionName,
  isPrivateWorkspace,
  confirmDeleteSessionId,
  lang,
  onSessionNameChange,
  onSaveSession,
  onRestoreSession,
  onRequestDeleteSession,
  onConfirmDeleteSession,
  t,
}) => (
  <div
    id="aether-ws-tabpanel-sessions"
    role="tabpanel"
    aria-labelledby="aether-ws-tab-sessions"
    className="space-y-2.5"
  >
    <form onSubmit={onSaveSession} className="flex gap-1.5">
      <input
        aria-label={t('sessions.namePlaceholder')}
        value={sessionName}
        onChange={(e) => onSessionNameChange(e.target.value)}
        disabled={isPrivateWorkspace}
        placeholder={t('sessions.namePlaceholder')}
        className="aether-input flex-1 min-w-0 px-2.5 py-1.5 text-[12px] disabled:opacity-50"
      />
      <button
        type="submit"
        disabled={isPrivateWorkspace}
        aria-label={t('sessions.saveCurrent')}
        title={t('sessions.saveCurrent')}
        className="inline-flex items-center justify-center px-3 py-1.5 rounded-r-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 disabled:opacity-45 shrink-0"
      >
        <Save className="w-3.5 h-3.5" />
      </button>
    </form>

    {sessions.length === 0 ? (
      <div className="text-[12px] text-chrome-muted px-2 py-8 text-center">
        {t('sessions.empty')}
      </div>
    ) : (
      <div className="space-y-1.5">
        {sessions.map((s) => (
          <div
            key={s.id}
            className="group flex items-center justify-between gap-2 px-3 py-2.5 rounded-r-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] transition-colors"
          >
            <div className="min-w-0 flex-1">
              <div className="font-semibold truncate text-chrome">{s.name}</div>
              <div className="text-[11px] text-chrome-muted truncate font-mono tabular-nums">
                {t('workspace.tabsCount', { count: s.tabs.length })} · {formatDate(s.createdAt, lang)}
              </div>
            </div>
            <button
              type="button"
              aria-label={`${t('sessions.restore')}: ${s.name}`}
              title={t('sessions.restore')}
              onClick={() => onRestoreSession(s)}
              className="btn-ghost w-7 h-7 text-[var(--aether-tonal-teal)] shrink-0"
            >
              <RotateCcw className="w-3.5 h-3.5" />
            </button>
            {confirmDeleteSessionId === s.id ? (
              <div className="flex items-center gap-1 shrink-0">
                <button
                  type="button"
                  onClick={() => onConfirmDeleteSession(s.id)}
                  className="px-2 py-1 rounded-r-md bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[11px] font-semibold"
                >
                  {t('common.delete')}
                </button>
                <button
                  type="button"
                  onClick={() => onRequestDeleteSession(null)}
                  className="px-1.5 py-1 rounded-r-md bg-[var(--aether-tonal-surface)] text-[11px]"
                >
                  {t('common.cancel')}
                </button>
              </div>
            ) : (
              <button
                type="button"
                aria-label={`${t('common.delete')}: ${s.name}`}
                title={t('common.delete')}
                onClick={() => onRequestDeleteSession(s.id)}
                className="btn-ghost w-7 h-7 hover:bg-[var(--aether-danger-bg)] hover:text-[var(--aether-danger-fg)] shrink-0"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            )}
          </div>
        ))}
      </div>
    )}
  </div>
);
