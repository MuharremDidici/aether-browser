import React, { useCallback, useEffect, useRef, useState } from 'react';
import { RefreshCw, Trash2 } from 'lucide-react';
import type { SessionSnapshot } from '@shared/types';
import { useApi, useTabsList, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { formatDate } from '../../utils/format';
import { SettingCard } from './SettingsPrimitives';

export const StartupSessionsCard: React.FC = () => {
  const api = useApi();
  const { showToast } = useToast();
  const { tabs } = useTabsList();
  const { t, lang } = useI18n();

  const [sessions, setSessions] = useState<SessionSnapshot[]>([]);
  const [sessionsLoadError, setSessionsLoadError] = useState(false);
  const [sessionName, setSessionName] = useState('');
  const [sessionError, setSessionError] = useState('');
  const [confirmDeleteSessionId, setConfirmDeleteSessionId] = useState<string | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const loadSessions = useCallback(async () => {
    try {
      const list = await api.sessions.list();
      if (mountedRef.current) {
        setSessions(list);
        setSessionsLoadError(false);
      }
    } catch {
      if (mountedRef.current) {
        setSessions([]);
        setSessionsLoadError(true);
      }
    }
  }, [api]);

  useEffect(() => {
    void loadSessions();
  }, [loadSessions]);

  const handleSaveSession = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = sessionName.trim();
    if (!name) {
      setSessionError(t('sessions.namePlaceholder'));
      return;
    }
    const openList = tabs
      .filter((tb) => !tb.isPrivate)
      .map((tb) => ({ url: tb.url, title: tb.title }));
    if (openList.length === 0) {
      setSessionError(t('sessions.empty'));
      showToast(t('common.actionFailed'), 'error');
      return;
    }
    setSessionError('');
    try {
      await api.sessions.save(name, openList);
      setSessionName('');
      await loadSessions();
      showToast(t('sessions.savedToast'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  return (
    <SettingCard title={t('sessions.title')}>
      <form onSubmit={handleSaveSession} noValidate className="space-y-1.5">
        <div className="flex gap-2">
          <input
            required
            aria-label={t('sessions.namePlaceholder')}
            value={sessionName}
            onChange={(e) => {
              setSessionName(e.target.value);
              if (sessionError) setSessionError('');
            }}
            placeholder={t('sessions.namePlaceholder')}
            className="aether-input flex-1 min-w-0 text-caption"
          />
          <button type="submit" className="aether-btn-primary shrink-0">
            {t('sessions.saveCurrent')}
          </button>
        </div>
        {sessionError && (
          <p className="text-micro text-[var(--aether-danger-fg)]">{sessionError}</p>
        )}
      </form>
      {sessionsLoadError ? (
        <div
          role="alert"
          className="flex items-center justify-between gap-2 px-3 py-2 rounded-ae-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-caption text-[var(--aether-danger-fg)]"
        >
          <span>{t('common.actionFailed')}</span>
          <button
            type="button"
            onClick={() => void loadSessions()}
            className="aether-btn-secondary px-2.5 py-1 text-micro shrink-0"
          >
            <RefreshCw className="w-3 h-3" />
            {t('common.retry')}
          </button>
        </div>
      ) : sessions.length === 0 ? (
        <div className="text-caption text-chrome-muted py-2">{t('sessions.empty')}</div>
      ) : (
        <div className="space-y-2 pt-1">
          {sessions.map((s) => {
            const isConfirming = confirmDeleteSessionId === s.id;
            return (
              <div
                key={s.id}
                className="flex items-center justify-between gap-2 px-3.5 py-2.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest"
              >
                <div className="min-w-0 flex-1">
                  <div className="text-caption font-semibold truncate">{s.name}</div>
                  <div className="text-micro text-chrome-muted">
                    {t('workspace.tabsCount', { count: s.tabs.length })} ·{' '}
                    {formatDate(s.createdAt, lang)}
                  </div>
                </div>
                <div className="flex items-center gap-1.5 shrink-0">
                  <button
                    type="button"
                    onClick={async () => {
                      try {
                        await api.sessions.restore(s.id);
                        showToast(t('sessions.restoredToast'), 'success');
                      } catch {
                        showToast(t('common.actionFailed'), 'error');
                      }
                    }}
                    className="px-2.5 py-1 rounded-ae-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-micro font-semibold"
                  >
                    {t('sessions.restore')}
                  </button>
                  {isConfirming ? (
                    <div className="inline-flex items-center gap-1">
                      <button
                        type="button"
                        onClick={async () => {
                          try {
                            await api.sessions.delete(s.id);
                            setConfirmDeleteSessionId(null);
                            await loadSessions();
                          } catch {
                            showToast(t('common.actionFailed'), 'error');
                          }
                        }}
                        className="aether-btn-danger px-2 py-1 text-micro rounded-ae-md"
                      >
                        {t('common.confirm')}
                      </button>
                      <button
                        type="button"
                        onClick={() => setConfirmDeleteSessionId(null)}
                        className="aether-btn-secondary px-2 py-1 text-micro rounded-ae-md"
                      >
                        {t('common.cancel')}
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      aria-label={`${t('common.delete')} ${s.name}`}
                      onClick={() => setConfirmDeleteSessionId(s.id)}
                      className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      )}
    </SettingCard>
  );
};
