import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Compass,
  Copy,
  FileCode2,
  Loader2,
  Lock,
  Shield,
  Square,
} from 'lucide-react';
import type {
  WorkCanvas,
  WorkExpedition,
  WorkSourceCitation,
} from '@shared/types';
import { useApi, useSettingsCore, useTabsActions, useTabsList, useToast } from '../../store/useBrowserStore';
import { createTl, useI18n } from '../../i18n';
import { isInternalUrl } from '../../utils/format';
import { isSafeHttpUrl } from '../../utils/navigation';
import { PageHeader } from '../ui/PageHeader';
import { WorkComparisonMatrix } from './work/WorkComparisonMatrix';
import { WorkExpeditionForm } from './work/WorkExpeditionForm';
import { WorkExpeditionSidebar } from './work/WorkExpeditionSidebar';
import {
  getStatusBadgeMeta,
  isExpeditionActive,
  urlsMatch,
} from './work/workCanvasUtils';

export const WorkCanvasPage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { tabs, workspaces } = useTabsList();
  const { openInternalPage } = useTabsActions();
  const { showToast } = useToast();
  const { t } = useI18n();

  const tl = useMemo(() => createTl(t), [t]);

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
  const hydrateSeqRef = useRef(0);
  const exportSeqRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      hydrateSeqRef.current += 1;
      exportSeqRef.current += 1;
    };
  }, []);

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
      const seq = ++hydrateSeqRef.current;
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
        if (!mountedRef.current || hydrateSeqRef.current !== seq) return;
        if (!res?.ok) {
          if (res?.error) showToast(res.error, 'error');
          return;
        }
        applyWorkSnapshot(res);
      } catch {
        if (!mountedRef.current || hydrateSeqRef.current !== seq) return;
        showToast(tl('work.loadError', 'Unable to load Aether Work canvas.'), 'error');
      } finally {
        if (mountedRef.current && hydrateSeqRef.current === seq) {
          setLoading(false);
        }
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
      hydrateSeqRef.current += 1;
      setLoading(false);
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
    const seq = ++exportSeqRef.current;
    setExporting(true);
    try {
      const res = await workCanvasExportMd(activeExpedition.id);
      if (!mountedRef.current || exportSeqRef.current !== seq) return;
      if (!res?.ok || typeof res.markdown !== 'string') {
        showToast(res?.error || tl('work.unavailable', 'Aether Work backend is unavailable.'), 'error');
        return;
      }
      setMarkdownPreview(res.markdown);
      setPreviewOpen(true);
      if (navigator.clipboard?.writeText) {
        try {
          await navigator.clipboard.writeText(res.markdown);
          if (mountedRef.current && exportSeqRef.current === seq) {
            showToast(tl('work.exportCopied', 'Comparison matrix copied as Markdown.'), 'success');
          }
        } catch {
          // preview is still opened
        }
      }
    } catch {
      if (mountedRef.current && exportSeqRef.current === seq) {
        showToast(tl('work.unavailable', 'Aether Work backend is unavailable.'), 'error');
      }
    } finally {
      if (mountedRef.current && exportSeqRef.current === seq) {
        setExporting(false);
      }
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
    (citation: WorkSourceCitation) => void handleOpenUrl(citation.url, citation.tabId),
    [handleOpenUrl]
  );

  if (settings.aiPosture === 'pure') {
    return (
      <div className="h-full flex items-center justify-center bg-tonal-surface-lowest text-chrome p-6">
        <div
          data-testid="work-pure-locked"
          className="max-w-md w-full rounded-ae-2xl bg-tonal-surface-low p-6 space-y-4 text-center"
        >
          <div className="w-11 h-11 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-chrome-muted flex items-center justify-center mx-auto">
            <Lock aria-hidden="true" className="w-5 h-5" />
          </div>
          <div className="space-y-1.5">
            <h1 className="font-display text-subhead font-bold text-chrome">
              {tl('work.lockedTitle', 'Aether Work is paused in Pure Mode')}
            </h1>
            <p className="text-caption text-chrome-muted leading-relaxed">
              {tl(
                'work.lockedDescription',
                'Switch to Assist or Pilot posture in AI Settings to run isolated research expeditions and build comparison matrices.'
              )}
            </p>
          </div>
          <button
            type="button"
            onClick={() => void openInternalPage('aether://settings?section=ai')}
            className="aether-btn-primary px-4 py-2"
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
      className={`h-full overflow-y-auto bg-tonal-surface-lowest text-chrome ${compact ? 'p-3' : 'p-5 sm:p-7'}`}
    >
      <div className={`${compact ? 'w-full' : 'max-w-[1380px] mx-auto w-full'} space-y-5`}>
        <PageHeader
          compact={compact}
          icon={<Compass aria-hidden="true" className="w-4 h-4" />}
          title={tl('work.title', 'Aether Work')}
          subtitle={tl(
            'work.subtitle',
            'Isolated multi-tab research canvas and structured comparison matrix.'
          )}
          actions={
            loading ? (
              <Loader2
                aria-hidden="true"
                className="w-4 h-4 animate-spin motion-reduce:animate-none text-chrome-muted"
              />
            ) : undefined
          }
        />

        <WorkExpeditionForm
          goal={goal}
          maxSteps={maxSteps}
          starting={starting}
          eligibleTabs={eligibleTabs}
          selectedTabIds={selectedTabIds}
          workspaceMap={workspaceMap}
          onGoalChange={setGoal}
          onMaxStepsChange={setMaxSteps}
          onToggleTab={handleToggleTab}
          onSubmit={(e) => void handleStartExpedition(e)}
          tl={tl}
        />

        {activeExpedition && (
          <section className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-3">
            <div className="flex items-start justify-between gap-3 flex-wrap">
              <div className="space-y-1 min-w-0 flex-1">
                <h2 className="text-subhead font-bold text-chrome break-words">
                  {activeExpedition.goal}
                </h2>
                <div className="flex items-center gap-2 flex-wrap text-micro">
                  {containerBadge && (
                    <span
                      title={tl('work.isolationLabel', 'Isolated container')}
                      className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-tonal-tile font-mono text-chrome-secondary"
                    >
                      <Shield aria-hidden="true" className="w-3 h-3 text-tonal-teal" />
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
                    className="aether-btn-danger px-3 py-1.5 text-caption"
                  >
                    <Square aria-hidden="true" className="w-3 h-3 fill-current" />
                    <span>{tl('work.cancelExpedition', 'Cancel')}</span>
                  </button>
                )}
                <button
                  type="button"
                  disabled={exporting}
                  onClick={() => void handleExportMarkdown()}
                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-md bg-tonal-teal-soft text-tonal-on-teal-soft text-caption font-semibold hover:opacity-90 transition-opacity disabled:opacity-45"
                >
                  {exporting ? (
                    <Loader2
                      aria-hidden="true"
                      className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none"
                    />
                  ) : (
                    <Copy aria-hidden="true" className="w-3.5 h-3.5" />
                  )}
                  <span>{tl('work.exportMarkdown', 'Export Markdown')}</span>
                </button>
                {markdownPreview !== null && (
                  <button
                    type="button"
                    onClick={() => setPreviewOpen((v) => !v)}
                    className="aether-btn-secondary px-2.5 py-1.5 rounded-ae-md text-caption"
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
                className="p-3 rounded-ae-md bg-tonal-tile text-micro font-mono text-chrome-secondary overflow-x-auto max-h-60 whitespace-pre-wrap"
              >
                {markdownPreview}
              </pre>
            )}
          </section>
        )}

        <div className="grid grid-cols-1 xl:grid-cols-[1fr_320px] gap-4 items-start">
          <WorkComparisonMatrix
            canvas={canvas}
            hasAnyRowUrl={hasAnyRowUrl}
            onOpenUrl={(rawUrl, tabId) => void handleOpenUrl(rawUrl, tabId)}
            onOpenCitation={handleOpenCitation}
            tl={tl}
          />

          <WorkExpeditionSidebar
            activeExpedition={activeExpedition}
            expeditions={expeditions}
            onSelectExpedition={(expId) => {
              exportSeqRef.current += 1;
              setExporting(false);
              setActiveExpeditionId(expId);
              setPreviewOpen(false);
              setMarkdownPreview(null);
              void hydrateCanvas(expId);
            }}
            tl={tl}
          />
        </div>
      </div>
    </div>
  );
};
