import React, { useMemo } from 'react';
import {
  ArrowLeftRight,
  Bot,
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
  useApi,
  useCapabilities,
  useOverlayCore,
  useTabsCore,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { getDisplayTabTitle } from '../utils/format';
import { getGroupColorHex, normalizeHexColor } from '../utils/theme';
import { getLocalizedWorkspaceName } from './TabItem';
import { setPrivatePendingAiPrompt } from './panels/AiAssistantPanel';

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

export const SplitViewBar: React.FC = React.memo(() => {
  const api = useApi();
  const capabilities = useCapabilities();
  const { splitView, tabs, workspaces, activeTab } = useTabsCore();
  const { setSidebarPanel } = useOverlayCore();
  const { t } = useI18n();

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
  }, [splitView.panes, splitView.leftTabId, splitView.rightTabId, currentLayout, maxPanes, tabById, workspaceById]);

  if (!splitView.enabled) return null;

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

  const handleSelectLayout = async (preset: SplitLayoutPreset) => {
    const needed = getRequiredPaneCount(preset);
    if (api.splitView.setPanes && resolvedPanes.length < needed) {
      const usedIds = new Set(resolvedPanes.map((p) => p.tab?.id).filter(Boolean) as string[]);
      const nextPanes: SplitPaneSlot[] = resolvedPanes.map((p) => ({
        tabId: p.slot.tabId ?? null,
        workspaceId: p.ws?.id ?? p.tab?.workspaceId ?? null,
      }));
      const candidates = tabs.filter((candidate) => !usedIds.has(candidate.id));
      while (nextPanes.length < needed) {
        const extra = candidates.shift() ?? activeTab ?? leftTab;
        if (extra) usedIds.add(extra.id);
        nextPanes.push({
          tabId: extra?.id ?? null,
          workspaceId: extra?.workspaceId ?? null,
        });
      }
      await api.splitView.setPanes(nextPanes);
    }
    await api.splitView.setLayout?.(preset);
  };

  const handleAddPane = async () => {
    if (resolvedPanes.length >= maxPanes) return;
    const nextPreset: SplitLayoutPreset =
      resolvedPanes.length === 2 ? 'cols-3' : 'grid-4';
    await handleSelectLayout(nextPreset);
  };

  const handleActivatePane = async (index: number, tab?: Tab) => {
    if (index === 0) {
      await api.splitView.setActivePane('left');
    } else if (index === 1) {
      await api.splitView.setActivePane('right');
    }
    if (tab) {
      await api.tabs.activate(tab.id);
    }
  };

  const handleSynthesizeSplit = () => {
    if (hasProtectedPane || !aiAllowed) return;
    const prompt = t('split.synthesizePrompt', {
      leftTitle,
      leftUrl: leftTab?.url ?? '',
      rightTitle,
      rightUrl: rightTab?.url ?? '',
    });
    setPrivatePendingAiPrompt(prompt, activeTab?.id ?? null);
    setSidebarPanel('ai');
  };

  return (
    <div className="px-2 pt-1 shrink-0">
      <div className="flex flex-wrap sm:flex-nowrap items-center justify-between gap-x-2 gap-y-1 min-h-8 py-1 px-2.5 rounded-full bg-[var(--aether-tonal-surface)] border border-chrome text-[11.5px] surface-specular overflow-hidden">
        <div className="flex items-center gap-1.5 flex-1 min-w-0">
          <span className="inline-flex items-center justify-center w-5 h-5 rounded-full bg-accent-soft text-accent shrink-0">
            <Columns2 className="w-3 h-3" />
          </span>

          {isCrossWorkspace && (
            <span
              data-split-cross-workspace="true"
              className="hidden md:inline-flex items-center px-1.5 py-0.5 rounded-full bg-accent-soft text-accent text-[10px] font-semibold shrink-0"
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
                <button
                  type="button"
                  aria-pressed={isPaneActive}
                  onClick={() => void handleActivatePane(idx, pane.tab)}
                  title={
                    pane.ws
                      ? `${paneTooltip} · ${getLocalizedWorkspaceName(pane.ws, t)}`
                      : paneTooltip
                  }
                  className={`min-w-0 flex-1 max-w-[200px] px-2.5 py-0.5 rounded-full truncate border transition-colors text-left inline-flex items-center gap-1.5 ${
                    isPaneActive
                      ? 'bg-[var(--aether-tonal-surface-lowest)] border-accent text-chrome font-semibold shadow-sm'
                      : 'bg-transparent border-chrome text-chrome-secondary hover:bg-chrome-hover hover:text-chrome'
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
              className={`inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-semibold transition-opacity shrink-0 ${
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

          <span className="hidden lg:inline text-[11px] text-chrome-muted mr-0.5">
            {t('split.ratio')}
          </span>
          <div className="inline-flex items-center rounded-full bg-[var(--aether-tonal-surface-lowest)] border border-chrome p-0.5">
            {[0.35, 0.5, 0.65].map((r) => (
              <button
                key={r}
                type="button"
                aria-pressed={Math.abs(splitView.ratio - r) < 0.05}
                onClick={() => api.splitView.setRatio(r)}
                className={`px-1.5 sm:px-2 py-0.5 rounded-full text-[10.5px] tabular-nums transition-colors ${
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
            onClick={() => api.splitView.disable()}
            className="inline-flex items-center gap-1 px-2 py-1 rounded-full hover:bg-[var(--aether-danger-bg)] text-chrome-secondary hover:text-[var(--aether-danger-fg)] transition-colors"
          >
            <X className="w-3.5 h-3.5" />
            <span className="hidden sm:inline font-medium">{t('split.exit')}</span>
          </button>
        </div>
      </div>
    </div>
  );
});

SplitViewBar.displayName = 'SplitViewBar';
