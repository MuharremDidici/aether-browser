import React, { useCallback, useContext, useEffect, useId, useMemo, useRef, useState } from 'react';
import {
  ArrowLeft,
  ArrowLeftRight,
  ArrowRight,
  Bot,
  ChevronDown,
  Columns2,
  Columns3,
  Grid2x2,
  LayoutGrid,
  Plus,
  Rows2,
  Rows3,
  X,
} from 'lucide-react';
import type { SplitLayoutPreset, SplitPaneSlot, Tab, Workspace } from '@shared/types';
import {
  ToastActionsContext,
  useActiveTab,
  useApi,
  useCapabilities,
  useOverlayActions,
  useTabsList,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { getDisplayTabTitle, getHostname, isInternalUrl } from '../utils/format';
import { setPrivatePendingAiPrompt } from '../utils/pendingAiPrompt';
import {
  AI_MAX_CONTEXT_TABS,
  AI_PENDING_CONTEXT_TABS_KEY,
  AI_PENDING_PROMPT_KEY,
  AI_SUBMIT_PROMPT_EVENT,
  type AiSubmitPromptDetail,
} from './panels/ai/aiChatUtils';
import { buildReplacedPaneSlots, isSplitViewShowingForTab } from '../utils/splitView';
import { getGroupColorHex, normalizeHexColor } from '../utils/theme';
import type { AnchorRectLike } from './AnchoredPopover';
import { SplitPanePickerPopover } from './chrome/split-view/SplitPanePickerPopover';
import { getLocalizedWorkspaceName } from './TabItem';

interface SplitLayoutMeta {
  id: SplitLayoutPreset;
  paneCount: number;
  labelKey: string;
  icon: React.ReactNode;
}

const SPLIT_LAYOUT_PRESETS: ReadonlyArray<SplitLayoutMeta> = [
  { id: 'cols-2', paneCount: 2, labelKey: 'split.layoutCols2', icon: <Columns2 className="w-3 h-3" /> },
  { id: 'rows-2', paneCount: 2, labelKey: 'split.layoutRows2', icon: <Rows2 className="w-3 h-3" /> },
  { id: 'cols-3', paneCount: 3, labelKey: 'split.layoutCols3', icon: <Columns3 className="w-3 h-3" /> },
  { id: 'rows-3', paneCount: 3, labelKey: 'split.layoutRows3', icon: <Rows3 className="w-3 h-3" /> },
  { id: 'main-left-3', paneCount: 3, labelKey: 'split.layoutMainLeft3', icon: <LayoutGrid className="w-3 h-3" /> },
  { id: 'main-top-3', paneCount: 3, labelKey: 'split.layoutMainTop3', icon: <LayoutGrid className="w-3 h-3" /> },
  { id: 'grid-4', paneCount: 4, labelKey: 'split.layoutGrid4', icon: <Grid2x2 className="w-3 h-3" /> },
];

function getRequiredPaneCount(layout: SplitLayoutPreset): number {
  switch (layout) {
    case 'grid-4':
      return 4;
    case 'cols-3':
    case 'rows-3':
    case 'main-left-3':
    case 'main-top-3':
      return 3;
    case 'cols-2':
    case 'rows-2':
    default:
      return 2;
  }
}

export const SplitViewBar: React.FC = React.memo(() => {
  const api = useApi();
  const capabilities = useCapabilities();
  const { splitView, tabs, workspaces, activeWorkspaceId } = useTabsList();
  const { activeTab } = useActiveTab();
  const { setSidebarPanel } = useOverlayActions();
  const toast = useContext(ToastActionsContext);
  const { t } = useI18n();

  const pickerTriggerRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const optionRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const listboxId = useId();
  const synthesizeDescId = useId();

  const [pickerPaneIndex, setPickerPaneIndex] = useState<number | null>(null);
  const [pickerAnchorRect, setPickerAnchorRect] = useState<AnchorRectLike | null>(null);
  const [query, setQuery] = useState('');
  const [highlightedIndex, setHighlightedIndex] = useState(0);

  const currentLayout: SplitLayoutPreset = splitView.layout ?? 'cols-2';
  const maxPanes = Math.max(2, capabilities.splitMaxPanes ?? 2);
  const availablePresets = useMemo(
    () =>
      SPLIT_LAYOUT_PRESETS.filter(
        (preset) => preset.paneCount <= maxPanes || preset.id === currentLayout
      ),
    [maxPanes, currentLayout]
  );

  const tabById = useMemo(() => new Map(tabs.map((tab) => [tab.id, tab])), [tabs]);
  const workspaceById = useMemo(
    () => new Map(workspaces.map((ws) => [ws.id, ws])),
    [workspaces]
  );

  const resolvedPanes = useMemo(() => {
    const rawSlots: SplitPaneSlot[] =
      splitView.panes && splitView.panes.length >= 2
        ? splitView.panes
        : [
            {
              tabId: splitView.leftTabId,
              workspaceId: splitView.leftTabId
                ? (tabById.get(splitView.leftTabId)?.workspaceId ?? null)
                : null,
            },
            {
              tabId: splitView.rightTabId,
              workspaceId: splitView.rightTabId
                ? (tabById.get(splitView.rightTabId)?.workspaceId ?? null)
                : null,
            },
          ];
    const targetCount = Math.min(maxPanes, getRequiredPaneCount(currentLayout));
    const slots = rawSlots.slice(0, Math.max(2, targetCount));
    return slots.map((slot, index) => {
      const tab: Tab | undefined = slot.tabId ? tabById.get(slot.tabId) : undefined;
      const wsId = slot.workspaceId ?? tab?.workspaceId ?? null;
      const ws: Workspace | undefined = wsId ? workspaceById.get(wsId) : undefined;
      return { index, slot, tab, ws };
    });
  }, [
    splitView.panes,
    splitView.leftTabId,
    splitView.rightTabId,
    currentLayout,
    maxPanes,
    tabById,
    workspaceById,
  ]);

  const isSplitShowing = isSplitViewShowingForTab(splitView, activeTab?.id);
  const isSplitPrivate = resolvedPanes.some(({ tab }) => Boolean(tab?.isPrivate));

  const eligibleTabsForSplit = useMemo(
    () =>
      isSplitShowing
        ? tabs.filter((candidate) => Boolean(candidate.isPrivate) === isSplitPrivate)
        : [],
    [isSplitShowing, tabs, isSplitPrivate]
  );

  const filteredTabs = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return eligibleTabsForSplit;
    return eligibleTabsForSplit.filter((candidate) => {
      const displayTitle = getDisplayTabTitle(candidate, t).toLowerCase();
      const host = getHostname(candidate.url).toLowerCase();
      return (
        displayTitle.includes(q) ||
        candidate.title.toLowerCase().includes(q) ||
        candidate.url.toLowerCase().includes(q) ||
        host.includes(q)
      );
    });
  }, [eligibleTabsForSplit, query, t]);

  const safeHighlightedIndex =
    filteredTabs.length === 0 ? -1 : Math.min(highlightedIndex, filteredTabs.length - 1);

  useEffect(() => {
    return api.on.dismissOverlays?.(() => {
      setPickerPaneIndex(null);
      setQuery('');
    });
  }, [api]);

  useEffect(() => {
    if (!isSplitShowing && pickerPaneIndex !== null) {
      setPickerPaneIndex(null);
      setQuery('');
    }
  }, [isSplitShowing, pickerPaneIndex]);

  useEffect(() => {
    if (pickerPaneIndex === null || safeHighlightedIndex < 0) return;
    optionRefs.current[safeHighlightedIndex]?.scrollIntoView?.({ block: 'nearest' });
  }, [pickerPaneIndex, safeHighlightedIndex]);

  const closePopover = useCallback(
    (restoreFocus = false) => {
      const triggerEl =
        pickerPaneIndex !== null ? pickerTriggerRefs.current[pickerPaneIndex] ?? null : null;
      setPickerPaneIndex(null);
      setQuery('');
      if (restoreFocus && triggerEl?.isConnected) {
        if (!triggerEl.closest('[inert]')) {
          triggerEl.focus();
        } else {
          // AnchoredPopover releases background `inert` during its close cleanup;
          // wait one microtask so focus returns to the now-interactive trigger.
          queueMicrotask(() => {
            if (triggerEl.isConnected && !triggerEl.closest('[inert]')) {
              triggerEl.focus();
            }
          });
        }
      }
    },
    [pickerPaneIndex]
  );

  const notifyActionFailed = useCallback(() => {
    toast?.showToast(t('common.actionFailed'), 'error');
  }, [toast, t]);

  if (!isSplitShowing) return null;

  const activeIndex =
    typeof splitView.activePaneIndex === 'number'
      ? splitView.activePaneIndex
      : splitView.activePane === 'right'
        ? 1
        : 0;

  const distinctWorkspaceIds = new Set(
    resolvedPanes.map((p) => p.ws?.id ?? p.tab?.workspaceId).filter(Boolean)
  );
  const isCrossWorkspace = distinctWorkspaceIds.size > 1;
  const hasProtectedPane = resolvedPanes.some(({ tab, ws }) =>
    Boolean(tab?.isPrivate || ws?.isPrivate || ws?.strictIsolation)
  );
  const aiAllowed = capabilities.aiPosture !== 'pure';

  const leftTab = resolvedPanes[0]?.tab;
  const rightTab = resolvedPanes[1]?.tab;
  const leftTitle = leftTab ? getDisplayTabTitle(leftTab, t) : '—';
  const rightTitle = rightTab ? getDisplayTabTitle(rightTab, t) : '—';

  const currentSlots: SplitPaneSlot[] = resolvedPanes.map((p) => ({
    tabId: p.slot.tabId ?? null,
    workspaceId: p.ws?.id ?? p.tab?.workspaceId ?? null,
  }));

  const handleSelectLayout = async (preset: SplitLayoutPreset) => {
    try {
      const needed = getRequiredPaneCount(preset);
      if (api.splitView.setPanes && resolvedPanes.length < needed) {
        const usedIds = new Set(resolvedPanes.map((p) => p.tab?.id).filter(Boolean) as string[]);
        const nextPanes: SplitPaneSlot[] = currentSlots.map((slot) => ({ ...slot }));
        const candidates = eligibleTabsForSplit.filter((candidate) => !usedIds.has(candidate.id));
        while (nextPanes.length < needed) {
          let extra = candidates.shift();
          if (!extra && nextPanes.length < needed) {
            const created = await api.tabs.create({
              workspaceId: activeWorkspaceId,
              isPrivate: isSplitPrivate,
              activate: false,
            });
            extra = created;
          }
          if (extra) usedIds.add(extra.id);
          nextPanes.push({
            tabId: extra?.id ?? null,
            workspaceId: extra?.workspaceId ?? activeWorkspaceId ?? null,
          });
        }
        await api.splitView.setPanes(nextPanes);
      }
      await api.splitView.setLayout?.(preset);
    } catch {
      notifyActionFailed();
    }
  };

  const handleAddPane = async () => {
    if (resolvedPanes.length >= maxPanes) return;
    const nextPreset: SplitLayoutPreset =
      resolvedPanes.length === 2 ? 'cols-3' : 'grid-4';
    await handleSelectLayout(nextPreset);
  };

  const handleSwapAdjacentPanes = async (fromIdx: number, toIdx: number) => {
    if (toIdx < 0 || toIdx >= currentSlots.length || fromIdx === toIdx) return;
    const nextSlots = currentSlots.map((slot) => ({ ...slot }));
    const tmp = nextSlots[fromIdx]!;
    nextSlots[fromIdx] = nextSlots[toIdx]!;
    nextSlots[toIdx] = tmp;
    try {
      if (api.splitView.setPanes) {
        await api.splitView.setPanes(nextSlots);
      } else if (fromIdx <= 1 && toIdx <= 1) {
        await api.splitView.swap();
      }
    } catch {
      notifyActionFailed();
    }
  };

  const handleActivatePane = async (index: number, tab?: Tab) => {
    try {
      if (index === 0 || index === 1) {
        await api.splitView.setActivePane(index === 0 ? 'left' : 'right');
      }
      if (tab) {
        await api.tabs.activate(tab.id);
      }
    } catch {
      notifyActionFailed();
    }
  };

  const handleAssignTabToPane = async (targetPaneIndex: number, chosenTabId: string) => {
    const nextSlots = buildReplacedPaneSlots(currentSlots, targetPaneIndex, chosenTabId, tabs);
    setPickerPaneIndex(null);
    setQuery('');
    try {
      if (api.splitView.setPanes) {
        await api.splitView.setPanes(nextSlots);
      } else if (nextSlots.length === 2 && nextSlots[0]?.tabId && nextSlots[1]?.tabId) {
        await api.splitView.enable(nextSlots[0].tabId, nextSlots[1].tabId);
      }
      await api.tabs.activate(chosenTabId);
    } catch {
      notifyActionFailed();
    }
  };

  const handleCreateTabInPane = async (targetPaneIndex: number) => {
    const paneWsId =
      resolvedPanes[targetPaneIndex]?.ws?.id ??
      resolvedPanes[targetPaneIndex]?.tab?.workspaceId ??
      activeWorkspaceId;
    setPickerPaneIndex(null);
    setQuery('');
    try {
      const created = await api.tabs.create({
        workspaceId: paneWsId,
        isPrivate: isSplitPrivate,
        activate: false,
      });
      const nextSlots = buildReplacedPaneSlots(
        currentSlots,
        targetPaneIndex,
        created.id,
        [...tabs, created]
      );
      if (api.splitView.setPanes) {
        await api.splitView.setPanes(nextSlots);
      } else if (nextSlots.length === 2 && nextSlots[0]?.tabId && nextSlots[1]?.tabId) {
        await api.splitView.enable(nextSlots[0].tabId, nextSlots[1].tabId);
      }
      await api.tabs.activate(created.id);
    } catch {
      notifyActionFailed();
    }
  };

  const handleTogglePanePicker = (idx: number, e: React.MouseEvent<HTMLButtonElement>) => {
    e.stopPropagation();
    if (pickerPaneIndex === idx) {
      closePopover(false);
      return;
    }
    const r = e.currentTarget.getBoundingClientRect();
    setPickerAnchorRect({
      left: r.left,
      top: r.top,
      right: r.right,
      bottom: r.bottom,
      width: r.width,
      height: r.height,
    });
    const currentTabId = resolvedPanes[idx]?.tab?.id ?? null;
    const currentIdx = currentTabId
      ? eligibleTabsForSplit.findIndex((candidate) => candidate.id === currentTabId)
      : -1;
    setQuery('');
    setHighlightedIndex(currentIdx >= 0 ? currentIdx : 0);
    setPickerPaneIndex(idx);
  };

  const handleSynthesizeSplit = () => {
    if (hasProtectedPane || !aiAllowed) return;
    const contextTabIds: string[] = [];
    const seen = new Set<string>();
    for (const pane of resolvedPanes) {
      const tab = pane.tab;
      if (!tab || tab.isPrivate || isInternalUrl(tab.url) || seen.has(tab.id)) continue;
      seen.add(tab.id);
      contextTabIds.push(tab.id);
      if (contextTabIds.length >= AI_MAX_CONTEXT_TABS) break;
    }
    const basePrompt = t('split.synthesizePrompt', {
      leftTitle,
      leftUrl: leftTab?.url ?? '',
      rightTitle,
      rightUrl: rightTab?.url ?? '',
    });
    const extraPanes = resolvedPanes
      .slice(2)
      .map((pane) => pane.tab)
      .filter((tab): tab is Tab => Boolean(tab && !tab.isPrivate && !isInternalUrl(tab.url)))
      .map((tab) => `${getDisplayTabTitle(tab, t)} (${tab.url})`);
    const prompt =
      extraPanes.length > 0
        ? `${basePrompt} ${t('split.alsoCompare', { items: extraPanes.join(', ') })}`
        : basePrompt;
    setPrivatePendingAiPrompt(prompt, activeTab?.id ?? null);
    try {
      sessionStorage.setItem(AI_PENDING_PROMPT_KEY, prompt);
      if (contextTabIds.length > 0) {
        sessionStorage.setItem(AI_PENDING_CONTEXT_TABS_KEY, JSON.stringify(contextTabIds));
      } else {
        sessionStorage.removeItem(AI_PENDING_CONTEXT_TABS_KEY);
      }
    } catch {
      // ignore storage errors
    }
    setSidebarPanel('ai');
    window.dispatchEvent(
      new CustomEvent<AiSubmitPromptDetail>(AI_SUBMIT_PROMPT_EVENT, {
        detail: {
          prompt,
          includeContext: contextTabIds.length > 0,
          ...(contextTabIds.length > 0 ? { contextTabIds } : {}),
        },
      })
    );
  };

  const pickerCurrentPane = pickerPaneIndex !== null ? resolvedPanes[pickerPaneIndex] : undefined;
  const paneAssignedIndexByTabId = new Map<string, number>();
  resolvedPanes.forEach((p, idx) => {
    if (p.tab?.id) paneAssignedIndexByTabId.set(p.tab.id, idx);
  });

  const handleSearchKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.nativeEvent.isComposing || e.keyCode === 229) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      closePopover(true);
      return;
    }
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (filteredTabs.length === 0) return;
      setHighlightedIndex((idx) => (idx + 1) % filteredTabs.length);
      return;
    }
    if (e.key === 'ArrowUp') {
      e.preventDefault();
      if (filteredTabs.length === 0) return;
      setHighlightedIndex((idx) => (idx - 1 + filteredTabs.length) % filteredTabs.length);
      return;
    }
    if (e.key === 'Home') {
      e.preventDefault();
      if (filteredTabs.length === 0) return;
      setHighlightedIndex(0);
      return;
    }
    if (e.key === 'End') {
      e.preventDefault();
      if (filteredTabs.length === 0) return;
      setHighlightedIndex(filteredTabs.length - 1);
      return;
    }
    if (e.key === 'Enter' && pickerPaneIndex !== null) {
      e.preventDefault();
      const target = filteredTabs[safeHighlightedIndex];
      if (!target) return;
      const assignedPaneIdx = paneAssignedIndexByTabId.get(target.id);
      if (assignedPaneIdx === pickerPaneIndex) {
        closePopover(true);
        return;
      }
      void handleAssignTabToPane(pickerPaneIndex, target.id);
    }
  };

  const focusInsetClass =
    'focus-visible:outline-none focus-visible:outline-offset-[-2px] focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent';

  return (
    <div className="px-2 pt-1 shrink-0">
      <div className="flex flex-wrap sm:flex-nowrap items-center justify-between gap-x-2 gap-y-1 min-h-8 py-1 px-2.5 rounded-full bg-[var(--aether-tonal-surface)] border border-chrome text-micro surface-specular overflow-hidden">
        <div className="flex items-center gap-1.5 flex-1 min-w-0">
          <span className="inline-flex items-center justify-center w-5 h-5 rounded-full bg-accent-soft text-accent shrink-0">
            <Columns2 className="w-3 h-3" />
          </span>

          {isCrossWorkspace && (
            <span
              data-split-cross-workspace="true"
              className="hidden md:inline-flex items-center px-1.5 py-0.5 rounded-full bg-accent-soft text-accent text-micro font-semibold shrink-0"
            >
              {t('split.crossWorkspaceBadge')}
            </span>
          )}

          {resolvedPanes.map((pane, idx) => {
            const paneTitle = pane.tab ? getDisplayTabTitle(pane.tab, t) : '—';
            const isPaneActive = activeIndex === idx;
            const wsColor = pane.ws
              ? normalizeHexColor(pane.ws.accentOverride) ?? getGroupColorHex(pane.ws.color)
              : idx === 0
                ? 'var(--aether-tonal-teal)'
                : 'var(--aether-tonal-indigo)';
            const panePrefix =
              idx === 0 && resolvedPanes.length === 2
                ? t('split.left')
                : idx === 1 && resolvedPanes.length === 2
                  ? t('split.right')
                  : t('split.paneNumber', { num: idx + 1 });
            const paneTooltip =
              idx === 0 && resolvedPanes.length === 2
                ? `${t('split.leftPane')}: ${paneTitle}`
                : idx === 1 && resolvedPanes.length === 2
                  ? `${t('split.rightPane')}: ${paneTitle}`
                  : `${panePrefix}: ${paneTitle}`;

            return (
              <React.Fragment key={`pane-${idx}`}>
                {resolvedPanes.length === 2 && idx === 1 && (
                  <button
                    type="button"
                    onClick={() => api.splitView.swap()}
                    aria-label={t('split.swap')}
                    title={t('split.swap')}
                    className={`btn-ghost w-6 h-6 min-w-6 min-h-6 text-chrome-secondary hover:text-chrome shrink-0 ${focusInsetClass}`}
                  >
                    <ArrowLeftRight className="w-3.5 h-3.5" />
                  </button>
                )}
                <div
                  className={`min-w-0 flex-1 max-w-[230px] rounded-full border transition-colors inline-flex items-center overflow-hidden ${
                    isPaneActive
                      ? 'bg-[var(--aether-tonal-surface-lowest)] border-accent text-chrome shadow-ae-rest'
                      : 'bg-transparent border-chrome text-chrome-secondary hover:bg-chrome-hover hover:text-chrome'
                  }`}
                >
                  <button
                    type="button"
                    aria-pressed={isPaneActive}
                    onClick={() => void handleActivatePane(idx, pane.tab)}
                    title={
                      pane.ws
                        ? `${paneTooltip} · ${getLocalizedWorkspaceName(pane.ws, t)}`
                        : paneTooltip
                    }
                    className={`min-w-0 flex-1 ps-2.5 pe-1 py-0.5 truncate text-start inline-flex items-center gap-1.5 ${focusInsetClass} ${
                      isPaneActive ? 'font-semibold' : ''
                    }`}
                  >
                    <span
                      data-pane-space-dot="true"
                      className="w-2 h-2 rounded-full shrink-0"
                      style={{ backgroundColor: wsColor }}
                      aria-hidden="true"
                    />
                    <span className="truncate">
                      {panePrefix}: {paneTitle}
                    </span>
                  </button>
                  {resolvedPanes.length > 2 && idx > 0 && (
                    <button
                      type="button"
                      aria-label={t('split.swapWithPrev')}
                      title={t('split.swapWithPrev')}
                      onClick={() => void handleSwapAdjacentPanes(idx, idx - 1)}
                      className={`w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-chrome-hover shrink-0 border-s border-chrome/50 ${focusInsetClass}`}
                    >
                      <ArrowLeft className="w-3 h-3 rtl:rotate-180" aria-hidden="true" />
                    </button>
                  )}
                  {resolvedPanes.length > 2 && idx < resolvedPanes.length - 1 && (
                    <button
                      type="button"
                      aria-label={t('split.swapWithNext')}
                      title={t('split.swapWithNext')}
                      onClick={() => void handleSwapAdjacentPanes(idx, idx + 1)}
                      className={`w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-chrome-hover shrink-0 border-s border-chrome/50 ${focusInsetClass}`}
                    >
                      <ArrowRight className="w-3 h-3 rtl:rotate-180" aria-hidden="true" />
                    </button>
                  )}
                  <button
                    ref={(el) => {
                      pickerTriggerRefs.current[idx] = el;
                    }}
                    type="button"
                    data-split-pane-picker={idx}
                    aria-haspopup="listbox"
                    aria-label={`${t('split.changePaneTab')} (${panePrefix})`}
                    aria-expanded={pickerPaneIndex === idx}
                    aria-controls={pickerPaneIndex === idx ? listboxId : undefined}
                    title={t('split.changePaneTab')}
                    onClick={(e) => handleTogglePanePicker(idx, e)}
                    className={`w-6 h-6 min-w-6 min-h-6 px-1 inline-flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-chrome-hover shrink-0 border-s border-chrome/50 ${focusInsetClass}`}
                  >
                    <ChevronDown
                      className={`w-3 h-3 transition-transform ${
                        pickerPaneIndex === idx ? 'rotate-180' : ''
                      }`}
                      aria-hidden="true"
                    />
                  </button>
                </div>
              </React.Fragment>
            );
          })}

          {maxPanes >= 4 && resolvedPanes.length < maxPanes && (
            <button
              type="button"
              aria-label={t('split.addPane')}
              title={t('split.addPane')}
              onClick={() => void handleAddPane()}
              className={`btn-ghost w-6 h-6 min-w-6 min-h-6 text-chrome-secondary hover:text-chrome shrink-0 ${focusInsetClass}`}
            >
              <Plus className="w-3.5 h-3.5" />
            </button>
          )}
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          {aiAllowed && (
            <>
              <button
                type="button"
                disabled={hasProtectedPane}
                aria-disabled={hasProtectedPane}
                aria-describedby={hasProtectedPane ? synthesizeDescId : undefined}
                onClick={handleSynthesizeSplit}
                title={
                  hasProtectedPane
                    ? t('split.synthesizeDisabledPrivate')
                    : t('palette.aiSynthesizeSplit')
                }
                className={`inline-flex items-center gap-1 min-h-6 px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-micro font-semibold transition-opacity shrink-0 ${focusInsetClass} ${
                  hasProtectedPane ? 'opacity-40 cursor-not-allowed' : 'hover:opacity-90'
                }`}
              >
                <Bot className="w-3 h-3" />
                <span className="hidden md:inline">{t('split.synthesize')}</span>
              </button>
              {hasProtectedPane && (
                <span id={synthesizeDescId} className="sr-only">
                  {t('split.synthesizeDisabledPrivate')}
                </span>
              )}
            </>
          )}

          {/* Layout Preset Switcher (2/3/4 panes) */}
          <div
            role="group"
            aria-label={t('split.cycleLayout')}
            className="inline-flex items-center rounded-full bg-[var(--aether-tonal-surface-lowest)] border border-chrome p-0.5 gap-0.5"
          >
            {availablePresets.map((preset) => {
              const selected = currentLayout === preset.id;
              return (
                <button
                  key={preset.id}
                  type="button"
                  aria-label={t(preset.labelKey)}
                  aria-pressed={selected}
                  title={t(preset.labelKey)}
                  onClick={() => void handleSelectLayout(preset.id)}
                  className={`w-6 h-6 min-w-6 min-h-6 rounded-full inline-flex items-center justify-center transition-colors ${focusInsetClass} ${
                    selected
                      ? 'bg-accent-soft text-accent font-semibold'
                      : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
                  }`}
                >
                  {preset.icon}
                </button>
              );
            })}
          </div>

          <span className="hidden lg:inline text-micro text-chrome-muted me-0.5">
            {t('split.ratio')}
          </span>
          <div
            role="group"
            aria-label={t('split.ratio')}
            className="inline-flex items-center rounded-full bg-[var(--aether-tonal-surface-lowest)] border border-chrome p-0.5"
          >
            {[0.35, 0.5, 0.65].map((r) => (
              <button
                key={r}
                type="button"
                aria-pressed={Math.abs(splitView.ratio - r) < 0.05}
                onClick={() => api.splitView.setRatio(r)}
                className={`min-h-6 min-w-6 px-1.5 sm:px-2 py-0.5 rounded-full text-micro tabular-nums transition-colors ${focusInsetClass} ${
                  Math.abs(splitView.ratio - r) < 0.05
                    ? 'bg-accent-soft text-accent font-semibold'
                    : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
                }`}
              >
                {Math.round(r * 100)}/{Math.round((1 - r) * 100)}
              </button>
            ))}
          </div>
          <button
            type="button"
            aria-label={t('split.exit')}
            title={t('split.exit')}
            onClick={() => {
              setPickerPaneIndex(null);
              setQuery('');
              void api.splitView.disable().catch(notifyActionFailed);
            }}
            className={`inline-flex items-center gap-1 min-w-6 min-h-6 px-2 py-1 rounded-full hover:bg-[var(--aether-danger-bg)] text-chrome-secondary hover:text-[var(--aether-danger-fg)] transition-colors ${focusInsetClass}`}
          >
            <X className="w-3.5 h-3.5" />
            <span className="hidden sm:inline font-medium">{t('split.exit')}</span>
          </button>
        </div>
      </div>

      <SplitPanePickerPopover
        pickerPaneIndex={pickerPaneIndex}
        pickerAnchorRect={pickerAnchorRect}
        pickerCurrentTab={pickerCurrentPane?.tab}
        listboxId={listboxId}
        query={query}
        onChangeQuery={setQuery}
        filteredTabs={filteredTabs}
        safeHighlightedIndex={safeHighlightedIndex}
        onHighlightIndex={setHighlightedIndex}
        paneAssignedIndexByTabId={paneAssignedIndexByTabId}
        workspaceById={workspaceById}
        searchInputRef={searchInputRef}
        optionRefs={optionRefs}
        onSearchKeyDown={handleSearchKeyDown}
        onAssignTab={(paneIdx, tabId) => void handleAssignTabToPane(paneIdx, tabId)}
        onCreateTabInPane={(paneIdx) => void handleCreateTabInPane(paneIdx)}
        onClose={closePopover}
        t={t}
      />
    </div>
  );
});

SplitViewBar.displayName = 'SplitViewBar';
