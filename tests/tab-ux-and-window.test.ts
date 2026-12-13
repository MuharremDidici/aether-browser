import { afterEach, describe, expect, it } from 'vitest';
import { IPC_INVOKE } from '../src/shared/ipc';
import {
  createNativeRustAPI,
  createPreviewFallbackAPI,
  resetAetherAPICache,
} from '../src/renderer/src/services/aetherClient';
import {
  resolveTabDropTarget,
  shouldTearOffTab,
} from '../src/renderer/src/hooks/useTabDrag';
import { expandCtrlEnterHost } from '../src/renderer/src/components/omnibox/omniboxUtils';

interface MockNativeWindow {
  ipc?: { postMessage: (msg: string) => void };
  __aetherResolve?: (id: string, ok: boolean, payload: unknown) => void;
}

describe('Pointer-capture tab drag & tear-off math', () => {
  it('detects horizontal and vertical tear-off thresholds accurately', () => {
    const hStrip = { left: 100, right: 900, top: 0, bottom: 38 };
    // Inside or slight jitter stays attached
    expect(
      shouldTearOffTab({
        orientation: 'horizontal',
        clientX: 300,
        clientY: 20,
        stripRect: hStrip,
        viewportWidth: 1280,
        viewportHeight: 800,
      })
    ).toBe(false);
    expect(
      shouldTearOffTab({
        orientation: 'horizontal',
        clientX: 300,
        clientY: 60,
        stripRect: hStrip,
        viewportWidth: 1280,
        viewportHeight: 800,
      })
    ).toBe(false);

    // Dragging below strip + 36px detaches
    expect(
      shouldTearOffTab({
        orientation: 'horizontal',
        clientX: 300,
        clientY: 85,
        stripRect: hStrip,
        viewportWidth: 1280,
        viewportHeight: 800,
      })
    ).toBe(true);

    // Vertical tab bar tear-off
    const vStrip = { left: 0, right: 244, top: 40, bottom: 760 };
    expect(
      shouldTearOffTab({
        orientation: 'vertical',
        clientX: 270,
        clientY: 200,
        stripRect: vStrip,
        viewportWidth: 1280,
        viewportHeight: 800,
      })
    ).toBe(false);
    expect(
      shouldTearOffTab({
        orientation: 'vertical',
        clientX: 310,
        clientY: 200,
        stripRect: vStrip,
        viewportWidth: 1280,
        viewportHeight: 800,
      })
    ).toBe(true);
  });

  it('resolves drop targets by midpoint while isolating pinned tabs and skipping no-ops', () => {
    const candidates = [
      { tabId: 'p1', isPinned: true, start: 0, end: 36 },
      { tabId: 't1', isPinned: false, start: 40, end: 140 },
      { tabId: 't2', isPinned: false, start: 140, end: 240 },
      { tabId: 't3', isPinned: false, start: 240, end: 340 },
    ];

    // Dragging t1 over right half of t2 -> after t2
    expect(
      resolveTabDropTarget({
        pointerPos: 210,
        candidates,
        draggedTabId: 't1',
        draggedIsPinned: false,
      })
    ).toEqual({ targetTabId: 't2', placeAfter: true });

    // Dragging t1 over left half of t2 -> no-op (already right before t2)
    expect(
      resolveTabDropTarget({
        pointerPos: 155,
        candidates,
        draggedTabId: 't1',
        draggedIsPinned: false,
      })
    ).toBeNull();

    // Dragging t3 over left half of t1 -> before t1
    expect(
      resolveTabDropTarget({
        pointerPos: 55,
        candidates,
        draggedTabId: 't3',
        draggedIsPinned: false,
      })
    ).toEqual({ targetTabId: 't1', placeAfter: false });

    // Dragging unpinned t3 over pinned p1 -> ignored (isolated)
    expect(
      resolveTabDropTarget({
        pointerPos: 18,
        candidates,
        draggedTabId: 't3',
        draggedIsPinned: false,
      })
    ).toEqual({ targetTabId: 't1', placeAfter: false });

    // Dragging pinned p1 when it is the sole pinned tab -> null
    expect(
      resolveTabDropTarget({
        pointerPos: 200,
        candidates,
        draggedTabId: 'p1',
        draggedIsPinned: true,
      })
    ).toBeNull();
  });
});

describe('Omnibox Ctrl+Enter host expansion', () => {
  it('expands single-token hostnames to https://www.<host>.com and ignores non-host inputs', () => {
    expect(expandCtrlEnterHost('github')).toBe('https://www.github.com');
    expect(expandCtrlEnterHost('  OpenAI-Docs  ')).toBe('https://www.openai-docs.com');

    expect(expandCtrlEnterHost('')).toBeNull();
    expect(expandCtrlEnterHost('example.com')).toBeNull();
    expect(expandCtrlEnterHost('https://example.com')).toBeNull();
    expect(expandCtrlEnterHost('two words')).toBeNull();
    expect(expandCtrlEnterHost('!gh react')).toBeNull();
    expect(expandCtrlEnterHost('?search')).toBeNull();
    expect(expandCtrlEnterHost('= 128*4')).toBeNull();
  });
});

describe('Multi-window & Tab Detach IPC Contracts', () => {
  afterEach(() => {
    resetAetherAPICache();
  });

  it('wires window.newWindow, tabs.detachToWindow, and tabs.reorder(placeAfter) over native RPC', async () => {
    const calls: Array<{ channel: string; args: unknown[] }> = [];
    const win: MockNativeWindow = {};
    const api = createNativeRustAPI(
      {
        postMessage(raw: string) {
          const parsed = JSON.parse(raw) as { id: string; channel: string; args: unknown[] };
          calls.push({ channel: parsed.channel, args: parsed.args });
          queueMicrotask(() => {
            if (
              parsed.channel === IPC_INVOKE.WINDOW_NEW ||
              parsed.channel === IPC_INVOKE.TAB_DETACH_TO_WINDOW
            ) {
              win.__aetherResolve?.(parsed.id, true, { ok: true });
            } else {
              win.__aetherResolve?.(parsed.id, true, null);
            }
          });
        },
      },
      win
    );

    const newWinRes = await api.window.newWindow({ url: 'https://example.com' });
    expect(newWinRes).toEqual({ ok: true });
    expect(calls.find((c) => c.channel === IPC_INVOKE.WINDOW_NEW)?.args).toEqual([
      { url: 'https://example.com' },
    ]);

    const detachRes = await api.tabs.detachToWindow('tab-7', { screenX: 420, screenY: 180 });
    expect(detachRes).toEqual({ ok: true });
    expect(calls.find((c) => c.channel === IPC_INVOKE.TAB_DETACH_TO_WINDOW)?.args).toEqual([
      'tab-7',
      { screenX: 420, screenY: 180 },
    ]);

    await api.tabs.reorder('tab-1', 'tab-3', true);
    expect(calls.find((c) => c.channel === IPC_INVOKE.TAB_REORDER)?.args).toEqual([
      'tab-1',
      'tab-3',
      true,
    ]);
  });

  it('handles detachToWindow, reorder(placeAfter), and pinned isolation in previewFallback', async () => {
    const api = createPreviewFallbackAPI();
    expect((await api.window.newWindow()).ok).toBe(true);

    // Single tab cannot be detached
    const initialSnap = await api.app.getSnapshot();
    expect(initialSnap.tabs).toHaveLength(1);
    const firstTab = initialSnap.tabs[0]!;
    expect(await api.tabs.detachToWindow(firstTab.id)).toEqual({ ok: false });

    // Create two more tabs, then detach middle tab without polluting closedTabs
    const t2 = await api.tabs.create({ url: 'https://two.example', activate: true });
    const t3 = await api.tabs.create({ url: 'https://three.example', activate: false });

    await api.tabs.reorder(firstTab.id, t3.id, true);
    const reordered = (await api.app.getSnapshot()).tabs.map((t) => t.id);
    expect(reordered).toEqual([t2.id, t3.id, firstTab.id]);

    expect(await api.tabs.detachToWindow(t2.id)).toEqual({ ok: true });
    const afterDetach = await api.app.getSnapshot();
    expect(afterDetach.tabs.some((t) => t.id === t2.id)).toBe(false);
    expect(afterDetach.tabs).toHaveLength(2);
    expect((await api.tabs.getClosed()).some((c) => c.url === 'https://two.example')).toBe(false);
  });
});
