import React, { useCallback, useContext, useEffect, useId, useMemo, useRef, useState } from 'react';
import {
  ArrowLeftRight,
  Bot,
  Check,
  ChevronDown,
  Columns2,
  Columns3,
  Grid2x2,
  LayoutGrid,
  Plus,
  Rows2,
  Rows3,
  Search,
  X,
} from 'lucide-react';
import type { SplitLayoutPreset, SplitPaneSlot, Tab, Workspace } from '@shared/types';
import {
  ToastActionsContext,
  useApi,
  useCapabilities,
  useOverlayCore,
  useTabsCore,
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
import { AnchoredPopover, type AnchorRectLike } from './AnchoredPopover';
import { SiteFavicon } from './chrome/SiteFavicon';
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

export function getRequiredPaneCount(layout: SplitLayoutPreset): number {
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

function getTabSubtitle(url: string): string {
  if (!url) return '';
  if (isInternalUrl(url)) return url;
  const host = getHostname(url);
  try {
    const parsed = new URL(url);
    if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
      const path = parsed.pathname && parsed.pathname !== '/' ? parsed.pathname : '';
      const display = `${host}${path}`;
      return display || url;
    }
  } catch {
    // Fall back to hostname/raw URL below
  }
  return host || url;
}

export const SplitViewBar: React.FC = React.memo(() => {
  const api = useApi();
  const capabilities = useCapabilities();
  const { splitView, tabs, workspaces, activeTab, activeWorkspaceId } = useTabsCore();
  const { setSidebarPanel } = useOverlayCore();
  const toast = useContext(ToastActionsContext);
  const { t } = useI18n();

  const pickerTriggerRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const optionRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const listboxId = useId();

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
        triggerEl.focus();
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
        ? `${basePrompt} Also compare: ${extraPanes.join(', ')}.`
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
  const activeOptionId =
    pickerPaneIndex !== null && safeHighlightedIndex >= 0
      ? `${listboxId}-option-${safeHighlightedIndex}`
      : undefined;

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
                {idx === 1 && (
                  <button
                    type="button"
                    onClick={() => api.splitView.swap()}
                    aria-label={t('split.swap')}
                    title={t('split.swap')}
                    className="btn-ghost w-6 h-6 text-chrome-secondary hover:text-chrome shrink-0"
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
                    className={`min-w-0 flex-1 ps-2.5 pe-1 py-0.5 truncate text-start inline-flex items-center gap-1.5 ${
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
                    className="h-6 px-1.5 inline-flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-chrome-hover shrink-0 border-s border-chrome/50"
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
              className="btn-ghost w-6 h-6 text-chrome-secondary hover:text-chrome shrink-0"
            >
              <Plus className="w-3.5 h-3.5" />
            </button>
          )}
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          {aiAllowed && (
            <button
              type="button"
              disabled={hasProtectedPane}
              aria-disabled={hasProtectedPane}
              onClick={handleSynthesizeSplit}
              title={
                hasProtectedPane
                  ? `${t('palette.aiSynthesizeSplit')} (${t('private.badge')})`
                  : t('palette.aiSynthesizeSplit')
              }
              className={`inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-micro font-semibold transition-opacity shrink-0 ${
                hasProtectedPane ? 'opacity-40 cursor-not-allowed' : 'hover:opacity-90'
              }`}
            >
              <Bot className="w-3 h-3" />
              <span className="hidden md:inline">{t('split.synthesize')}</span>
            </button>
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
                  className={`w-6 h-5 rounded-full inline-flex items-center justify-center transition-colors ${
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
          <div className="inline-flex items-center rounded-full bg-[var(--aether-tonal-surface-lowest)] border border-chrome p-0.5">
            {[0.35, 0.5, 0.65].map((r) => (
              <button
                key={r}
                type="button"
                aria-pressed={Math.abs(splitView.ratio - r) < 0.05}
                onClick={() => api.splitView.setRatio(r)}
                className={`px-1.5 sm:px-2 py-0.5 rounded-full text-micro tabular-nums transition-colors ${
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
            className="inline-flex items-center gap-1 px-2 py-1 rounded-full hover:bg-[var(--aether-danger-bg)] text-chrome-secondary hover:text-[var(--aether-danger-fg)] transition-colors"
          >
            <X className="w-3.5 h-3.5" />
            <span className="hidden sm:inline font-medium">{t('split.exit')}</span>
          </button>
        </div>
      </div>

      <AnchoredPopover
        isOpen={pickerPaneIndex !== null}
        onClose={() => closePopover(true)}
        ariaLabel={t('split.selectTabForPane')}
        anchorRect={pickerAnchorRect}
        align="start"
        side="bottom"
        offset={6}
        widthClassName="w-[320px] max-w-[calc(100vw-16px)]"
        initialFocusRef={searchInputRef}
        closeLabel={t('common.close')}
        title={t('split.selectTabForPane')}
        subtitle={
          pickerCurrentPane?.tab ? getDisplayTabTitle(pickerCurrentPane.tab, t) : undefined
        }
        icon={<Columns2 className="w-4 h-4 text-accent" />}
        headerExtra={
          <span className="px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-surface-high)] text-micro font-mono tabular-nums text-chrome-muted">
            {filteredTabs.length}
          </span>
        }
        bodyClassName="flex flex-col flex-1 min-h-0 overflow-hidden"
        footer={
          pickerPaneIndex !== null ? (
            <button
              type="button"
              onClick={() => void handleCreateTabInPane(pickerPaneIndex)}
              className="w-full flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-ae-md bg-accent-soft text-accent text-micro font-semibold hover:opacity-90"
            >
              <Plus className="w-3.5 h-3.5" />
              <span>{t('split.newTabInPane')}</span>
            </button>
          ) : null
        }
      >
        <div className="p-2 border-b border-[var(--aether-border)]/60 shrink-0">
          <div className="flex items-center gap-1.5 h-8 px-2.5 rounded-ae-xl bg-tonal-tile border border-chrome focus-within:border-accent focus-within:ring-2 focus-within:ring-[var(--aether-accent-ring)]">
            <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" aria-hidden="true" />
            <input
              ref={searchInputRef}
              type="text"
              role="combobox"
              aria-expanded={pickerPaneIndex !== null}
              aria-controls={listboxId}
              aria-activedescendant={activeOptionId}
              aria-autocomplete="list"
              value={query}
              onChange={(e) => {
                setQuery(e.target.value);
                setHighlightedIndex(0);
              }}
              onKeyDown={handleSearchKeyDown}
              placeholder={t('split.searchTabsPlaceholder')}
              aria-label={t('split.searchTabsPlaceholder')}
              className="w-full min-w-0 bg-transparent text-caption text-chrome outline-none placeholder:text-chrome-muted"
            />
          </div>
        </div>

        <div
          id={listboxId}
          role="listbox"
          aria-label={t('split.selectTabForPane')}
          className="flex-1 min-h-0 overflow-y-auto p-1.5 space-y-0.5 max-h-[280px]"
        >
          {filteredTabs.length === 0 ? (
            <div className="px-3 py-6 text-center text-caption text-chrome-muted">
              {t('split.noMatchingTabs')}
            </div>
          ) : (
            pickerPaneIndex !== null &&
            filteredTabs.map((candidate, idx) => {
              const assignedPaneIdx = paneAssignedIndexByTabId.get(candidate.id);
              const isCurrentPaneTab = assignedPaneIdx === pickerPaneIndex;
              const isOtherPaneTab =
                assignedPaneIdx !== undefined && assignedPaneIdx !== pickerPaneIndex;
              const isHighlighted = idx === safeHighlightedIndex;
              const ws = workspaceById.get(candidate.workspaceId);
              const wsColor = ws
                ? normalizeHexColor(ws.accentOverride) ?? getGroupColorHex(ws.color)
                : 'var(--aether-tonal-indigo)';
              const title = getDisplayTabTitle(candidate, t);
              const subtitle = getTabSubtitle(candidate.url);

              return (
                <button
                  key={candidate.id}
                  id={`${listboxId}-option-${idx}`}
                  ref={(el) => {
                    optionRefs.current[idx] = el;
                  }}
                  type="button"
                  role="option"
                  aria-selected={isCurrentPaneTab}
                  disabled={isCurrentPaneTab}
                  onMouseEnter={() => setHighlightedIndex(idx)}
                  onClick={() => {
                    if (!isCurrentPaneTab) {
                      void handleAssignTabToPane(pickerPaneIndex, candidate.id);
                    }
                  }}
                  className={`w-full flex items-center justify-between gap-2 px-2.5 py-2 rounded-ae-xl text-start transition-colors ${
                    isCurrentPaneTab
                      ? 'bg-accent-soft text-accent font-semibold'
                      : isHighlighted
                        ? 'bg-[var(--aether-tonal-surface-high)] text-chrome'
                        : 'text-chrome-secondary hover:bg-chrome-hover hover:text-chrome'
                  }`}
                >
                  <div className="flex items-center gap-2 min-w-0 flex-1">
                    <span
                      className="w-2 h-2 rounded-full shrink-0"
                      style={{ backgroundColor: wsColor }}
                      aria-hidden="true"
                    />
                    <SiteFavicon
                      src={candidate.favicon}
                      className="w-4 h-4 rounded-ae-sm object-contain shrink-0"
                    />
                    <div className="min-w-0 flex-1">
                      <div className="text-caption font-medium text-chrome truncate">{title}</div>
                      {subtitle && (
                        <div className="text-micro text-chrome-muted truncate font-mono">
                          {subtitle}
                        </div>
                      )}
                    </div>
                  </div>
                  {isCurrentPaneTab ? (
                    <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-micro font-semibold shrink-0">
                      <Check className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
                      <span>{t('split.currentPaneBadge')}</span>
                    </span>
                  ) : isOtherPaneTab ? (
                    <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-surface-lowest)] border border-chrome text-chrome-secondary text-micro font-medium shrink-0">
                      <ArrowLeftRight className="w-3 h-3 shrink-0" aria-hidden="true" />
                      <span>{t('split.swapWithOtherPane')}</span>
                    </span>
                  ) : candidate.isHibernated ? (
                    <span className="px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-surface-lowest)] text-chrome-muted text-micro font-medium shrink-0">
                      {t('tabsBoard.sleepingLabel')}
                    </span>
                  ) : null}
                </button>
              );
            })
          )}
        </div>
      </AnchoredPopover>
    </div>
  );
});

SplitViewBar.displayName = 'SplitViewBar';
