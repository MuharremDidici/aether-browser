// @vitest-environment happy-dom
import React, { useRef } from 'react';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_WORKSPACES } from '@shared/constants';
import type { Tab } from '@shared/types';
import { TabItem } from '../src/renderer/src/components/TabItem';
import { useTabDrag } from '../src/renderer/src/hooks/useTabDrag';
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
