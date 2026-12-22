// @vitest-environment happy-dom
import React, { useRef } from 'react';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_WORKSPACES } from '@shared/constants';
import type { Tab, TabGroup } from '@shared/types';
import { TabItem } from '../src/renderer/src/components/TabItem';
import { VerticalUnpinnedList } from '../src/renderer/src/components/chrome/vertical-tabs/VerticalUnpinnedList';
import {
  buildVerticalUnpinnedEntries,
  computeVisibleUnpinnedIds,
  type VerticalTabRowSharedProps,
} from '../src/renderer/src/components/chrome/vertical-tabs/types';
import { useTabDrag, type TabDropTarget } from '../src/renderer/src/hooks/useTabDrag';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import en from '../src/renderer/src/i18n/locales/en';
import { createPreviewFallbackAPI, resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
import { ApiContext, BrowserProvider } from '../src/renderer/src/store/useBrowserStore';

function makeTab(id: string, title: string, overrides: Partial<Tab> = {}): Tab {
  return {
    id,
    url: `https://example.com/${id}`,
    title,
    favicon: 'https://example.com/favicon.ico',
    isLoading: false,
    canGoBack: true,
    canGoForward: false,
    isPinned: false,
    isMuted: false,
    isAudible: false,
    isHibernated: false,
    groupId: null,
    workspaceId: DEFAULT_WORKSPACES[0]!.id,
    memoryKB: 24_000,
    cpuPercent: 0.1,
    lastActiveAt: Date.now(),
    isPrivate: false,
    zoomFactor: 1,
    blockedCount: 0,
    ...overrides,
  };
}

const TabDragHarness: React.FC<{
  orientation: 'horizontal' | 'vertical';
  tabCount?: number;
  onDetachToWindow: (tabId: string, pos: { screenX: number; screenY: number }) => void;
  onStartWindowDrag?: (tabId?: string) => void;
  onDragHoverChange?: (active: boolean) => void;
}> = ({
  orientation,
  tabCount = 2,
  onDetachToWindow,
  onStartWindowDrag = vi.fn(),
  onDragHoverChange,
}) => {
  const stripRef = useRef<HTMLDivElement>(null);
  const tab1 = makeTab('t1', 'Alpha Tab');
  const tab2 = makeTab('t2', 'Beta Tab');
  const tabs = tabCount === 1 ? [tab1] : [tab1, tab2];

  const { dragState, handleTabPointerDown } = useTabDrag({
    orientation,
    stripRef,
    totalWindowTabCount: tabs.length,
    onReorder: vi.fn(),
    onDetachToWindow,
    onStartWindowDrag,
    onDragHoverChange,
  });

  const fallbackApi = createPreviewFallbackAPI();

  return (
    <ApiContext.Provider value={fallbackApi}>
      <BrowserProvider>
        <I18nProvider>
        <div
          ref={stripRef}
          data-testid="tab-strip"
          style={{ width: orientation === 'vertical' ? 240 : 800, height: 48 }}
        >
          {tabs.map((tab, idx) => (
            <TabItem
              key={tab.id}
              tab={tab}
              isActive={idx === 0}
              isInSplit={false}
              variant={orientation}
              onActivate={vi.fn()}
              onClose={vi.fn()}
              onToggleMute={vi.fn()}
              onContextMenu={vi.fn()}
              onPointerDownTab={handleTabPointerDown}
              isDragging={dragState?.tabId === tab.id}
              isDetaching={dragState?.tabId === tab.id && dragState.isDetaching}
            />
          ))}
        </div>
      </I18nProvider>
    </BrowserProvider>
  </ApiContext.Provider>
  );
};

describe('Tab press-and-drag tear-off (detach to new window)', () => {
  beforeEach(async () => {
    resetAetherAPICache();
    resetLocaleCache();
    await loadLocale('en');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('detaches vertical tab when pointerdown begins directly on the tab title inside role="tab"', async () => {
    const onDetach = vi.fn();
    await act(async () => {
      render(<TabDragHarness orientation="vertical" onDetachToWindow={onDetach} />);
      await Promise.resolve();
    });

    const strip = screen.getByTestId('tab-strip');
    vi.spyOn(strip, 'getBoundingClientRect').mockReturnValue({
      left: 0,
      top: 40,
      right: 240,
      bottom: 700,
      width: 240,
      height: 660,
      x: 0,
      y: 40,
      toJSON: () => ({}),
    });

    const titleEl = screen.getByText('Alpha Tab');
    expect(titleEl.closest('button[role="tab"]')).not.toBeNull();

    act(() => {
      fireEvent.pointerDown(titleEl, {
        button: 0,
        buttons: 1,
        pointerId: 1,
        clientX: 80,
        clientY: 60,
      });
    });

    // Move beyond horizontal activation (>6px) + tear-off threshold (strip.right + 48 = 288)
    act(() => {
      fireEvent.pointerMove(window, {
        button: 0,
        buttons: 1,
        pointerId: 1,
        clientX: 420,
        clientY: 160,
        screenX: 420,
        screenY: 160,
      });
    });

    act(() => {
      fireEvent.pointerUp(window, {
        button: 0,
        buttons: 0,
        pointerId: 1,
        clientX: 420,
        clientY: 160,
        screenX: 420,
        screenY: 160,
      });
    });

    expect(onDetach).toHaveBeenCalledTimes(1);
    expect(onDetach).toHaveBeenCalledWith('t1', { screenX: 420, screenY: 160 });
  });

  it('detaches horizontal tab when dragged downward and ignores action buttons', async () => {
    const onDetach = vi.fn();
    await act(async () => {
      render(<TabDragHarness orientation="horizontal" onDetachToWindow={onDetach} />);
      await Promise.resolve();
    });

    const strip = screen.getByTestId('tab-strip');
    vi.spyOn(strip, 'getBoundingClientRect').mockReturnValue({
      left: 0,
      top: 0,
      right: 800,
      bottom: 40,
      width: 800,
      height: 40,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });

    // Action close button must NEVER start drag-detach
    const closeBtn = screen.getByRole('button', { name: `${en['tabs.closeTab']}: Alpha Tab` });
    act(() => {
      fireEvent.pointerDown(closeBtn, {
        button: 0,
        buttons: 1,
        pointerId: 2,
        clientX: 120,
        clientY: 20,
      });
      fireEvent.pointerMove(window, {
        button: 0,
        buttons: 1,
        pointerId: 2,
        clientX: 120,
        clientY: 160,
      });
      fireEvent.pointerUp(window, {
        button: 0,
        buttons: 0,
        pointerId: 2,
        clientX: 120,
        clientY: 160,
      });
    });
    expect(onDetach).not.toHaveBeenCalled();

    // Dragging the tab title downward out of horizontal strip detaches it
    const titleEl = screen.getByText('Beta Tab');
    act(() => {
      fireEvent.pointerDown(titleEl, {
        button: 0,
        buttons: 1,
        pointerId: 3,
        clientX: 220,
        clientY: 20,
      });
      fireEvent.pointerMove(window, {
        button: 0,
        buttons: 1,
        pointerId: 3,
        clientX: 240,
        clientY: 150,
        screenX: 240,
        screenY: 150,
      });
      fireEvent.pointerUp(window, {
        button: 0,
        buttons: 0,
        pointerId: 3,
        clientX: 240,
        clientY: 150,
        screenX: 240,
        screenY: 150,
      });
    });

    expect(onDetach).toHaveBeenCalledTimes(1);
    expect(onDetach).toHaveBeenCalledWith('t2', { screenX: 240, screenY: 150 });
  });

  it('starts native window drag immediately after 6px activation in a single-tab window (vertical & horizontal)', async () => {
    for (const orientation of ['vertical', 'horizontal'] as const) {
      cleanup();
      const onDetach = vi.fn();
      const onStartWindowDrag = vi.fn();
      await act(async () => {
        render(
          <TabDragHarness
            orientation={orientation}
            tabCount={1}
            onDetachToWindow={onDetach}
            onStartWindowDrag={onStartWindowDrag}
          />
        );
        await Promise.resolve();
      });

      const titleEl = screen.getByText('Alpha Tab');
      act(() => {
        fireEvent.pointerDown(titleEl, {
          button: 0,
          buttons: 1,
          pointerId: 10,
          clientX: 100,
          clientY: 40,
        });
        fireEvent.pointerMove(window, {
          button: 0,
          buttons: 1,
          pointerId: 10,
          clientX: 112,
          clientY: 40,
        });
      });

      expect(onStartWindowDrag).toHaveBeenCalledTimes(1);
      expect(onStartWindowDrag).toHaveBeenCalledWith('t1');
      expect(onDetach).not.toHaveBeenCalled();
    }
  });

  it('emits throttled onDragHoverChange(true) while detached and onDragHoverChange(false) on cleanup', async () => {
    let nowMs = 1_000;
    vi.spyOn(Date, 'now').mockImplementation(() => nowMs);
    vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
      cb(nowMs);
      return 1;
    });
    vi.spyOn(window, 'cancelAnimationFrame').mockImplementation(() => {});

    const onDetach = vi.fn();
    const onHoverChange = vi.fn();
    await act(async () => {
      render(
        <TabDragHarness
          orientation="horizontal"
          tabCount={2}
          onDetachToWindow={onDetach}
          onDragHoverChange={onHoverChange}
        />
      );
      await Promise.resolve();
    });

    const strip = screen.getByTestId('tab-strip');
    vi.spyOn(strip, 'getBoundingClientRect').mockReturnValue({
      left: 0,
      top: 0,
      right: 800,
      bottom: 40,
      width: 800,
      height: 40,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });

    const titleEl = screen.getByText('Alpha Tab');
    act(() => {
      fireEvent.pointerDown(titleEl, {
        button: 0,
        buttons: 1,
        pointerId: 11,
        clientX: 120,
        clientY: 20,
      });
      fireEvent.pointerMove(window, {
        button: 0,
        buttons: 1,
        pointerId: 11,
        clientX: 140,
        clientY: 160,
      });
      nowMs = 1_020;
      fireEvent.pointerMove(window, {
        button: 0,
        buttons: 1,
        pointerId: 11,
        clientX: 150,
        clientY: 170,
      });
      nowMs = 1_065;
      fireEvent.pointerMove(window, {
        button: 0,
        buttons: 1,
        pointerId: 11,
        clientX: 160,
        clientY: 180,
      });
      fireEvent.pointerUp(window, {
        button: 0,
        buttons: 0,
        pointerId: 11,
        clientX: 160,
        clientY: 180,
        screenX: 160,
        screenY: 180,
      });
    });

    expect(onHoverChange.mock.calls).toEqual([[true], [true], [false]]);
    expect(onDetach).toHaveBeenCalledTimes(1);
  });
});

function mockRect(
  el: Element,
  left: number,
  top: number,
  right: number,
  bottom: number
): void {
  vi.spyOn(el, 'getBoundingClientRect').mockReturnValue({
    left,
    top,
    right,
    bottom,
    width: right - left,
    height: bottom - top,
    x: left,
    y: top,
    toJSON: () => ({}),
  });
}

const GroupDragHarness: React.FC<{
  tabs: Tab[];
  groups: TabGroup[];
  onReorder: (fromId: string, toId: string, placeAfter: boolean) => void;
  onDropOnGroup: (tabId: string, groupId: string | null, dropTarget: TabDropTarget | null) => void;
  onCreateTabInGroup?: (groupId: string) => void;
}> = ({ tabs, groups, onReorder, onDropOnGroup, onCreateTabInGroup }) => {
  const stripRef = useRef<HTMLDivElement>(null);
  const { dragState, handleTabPointerDown } = useTabDrag({
    orientation: 'vertical',
    stripRef,
    totalWindowTabCount: tabs.length,
    onReorder,
    onDropOnGroup,
    onDetachToWindow: vi.fn(),
    onStartWindowDrag: vi.fn(),
  });

  const groupMap = new Map(groups.map((g) => [g.id, g]));
  const entries = buildVerticalUnpinnedEntries(tabs, groupMap, '', false, []);
  const visibleIds = computeVisibleUnpinnedIds(entries, tabs[0]?.id ?? null, {}, false);
  const fallbackApi = createPreviewFallbackAPI();

  const shared: VerticalTabRowSharedProps = {
    activeTabId: tabs[0]?.id ?? null,
    selectedSet: new Set<string>(),
    focusableTabId: tabs[0]?.id ?? null,
    splitView: { enabled: false, leftTabId: null, rightTabId: null, activePane: 'left', ratio: 0.5 },
    verticalTabsCollapsed: false,
    ecoReducedMotion: true,
    workspaceColorById: new Map<string, string>(),
    isUnifiedStrip: false,
    dragState,
    onActivate: vi.fn(),
    onMultiSelect: vi.fn(),
    onClose: vi.fn(),
    onToggleMute: vi.fn(),
    onContextMenu: vi.fn(),
    onPointerDownTab: handleTabPointerDown,
    onHoverStart: vi.fn(),
    onHoverEnd: vi.fn(),
    onCreateTabInGroup,
  };

  return (
    <ApiContext.Provider value={fallbackApi}>
      <BrowserProvider>
        <I18nProvider>
          <div ref={stripRef} data-testid="group-strip" style={{ width: 244, height: 600 }}>
            <VerticalUnpinnedList
              entries={entries}
              visibleUnpinnedIds={visibleIds}
              collapsedDomains={{}}
              shared={shared}
              onToggleIslandCollapsed={vi.fn()}
              onUngroupIslandDomain={vi.fn()}
              onOpenGroupContextMenu={vi.fn()}
            />
          </div>
        </I18nProvider>
      </BrowserProvider>
    </ApiContext.Provider>
  );
};

describe('Vertical drag-to-group, drag-out-of-group, and unified group cards', () => {
  beforeEach(async () => {
    resetAetherAPICache();
    resetLocaleCache();
    await loadLocale('en');
    vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
      cb(performance.now());
      return 1;
    });
    vi.spyOn(window, 'cancelAnimationFrame').mockImplementation(() => {});
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('drags an ungrouped tab into an expanded group card (member row & header) and highlights drop zone', async () => {
    const onReorder = vi.fn();
    const onDropOnGroup = vi.fn();
    const onCreateTabInGroup = vi.fn();
    const group: TabGroup = {
      id: 'g1',
      name: 'Engineering',
      color: 'indigo',
      collapsed: false,
      workspaceId: DEFAULT_WORKSPACES[0]!.id,
    };
    const u1 = makeTab('u1', 'Loose Tab', { groupId: null });
    const g1t1 = makeTab('g1t1', 'Docs Tab', { groupId: 'g1' });
    const g1t2 = makeTab('g1t2', 'PR Tab', { groupId: 'g1' });

    let container!: HTMLElement;
    await act(async () => {
      ({ container } = render(
        <GroupDragHarness
          tabs={[u1, g1t1, g1t2]}
          groups={[group]}
          onReorder={onReorder}
          onDropOnGroup={onDropOnGroup}
          onCreateTabInGroup={onCreateTabInGroup}
        />
      ));
      await Promise.resolve();
    });

    const strip = screen.getByTestId('group-strip');
    const card = container.querySelector('[data-group-drop-id="g1"]')!;
    const u1El = container.querySelector('[data-tab-id="u1"]')!;
    const g1t1El = container.querySelector('[data-tab-id="g1t1"]')!;
    const g1t2El = container.querySelector('[data-tab-id="g1t2"]')!;
    mockRect(strip, 0, 0, 244, 600);
    mockRect(u1El, 8, 8, 236, 44);
    mockRect(card, 8, 52, 236, 168);
    mockRect(g1t1El, 24, 92, 230, 128);
    mockRect(g1t2El, 24, 132, 230, 168);

    // Unified card exposes aether-group-card, aria-expanded, and hover + button
    expect(card.className).toContain('aether-group-card');
    expect(card.querySelector('button[aria-expanded="true"]')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: `${en['tabs.newTab']} — Engineering` }));
    expect(onCreateTabInGroup).toHaveBeenCalledWith('g1');

    // Drag u1 onto bottom half of g1t2 inside expanded group g1
    act(() => {
      fireEvent.pointerDown(screen.getByText('Loose Tab'), {
        button: 0,
        buttons: 1,
        pointerId: 21,
        clientX: 100,
        clientY: 26,
      });
      fireEvent.pointerMove(window, {
        button: 0,
        buttons: 1,
        pointerId: 21,
        clientX: 100,
        clientY: 158,
      });
    });
    expect(card.className).toContain('aether-group-drop-active');
    expect((g1t1El as HTMLElement).style.transform).toBe('');
    expect((g1t2El as HTMLElement).style.transform).toBe('');

    act(() => {
      fireEvent.pointerUp(window, {
        button: 0,
        buttons: 0,
        pointerId: 21,
        clientX: 100,
        clientY: 158,
      });
    });
    expect(onDropOnGroup).toHaveBeenCalledWith('u1', 'g1', {
      targetTabId: 'g1t2',
      placeAfter: true,
    });
    expect(onReorder).not.toHaveBeenCalled();

    // Drag u1 onto the group header (above member rows)
    onDropOnGroup.mockClear();
    act(() => {
      fireEvent.pointerDown(screen.getByText('Loose Tab'), {
        button: 0,
        buttons: 1,
        pointerId: 22,
        clientX: 100,
        clientY: 26,
      });
      fireEvent.pointerMove(window, {
        button: 0,
        buttons: 1,
        pointerId: 22,
        clientX: 100,
        clientY: 68,
      });
      fireEvent.pointerUp(window, {
        button: 0,
        buttons: 0,
        pointerId: 22,
        clientX: 100,
        clientY: 68,
      });
    });
    expect(onDropOnGroup).toHaveBeenCalledWith('u1', 'g1', null);
  });

  it('drags an ungrouped tab into a collapsed group card with no sibling reorder indicator and renders mini favicon stack', async () => {
    const onReorder = vi.fn();
    const onDropOnGroup = vi.fn();
    const group: TabGroup = {
      id: 'g-col',
      name: 'Research',
      color: 'emerald',
      collapsed: true,
      workspaceId: DEFAULT_WORKSPACES[0]!.id,
    };
    const u1 = makeTab('u1', 'Top Loose', { groupId: null });
    const g1 = makeTab('g1', 'GitHub', { url: 'https://github.com/a/b', favicon: '', groupId: 'g-col' });
    const g2 = makeTab('g2', 'YouTube', { url: 'https://youtube.com/watch?v=1', favicon: '', groupId: 'g-col' });
    const g3 = makeTab('g3', 'Docs', { url: 'https://developer.mozilla.org', favicon: '', groupId: 'g-col' });
    const g4 = makeTab('g4', 'Fourth', { url: 'https://example.org', favicon: '', groupId: 'g-col' });
    const u2 = makeTab('u2', 'Bottom Loose', { groupId: null });

    let container!: HTMLElement;
    await act(async () => {
      ({ container } = render(
        <GroupDragHarness
          tabs={[u1, g1, g2, g3, g4, u2]}
          groups={[group]}
          onReorder={onReorder}
          onDropOnGroup={onDropOnGroup}
        />
      ));
      await Promise.resolve();
    });

    const strip = screen.getByTestId('group-strip');
    const card = container.querySelector('[data-group-drop-id="g-col"]')!;
    const u1El = container.querySelector('[data-tab-id="u1"]')!;
    const u2El = container.querySelector('[data-tab-id="u2"]')!;
    expect(card.querySelectorAll('[data-tab-id]')).toHaveLength(0);
    expect(card.querySelector('button[aria-expanded="false"]')).toBeTruthy();
    // Collapsed stack caps at 3 mini favicons
    const faviconStack = card.querySelector('button[aria-expanded="false"] span.flex.items-center');
    expect(faviconStack).toBeTruthy();
    expect(faviconStack!.children).toHaveLength(3);
    expect(card.textContent).toContain('4');

    mockRect(strip, 0, 0, 244, 600);
    mockRect(u1El, 8, 8, 236, 44);
    mockRect(card, 8, 52, 236, 88);
    mockRect(u2El, 8, 96, 236, 132);

    act(() => {
      fireEvent.pointerDown(screen.getByText('Top Loose'), {
        button: 0,
        buttons: 1,
        pointerId: 31,
        clientX: 100,
        clientY: 26,
      });
      fireEvent.pointerMove(window, {
        button: 0,
        buttons: 1,
        pointerId: 31,
        clientX: 100,
        clientY: 70,
      });
    });
    expect(card.className).toContain('aether-group-drop-active');

    act(() => {
      fireEvent.pointerUp(window, {
        button: 0,
        buttons: 0,
        pointerId: 31,
        clientX: 100,
        clientY: 70,
      });
    });
    expect(onDropOnGroup).toHaveBeenCalledWith('u1', 'g-col', null);
    expect(onReorder).not.toHaveBeenCalled();
  });

  it('drags a grouped tab out onto an ungrouped tab (non-adjacent & adjacent) and keeps intra-group reorder intact', async () => {
    const onReorder = vi.fn();
    const onDropOnGroup = vi.fn();
    const group: TabGroup = {
      id: 'g1',
      name: 'Work',
      color: 'amber',
      collapsed: false,
      workspaceId: DEFAULT_WORKSPACES[0]!.id,
    };
    const u1 = makeTab('u1', 'Loose Top', { groupId: null });
    const g1t1 = makeTab('g1t1', 'Work One', { groupId: 'g1' });
    const g1t2 = makeTab('g1t2', 'Work Two', { groupId: 'g1' });

    let container!: HTMLElement;
    await act(async () => {
      ({ container } = render(
        <GroupDragHarness
          tabs={[u1, g1t1, g1t2]}
          groups={[group]}
          onReorder={onReorder}
          onDropOnGroup={onDropOnGroup}
        />
      ));
      await Promise.resolve();
    });

    const strip = screen.getByTestId('group-strip');
    const card = container.querySelector('[data-group-drop-id="g1"]')!;
    const u1El = container.querySelector('[data-tab-id="u1"]')!;
    const g1t1El = container.querySelector('[data-tab-id="g1t1"]')!;
    const g1t2El = container.querySelector('[data-tab-id="g1t2"]')!;
    mockRect(strip, 0, 0, 244, 600);
    mockRect(u1El, 8, 8, 236, 44);
    mockRect(card, 8, 56, 236, 172);
    mockRect(g1t1El, 24, 96, 230, 132);
    mockRect(g1t2El, 24, 136, 230, 172);

    // 1. Non-adjacent drag out: g1t2 -> top half of u1 (ungroup + reorder before u1)
    act(() => {
      fireEvent.pointerDown(screen.getByText('Work Two'), {
        button: 0,
        buttons: 1,
        pointerId: 41,
        clientX: 100,
        clientY: 154,
      });
      fireEvent.pointerMove(window, {
        button: 0,
        buttons: 1,
        pointerId: 41,
        clientX: 100,
        clientY: 16,
      });
      fireEvent.pointerUp(window, {
        button: 0,
        buttons: 0,
        pointerId: 41,
        clientX: 100,
        clientY: 16,
      });
    });
    expect(onDropOnGroup).toHaveBeenCalledWith('g1t2', null, {
      targetTabId: 'u1',
      placeAfter: false,
    });
    expect(onReorder).not.toHaveBeenCalled();

    // 2. Adjacent drag out: g1t1 -> bottom half of u1 (resolveTabDropTarget returns null, still ungroups!)
    onDropOnGroup.mockClear();
    act(() => {
      fireEvent.pointerDown(screen.getByText('Work One'), {
        button: 0,
        buttons: 1,
        pointerId: 42,
        clientX: 100,
        clientY: 114,
      });
      fireEvent.pointerMove(window, {
        button: 0,
        buttons: 1,
        pointerId: 42,
        clientX: 100,
        clientY: 36,
      });
      fireEvent.pointerUp(window, {
        button: 0,
        buttons: 0,
        pointerId: 42,
        clientX: 100,
        clientY: 36,
      });
    });
    expect(onDropOnGroup).toHaveBeenCalledWith('g1t1', null, null);
    expect(onReorder).not.toHaveBeenCalled();

    // 3. Intra-group reorder: g1t1 -> bottom half of g1t2 calls onReorder, NOT onDropOnGroup
    onDropOnGroup.mockClear();
    act(() => {
      fireEvent.pointerDown(screen.getByText('Work One'), {
        button: 0,
        buttons: 1,
        pointerId: 43,
        clientX: 100,
        clientY: 114,
      });
      fireEvent.pointerMove(window, {
        button: 0,
        buttons: 1,
        pointerId: 43,
        clientX: 100,
        clientY: 162,
      });
      fireEvent.pointerUp(window, {
        button: 0,
        buttons: 0,
        pointerId: 43,
        clientX: 100,
        clientY: 162,
      });
    });
    expect(onReorder).toHaveBeenCalledWith('g1t1', 'g1t2', true);
    expect(onDropOnGroup).not.toHaveBeenCalled();
  });
});
