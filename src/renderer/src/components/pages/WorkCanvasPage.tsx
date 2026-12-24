import React, { useCallback, useEffect, useMemo, useState } from 'react';
import {
  Compass,
  Copy,
  ExternalLink,
  EyeOff,
  FileCode2,
  Loader2,
  Lock,
  Play,
  Shield,
  Square,
  Table2,
} from 'lucide-react';
import type {
  WorkCanvas,
  WorkExpedition,
  WorkExpeditionStatus,
  WorkSourceCitation,
} from '@shared/types';
import {
  useApi,
  useSettingsCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { getHostname, isInternalUrl } from '../../utils/format';
import { isSafeHttpUrl } from '../../utils/navigation';
import { Checkbox } from '../Checkbox';

function getStatusBadgeMeta(
  status: WorkExpeditionStatus,
  tl: (key: string, fallback: string) => string
): { label: string; className: string } {
  switch (status) {
    case 'pending':
      return {
        label: tl('work.statusPending', 'Pending'),
        className: 'bg-[var(--aether-tonal-surface)] text-chrome-muted border border-[var(--aether-border)]',
      };
    case 'running':
      return {
        label: tl('work.statusRunning', 'Running'),
        className: 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] border border-transparent',
      };
    case 'paused-checkpoint':
      return {
        label: tl('work.statusPausedForCheckpoint', 'Checkpoint'),
        className: 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] border border-[var(--aether-warning-border)]',
      };
    case 'completed':
      return {
        label: tl('work.statusCompleted', 'Completed'),
        className: 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] border border-transparent',
      };
    case 'budget-exhausted':
      return {
        label: tl('work.statusBudgetExhausted', 'Budget Reached'),
        className: 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] border border-[var(--aether-warning-border)]',
      };
    case 'cancelled':
      return {
        label: tl('work.statusCancelled', 'Cancelled'),
        className: 'bg-[var(--aether-tonal-surface)] text-chrome-muted border border-[var(--aether-border)]',
      };
  }
}

function isExpeditionActive(status: WorkExpeditionStatus): boolean {
  return status === 'pending' || status === 'running' || status === 'paused-checkpoint';
}

function normalizeComparableUrl(raw: string): string | null {
  const safe = isSafeHttpUrl(raw);
  if (!safe) return null;
  try {
    const u = new URL(safe);
    const path = u.pathname === '/' ? '' : u.pathname;
    const hash =
      u.hash && (u.hash.startsWith('#/') || u.hash.startsWith('#!')) ? u.hash : '';
    return `${u.origin}${path}${u.search}${hash}`;
  } catch {
    return null;
  }
}

function urlsMatch(a: string, b: string): boolean {
  const na = normalizeComparableUrl(a);
  const nb = normalizeComparableUrl(b);
  return Boolean(na && nb && na === nb);
}

function formatCompactUrl(rawUrl: string): string {
  try {
    const u = new URL(rawUrl);
    const host = u.hostname.replace(/^www\./i, '');
    const path = u.pathname === '/' ? '' : u.pathname;
    return `${host}${path}` || rawUrl;
  } catch {
    return rawUrl;
  }
}

export const WorkCanvasPage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { tabs, workspaces, openInternalPage } = useTabsCore();
  const { showToast } = useToast();
  const { t } = useI18n();

  const tl = useCallback(
    (key: string, fallback: string) => {
      const val = t(key);
      return val === key ? fallback : val;
    },
    [t]
  );

  const [goal, setGoal] = useState('');
  const [selectedTabIds, setSelectedTabIds] = useState<string[]>([]);
  const [maxSteps, setMaxSteps] = useState<4 | 8 | 12>(8);
  const [expeditions, setExpeditions] = useState<WorkExpedition[]>([]);
  const [activeExpeditionId, setActiveExpeditionId] = useState<string | null>(null);
  const [canvas, setCanvas] = useState<WorkCanvas | null>(null);
  const [loading, setLoading] = useState(true);
  const [starting, setStarting] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [markdownPreview, setMarkdownPreview] = useState<string | null>(null);
  const [previewOpen, setPreviewOpen] = useState(false);

  const workCanvasGet = api.pilot?.workCanvasGet;
  const workExpeditionStart = api.pilot?.workExpeditionStart;
  const workExpeditionCancel = api.pilot?.workExpeditionCancel;
  const workCanvasExportMd = api.pilot?.workCanvasExportMd;
  const onWorkUpdated = api.on?.workUpdated;

  const workspaceMap = useMemo(() => {
    const map = new Map<string, (typeof workspaces)[number]>();
    for (const ws of workspaces) map.set(ws.id, ws);
    return map;
  }, [workspaces]);

  const eligibleTabs = useMemo(
    () => tabs.filter((tab) => !isInternalUrl(tab.url)),
    [tabs]
  );

  useEffect(() => {
    const validIds = new Set(eligibleTabs.map((tab) => tab.id));
    setSelectedTabIds((prev) => {
      if (prev.length === 0) return prev;
      const filtered = prev.filter((id) => validIds.has(id));
      return filtered.length === prev.length ? prev : filtered;
    });
  }, [eligibleTabs]);

  const applyWorkSnapshot = useCallback(
    (payload: {
      activeExpeditionId?: string | null;
      expeditions?: WorkExpedition[];
      expedition?: WorkExpedition | null;
      canvas?: WorkCanvas | null;
    }) => {
      if (Array.isArray(payload.expeditions)) {
        setExpeditions(payload.expeditions);
      } else if (payload.expedition) {
        const exp = payload.expedition;
        setExpeditions((prev) => {
          const idx = prev.findIndex((item) => item.id === exp.id);
          if (idx >= 0) {
            const next = [...prev];
            next[idx] = exp;
            return next;
          }
          return [exp, ...prev];
        });
      }
      if (payload.activeExpeditionId !== undefined) {
        setActiveExpeditionId(payload.activeExpeditionId);
      } else if (payload.expedition) {
        setActiveExpeditionId(payload.expedition.id);
      }
      if (payload.canvas !== undefined) {
        setCanvas(payload.canvas);
      }
    },
    []
  );

  const hydrateCanvas = useCallback(
    async (expeditionId?: string) => {
      if (settings.aiPosture === 'pure') {
        setLoading(false);
        return;
      }
      if (typeof workCanvasGet !== 'function') {
        setLoading(false);
        return;
      }
      setLoading(true);
      try {
        const res = await workCanvasGet(expeditionId);
        if (!res?.ok) {
          if (res?.error) showToast(res.error, 'error');
          return;
        }
        applyWorkSnapshot(res);
      } catch {
        showToast(tl('work.loadError', 'Unable to load Aether Work canvas.'), 'error');
      } finally {
        setLoading(false);
      }
    },
    [settings.aiPosture, workCanvasGet, applyWorkSnapshot, showToast, tl]
  );

  useEffect(() => {
    void hydrateCanvas();
  }, [hydrateCanvas]);

  useEffect(() => {
    if (settings.aiPosture === 'pure') return;
    const unsub = onWorkUpdated?.((payload) => {
      if (!payload || typeof payload !== 'object') return;
      applyWorkSnapshot(payload);
      if (payload.error) showToast(payload.error, 'error');
    });
    return () => {
      unsub?.();
    };
  }, [settings.aiPosture, onWorkUpdated, applyWorkSnapshot, showToast]);

  const activeExpedition = useMemo(() => {
    if (activeExpeditionId) {
      const found = expeditions.find((e) => e.id === activeExpeditionId);
      if (found) return found;
    }
    return expeditions[0] ?? null;
  }, [expeditions, activeExpeditionId]);

  const handleToggleTab = (tabId: string, checked: boolean) => {
    setSelectedTabIds((prev) => {
      if (checked) return prev.includes(tabId) ? prev : [...prev, tabId];
      return prev.filter((id) => id !== tabId);
    });
  };

  const handleStartExpedition = async (e: React.FormEvent) => {
    e.preventDefault();
    if (starting) return;
    const trimmedGoal = goal.trim();
    if (!trimmedGoal) {
      showToast(tl('work.goalRequired', 'Enter a research goal first.'), 'error');
      return;
    }
    if (selectedTabIds.length === 0) {
      showToast(tl('work.tabRequired', 'Select at least one open web tab.'), 'error');
      return;
    }
    if (typeof workExpeditionStart !== 'function') {
      showToast(tl('work.unavailable', 'Aether Work backend is unavailable.'), 'error');
      return;
    }
    setStarting(true);
    try {
      const res = await workExpeditionStart({
        goal: trimmedGoal,
        tabIds: selectedTabIds,
        maxSteps,
      });
      if (!res?.ok) {
        showToast(res?.error || tl('work.unavailable', 'Aether Work backend is unavailable.'), 'error');
        return;
      }
      applyWorkSnapshot(res);
      setPreviewOpen(false);
      setMarkdownPreview(null);
      showToast(tl('work.expeditionStarted', 'Work expedition started.'), 'success');
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tl('work.unavailable', 'Aether Work backend is unavailable.'),
        'error'
      );
    } finally {
      setStarting(false);
    }
  };

  const handleCancelExpedition = async () => {
    if (!activeExpedition || cancelling) return;
    if (typeof workExpeditionCancel !== 'function') {
      showToast(tl('work.unavailable', 'Aether Work backend is unavailable.'), 'error');
      return;
    }
    setCancelling(true);
    try {
      const res = await workExpeditionCancel(activeExpedition.id);
      if (!res?.ok) {
        showToast(res?.error || tl('work.unavailable', 'Aether Work backend is unavailable.'), 'error');
        return;
      }
      if (res.expedition) {
        applyWorkSnapshot({ expedition: res.expedition });
      }
      showToast(tl('work.expeditionCancelled', 'Work expedition cancelled.'), 'info');
    } catch {
      showToast(tl('work.unavailable', 'Aether Work backend is unavailable.'), 'error');
    } finally {
      setCancelling(false);
    }
  };

  const handleExportMarkdown = async () => {
    if (!activeExpedition || exporting) return;
    if (typeof workCanvasExportMd !== 'function') {
      showToast(tl('work.unavailable', 'Aether Work backend is unavailable.'), 'error');
      return;
    }
    setExporting(true);
    try {
      const res = await workCanvasExportMd(activeExpedition.id);
      if (!res?.ok || typeof res.markdown !== 'string') {
        showToast(res?.error || tl('work.unavailable', 'Aether Work backend is unavailable.'), 'error');
        return;
      }
      setMarkdownPreview(res.markdown);
      setPreviewOpen(true);
      if (navigator.clipboard?.writeText) {
        try {
          await navigator.clipboard.writeText(res.markdown);
          showToast(tl('work.exportCopied', 'Comparison matrix copied as Markdown.'), 'success');
        } catch {
          // preview is still opened
        }
      }
    } catch {
      showToast(tl('work.unavailable', 'Aether Work backend is unavailable.'), 'error');
    } finally {
      setExporting(false);
    }
  };

  const handleOpenUrl = useCallback(
    async (rawUrl: string, preferredTabId?: string) => {
      const safeUrl = isSafeHttpUrl(rawUrl);
      if (!safeUrl) {
        showToast(tl('work.citationInvalidUrl', 'Blocked unsafe citation URL.'), 'error');
        return;
      }
      const preferredMatch = preferredTabId
        ? tabs.find((tab) => tab.id === preferredTabId && urlsMatch(tab.url, safeUrl))
        : undefined;
      const existing = preferredMatch ?? tabs.find((tab) => urlsMatch(tab.url, safeUrl));
      try {
        if (existing) {
          await api.tabs.activate(existing.id);
        } else {
          await api.tabs.create({ url: safeUrl, activate: true });
        }
      } catch {
        showToast(tl('common.actionFailed', 'Action failed'), 'error');
      }
    },
    [api, tabs, showToast, tl]
  );

  const handleOpenCitation = useCallback(
    (citation: WorkSourceCitation) => handleOpenUrl(citation.url, citation.tabId),
    [handleOpenUrl]
  );

  if (settings.aiPosture === 'pure') {
    return (
      <div className="h-full flex items-center justify-center bg-[var(--aether-tonal-surface-lowest)] text-chrome p-6">
        <div
          data-testid="work-pure-locked"
          className="max-w-md w-full rounded-r-xl bg-tonal-tile shadow-[var(--aether-shadow-rest)] border border-[var(--aether-border)] p-6 space-y-4 text-center"
        >
          <div className="w-11 h-11 rounded-r-lg bg-[var(--aether-tonal-surface)] text-chrome-muted flex items-center justify-center mx-auto">
            <Lock aria-hidden="true" className="w-5 h-5" />
          </div>
          <div className="space-y-1.5">
            <h1 className="text-[16px] font-bold text-chrome">
              {tl('work.lockedTitle', 'Aether Work is paused in Pure Mode')}
            </h1>
            <p className="text-[12.5px] text-chrome-muted leading-relaxed">
              {tl(
                'work.lockedDescription',
                'Switch to Assist or Pilot posture in AI Settings to run isolated research expeditions and build comparison matrices.'
              )}
            </p>
          </div>
          <button
            type="button"
            onClick={() => void openInternalPage('aether://settings?section=ai')}
            className="inline-flex items-center justify-center gap-1.5 px-4 py-2 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 transition-opacity"
          >
            {tl('work.openAiSettings', 'Open AI Settings')}
          </button>
        </div>
      </div>
    );
  }

  const activeStatusMeta = activeExpedition
    ? getStatusBadgeMeta(activeExpedition.status, tl)
    : null;
  const containerBadge = activeExpedition
    ? activeExpedition.containerId.startsWith('ws-pilot-')
      ? activeExpedition.containerId
      : `ws-pilot-${activeExpedition.id}`
    : null;
  const hasAnyRowUrl = Boolean(
    canvas?.rows.some((row) => Boolean(row.url && isSafeHttpUrl(row.url)))
  );

  return (
    <div
      className={`h-full overflow-y-auto bg-[var(--aether-tonal-surface-lowest)] text-chrome ${compact ? 'p-3' : 'p-5 sm:p-7'}`}
    >
      <div className={`${compact ? 'w-full' : 'max-w-[1380px] mx-auto w-full'} space-y-5`}>
        <header className="flex items-start justify-between gap-4 flex-wrap">
          <div className="flex items-center gap-3 min-w-0">
            <div className="w-10 h-10 rounded-r-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center shrink-0">
              <Compass aria-hidden="true" className="w-5 h-5" />
            </div>
            <div className="min-w-0">
              <h1 className="text-[20px] font-bold tracking-tight text-chrome truncate">
                {tl('work.title', 'Aether Work')}
              </h1>
              <p className="text-[12.5px] text-chrome-muted">
                {tl(
                  'work.subtitle',
                  'Isolated multi-tab research canvas and structured comparison matrix.'
                )}
              </p>
            </div>
          </div>
          {loading && <Loader2 aria-hidden="true" className="w-4 h-4 animate-spin text-chrome-muted mt-2" />}
        </header>

        <form
          onSubmit={(e) => void handleStartExpedition(e)}
          className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] border border-[var(--aether-border)] p-4 space-y-3.5"
        >
          <div className="grid grid-cols-1 lg:grid-cols-[1fr_auto] gap-3 items-end">
            <label className="block space-y-1">
              <span className="text-[11px] font-semibold uppercase tracking-wider text-chrome-muted">
                {tl('work.goalLabel', 'Research Goal')}
              </span>
              <input
                type="text"
                value={goal}
                maxLength={500}
                onChange={(e) => setGoal(e.target.value)}
                placeholder={tl(
                  'work.goalPlaceholder',
                  'Compare pricing, features, and limits across selected tabs…'
                )}
                className="w-full px-3 py-2 rounded-r-md bg-[var(--aether-tonal-surface)] border border-transparent focus:border-[var(--aether-tonal-indigo)] text-[12.5px] text-chrome placeholder:text-chrome-muted focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
              />
            </label>

            <div className="flex items-end gap-2">
              <label className="space-y-1">
                <span className="block text-[11px] font-semibold uppercase tracking-wider text-chrome-muted">
                  {tl('work.budgetLabel', 'Step Budget')}
                </span>
                <select
                  aria-label={tl('work.budgetLabel', 'Step Budget')}
                  value={maxSteps}
                  onChange={(e) => setMaxSteps(Number(e.target.value) as 4 | 8 | 12)}
                  className="px-2.5 py-2 rounded-r-md bg-[var(--aether-tonal-surface)] border border-[var(--aether-border)] font-mono tabular-nums text-[12px] text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
                >
                  {([4, 8, 12] as const).map((budget) => (
                    <option key={budget} value={budget}>
                      {budget} {tl('work.stepsUnit', 'steps')}
                    </option>
                  ))}
                </select>
              </label>

              <button
                type="submit"
                disabled={starting}
                className="inline-flex items-center gap-1.5 px-4 py-2 rounded-r-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 transition-opacity shrink-0 disabled:opacity-45"
              >
                {starting ? (
                  <Loader2 aria-hidden="true" className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <Play aria-hidden="true" className="w-3.5 h-3.5 fill-current" />
                )}
                <span>
                  {starting
                    ? tl('work.startingExpedition', 'Starting…')
                    : tl('work.startExpedition', 'Start Expedition')}
                </span>
              </button>
            </div>
          </div>

          <div className="space-y-1.5">
            <div className="flex items-center justify-between text-[11px] text-chrome-muted">
              <span className="font-semibold uppercase tracking-wider">
                {tl('work.selectTabsLabel', 'Source Tabs')}
              </span>
              <span className="font-mono tabular-nums">
                {selectedTabIds.length} {tl('work.selectedTabsCount', 'selected')}
              </span>
            </div>
            {eligibleTabs.length === 0 ? (
              <p className="text-[12px] text-chrome-muted py-1">
                {tl('work.noEligibleTabs', 'Open one or more web pages to start an expedition.')}
              </p>
            ) : (
              <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-1.5 max-h-40 overflow-y-auto pr-1">
                {eligibleTabs.map((tab) => {
                  const ws = workspaceMap.get(tab.workspaceId);
                  const isPrivate = Boolean(tab.isPrivate || ws?.isPrivate);
                  const isStrict = Boolean(ws?.strictIsolation);
                  const host = getHostname(tab.url);
                  const title = tab.title?.trim() || host || tab.url;
                  return (
                    <div
                      key={tab.id}
                      className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-[8px] bg-[var(--aether-tonal-surface)]"
                    >
                      <Checkbox
                        checked={selectedTabIds.includes(tab.id)}
                        onChange={(checked) => handleToggleTab(tab.id, checked)}
                        label={
                          <span className="min-w-0 block">
                            <span className="block text-[11.5px] font-medium text-chrome truncate">
                              {title}
                            </span>
                            <span className="block text-[11px] font-mono text-chrome-muted truncate">
                              {host}
                            </span>
                          </span>
                        }
                      />
                      <div className="flex items-center gap-1 shrink-0">
                        {isPrivate && (
                          <span className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded-full bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[11px] font-medium text-[var(--aether-warning-fg)]">
                            <EyeOff aria-hidden="true" className="w-2.5 h-2.5" />
                            <span>{tl('work.privateBadge', 'Private')}</span>
                          </span>
                        )}
                        {isStrict && (
                          <span className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-medium">
                            <Shield aria-hidden="true" className="w-2.5 h-2.5" />
                            <span>{tl('work.strictBadge', 'Strict')}</span>
                          </span>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        </form>

        {activeExpedition && (
          <section className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] border border-[var(--aether-border)] p-4 space-y-3">
            <div className="flex items-start justify-between gap-3 flex-wrap">
              <div className="space-y-1 min-w-0 flex-1">
                <h2 className="text-[14px] font-bold text-chrome break-words">
                  {activeExpedition.goal}
                </h2>
                <div className="flex items-center gap-2 flex-wrap text-[11px]">
                  {containerBadge && (
                    <span
                      title={tl('work.isolationLabel', 'Isolated container')}
                      className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-[var(--aether-tonal-surface)] border border-[var(--aether-border)] font-mono text-chrome-secondary"
                    >
                      <Shield aria-hidden="true" className="w-3 h-3 text-[var(--aether-tonal-teal)]" />
                      <span>{containerBadge}</span>
                    </span>
                  )}
                  {activeStatusMeta && (
                    <span
                      className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full font-semibold ${activeStatusMeta.className}`}
                    >
                      {activeStatusMeta.label}
                    </span>
                  )}
                  <span className="font-mono tabular-nums text-chrome-muted">
                    {activeExpedition.stepsUsed} / {activeExpedition.maxSteps}
                  </span>
                </div>
              </div>

              <div className="flex items-center gap-1.5 shrink-0 flex-wrap">
                {isExpeditionActive(activeExpedition.status) && (
                  <button
                    type="button"
                    disabled={cancelling}
                    onClick={() => void handleCancelExpedition()}
                    className="aether-btn-danger inline-flex items-center gap-1 px-3 py-1.5 text-[11.5px] font-semibold disabled:opacity-45"
                  >
                    <Square aria-hidden="true" className="w-3 h-3 fill-current" />
                    <span>{tl('work.cancelExpedition', 'Cancel')}</span>
                  </button>
                )}
                <button
                  type="button"
                  disabled={exporting}
                  onClick={() => void handleExportMarkdown()}
                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-r-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11.5px] font-semibold hover:opacity-90 transition-opacity disabled:opacity-45"
                >
                  {exporting ? (
                    <Loader2 aria-hidden="true" className="w-3.5 h-3.5 animate-spin" />
                  ) : (
                    <Copy aria-hidden="true" className="w-3.5 h-3.5" />
                  )}
                  <span>{tl('work.exportMarkdown', 'Export Markdown')}</span>
                </button>
                {markdownPreview !== null && (
                  <button
                    type="button"
                    onClick={() => setPreviewOpen((v) => !v)}
                    className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-r-md bg-[var(--aether-tonal-surface)] text-chrome text-[11.5px] font-medium"
                  >
                    <FileCode2 aria-hidden="true" className="w-3.5 h-3.5" />
                    <span>
                      {previewOpen
                        ? tl('work.hidePreview', 'Hide Markdown')
                        : tl('work.showPreview', 'Markdown Preview')}
                    </span>
                  </button>
                )}
              </div>
            </div>

            {previewOpen && markdownPreview !== null && (
              <pre
                data-testid="work-markdown-preview"
                className="p-3 rounded-[8px] bg-[var(--aether-tonal-surface)] border border-[var(--aether-border)] text-[11.5px] font-mono text-chrome-secondary overflow-x-auto max-h-60 whitespace-pre-wrap"
              >
                {markdownPreview}
              </pre>
            )}
          </section>
        )}

        <div className="grid grid-cols-1 xl:grid-cols-[1fr_320px] gap-4 items-start">
          <section className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] border border-[var(--aether-border)] p-4 space-y-3 min-w-0">
            <div className="flex items-center gap-2">
              <Table2 aria-hidden="true" className="w-4 h-4 text-[var(--aether-tonal-indigo)] shrink-0" />
              <h2 className="text-[14px] font-bold text-chrome truncate">
                {canvas?.title || tl('work.canvasTitle', 'Comparison Matrix')}
              </h2>
            </div>

            {!canvas || canvas.columns.length === 0 || canvas.rows.length === 0 ? (
              <div className="py-10 px-4 text-center space-y-1.5">
                <div className="text-[13px] font-semibold text-chrome">
                  {tl('work.emptyCanvasTitle', 'No comparison canvas yet')}
                </div>
                <p className="text-[12px] text-chrome-muted max-w-md mx-auto">
                  {tl(
                    'work.emptyCanvasDescription',
                    'Select open tabs, describe your research goal, and start an expedition to synthesize a cited matrix.'
                  )}
                </p>
              </div>
            ) : (
              <div className="overflow-x-auto">
                <table
                  data-testid="work-comparison-table"
                  className="w-full text-left border-collapse text-[12px]"
                >
                  <thead>
                    <tr className="border-b border-[var(--aether-border)]">
                      <th className="py-2 pr-3 font-semibold text-[11px] uppercase tracking-wider text-chrome-muted whitespace-nowrap">
                        {tl('work.entityColumn', 'Entity')}
                      </th>
                      {canvas.columns.map((col) => (
                        <th
                          key={col}
                          className="py-2 px-3 font-semibold text-[11px] uppercase tracking-wider text-chrome-muted whitespace-nowrap"
                        >
                          {col}
                        </th>
                      ))}
                      {hasAnyRowUrl && (
                        <th className="py-2 pl-3 font-semibold text-[11px] uppercase tracking-wider text-chrome-muted whitespace-nowrap">
                          {tl('work.linkColumn', 'Link')}
                        </th>
                      )}
                    </tr>
                  </thead>
                  <tbody>
                    {canvas.rows.map((row, rowIdx) => {
                      const safeRowUrl = row.url ? isSafeHttpUrl(row.url) : null;
                      const rowQuote =
                        row.cells
                          .flatMap((c) => c.citations)
                          .find((c) => safeRowUrl && urlsMatch(c.url, safeRowUrl) && c.quote?.trim())
                          ?.quote?.trim() || '';
                      return (
                        <tr
                          key={`${row.entity}-${rowIdx}`}
                          className="border-b border-[var(--aether-border)]/70 last:border-b-0 align-top"
                        >
                          <td className="py-2.5 pr-3 font-semibold text-chrome max-w-[280px]">
                            {safeRowUrl ? (
                              <button
                                type="button"
                                title={safeRowUrl}
                                onClick={() => void handleOpenUrl(safeRowUrl)}
                                className="group inline-flex items-start gap-1.5 text-left text-chrome hover:text-[var(--aether-tonal-indigo)] hover:underline transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 rounded-sm"
                              >
                                <span className="break-words">{row.entity}</span>
                                <ExternalLink
                                  aria-hidden="true"
                                  className="w-3 h-3 shrink-0 mt-0.5 opacity-60 group-hover:opacity-100"
                                />
                              </button>
                            ) : (
                              <span className="break-words">{row.entity}</span>
                            )}
                          </td>
                          {canvas.columns.map((col, colIdx) => {
                            const cell = row.cells[colIdx];
                            const visibleCitations =
                              cell?.citations?.filter(
                                (citation) =>
                                  !(colIdx === 0 && safeRowUrl && urlsMatch(citation.url, safeRowUrl))
                              ) ?? [];
                            return (
                              <td key={col} className="py-2.5 px-3 text-chrome-secondary min-w-[160px]">
                                <div className="space-y-1.5">
                                  <div className="break-words">{cell?.value || '—'}</div>
                                  {visibleCitations.length > 0 && (
                                    <div className="flex flex-wrap gap-1">
                                      {visibleCitations.map((citation, cIdx) => {
                                        const safe = isSafeHttpUrl(citation.url);
                                        return (
                                          <button
                                            key={`${citation.tabId}-${citation.url}-${cIdx}`}
                                            type="button"
                                            disabled={!safe}
                                            title={citation.quote || citation.url}
                                            onClick={() => void handleOpenCitation(citation)}
                                            className="inline-flex items-center gap-1 max-w-[200px] px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-teal-soft)] hover:text-[var(--aether-tonal-on-teal-soft)] border border-[var(--aether-border)] text-[11px] text-chrome-secondary transition-colors disabled:opacity-45"
                                          >
                                            <ExternalLink aria-hidden="true" className="w-2.5 h-2.5 shrink-0" />
                                            <span className="truncate">
                                              {citation.title?.trim() || getHostname(citation.url)}
                                            </span>
                                          </button>
                                        );
                                      })}
                                    </div>
                                  )}
                                </div>
                              </td>
                            );
                          })}
                          {hasAnyRowUrl && (
                            <td className="py-2.5 pl-3 whitespace-nowrap">
                              {safeRowUrl ? (
                                <button
                                  type="button"
                                  data-testid={`work-row-link-${rowIdx}`}
                                  title={rowQuote ? `${rowQuote}\n${safeRowUrl}` : safeRowUrl}
                                  onClick={() => void handleOpenUrl(safeRowUrl)}
                                  className="inline-flex items-center gap-1 max-w-[220px] px-2 py-1 rounded-full bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-teal-soft)] hover:text-[var(--aether-tonal-on-teal-soft)] border border-[var(--aether-border)] font-mono text-[11px] text-chrome-secondary transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
                                >
                                  <ExternalLink aria-hidden="true" className="w-3 h-3 shrink-0" />
                                  <span className="truncate">{formatCompactUrl(safeRowUrl)}</span>
                                </button>
                              ) : (
                                <span className="text-chrome-muted">—</span>
                              )}
                            </td>
                          )}
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            )}
          </section>

          <aside className="space-y-4 min-w-0">
            <section className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] border border-[var(--aether-border)] p-4 space-y-2.5">
              <h2 className="text-[12px] font-bold uppercase tracking-wider text-chrome-muted">
                {tl('work.stepLogTitle', 'Expedition Steps')}
              </h2>
              {!activeExpedition || activeExpedition.steps.length === 0 ? (
                <p className="text-[11.5px] text-chrome-muted">
                  {tl('work.noStepsYet', 'No expedition steps recorded yet.')}
                </p>
              ) : (
                <ol className="max-h-64 overflow-y-auto space-y-1.5">
                  {activeExpedition.steps.map((step) => (
                    <li
                      key={`${step.stepIndex}-${step.timestampUnix}`}
                      className="px-2.5 py-2 rounded-[8px] bg-[var(--aether-tonal-surface)] space-y-0.5 text-[11px]"
                    >
                      <div className="flex items-center gap-1.5 font-mono text-chrome-muted">
                        <span className="font-semibold">#{step.stepIndex}</span>
                        <span className="truncate text-chrome">{step.action}</span>
                      </div>
                      <p className="text-chrome-secondary break-words">{step.summary}</p>
                      {step.targetUrl && (
                        <div className="font-mono text-chrome-muted truncate">
                          {getHostname(step.targetUrl)}
                        </div>
                      )}
                    </li>
                  ))}
                </ol>
              )}
            </section>

            <section className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] border border-[var(--aether-border)] p-4 space-y-2.5">
              <h2 className="text-[12px] font-bold uppercase tracking-wider text-chrome-muted">
                {tl('work.recentExpeditions', 'Recent Expeditions')}
              </h2>
              {expeditions.length === 0 ? (
                <p className="text-[11.5px] text-chrome-muted">
                  {tl('work.noExpeditions', 'No expeditions yet.')}
                </p>
              ) : (
                <ul className="max-h-56 overflow-y-auto space-y-1.5">
                  {expeditions.map((exp) => {
                    const selected = exp.id === activeExpedition?.id;
                    const badge = getStatusBadgeMeta(exp.status, tl);
                    return (
                      <li key={exp.id}>
                        <button
                          type="button"
                          onClick={() => {
                            setActiveExpeditionId(exp.id);
                            setPreviewOpen(false);
                            setMarkdownPreview(null);
                            void hydrateCanvas(exp.id);
                          }}
                          className={`w-full text-left px-2.5 py-2 rounded-[8px] border transition-colors space-y-1 ${
                            selected
                              ? 'bg-[var(--aether-tonal-teal-soft)]/50 border-[var(--aether-tonal-teal)]'
                              : 'bg-[var(--aether-tonal-surface)] border-transparent hover:border-[var(--aether-border)]'
                          }`}
                        >
                          <div className="text-[11.5px] font-semibold text-chrome truncate">
                            {exp.goal}
                          </div>
                          <div className="flex items-center justify-between gap-2 text-[11px]">
                            <span className={`px-1.5 py-0.5 rounded-full font-medium leading-none ${badge.className}`}>
                              {badge.label}
                            </span>
                            <span className="font-mono tabular-nums text-chrome-muted">
                              {exp.stepsUsed}/{exp.maxSteps}
                            </span>
                          </div>
                        </button>
                      </li>
                    );
                  })}
                </ul>
              )}
            </section>
          </aside>
        </div>
      </div>
    </div>
  );
};
