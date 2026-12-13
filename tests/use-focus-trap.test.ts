import { afterEach, describe, expect, it, vi } from 'vitest';

interface MockElement {
  tagName: string;
  attributes: Record<string, string>;
  computedStyle: { display: string; visibility: string; position: string };
  offsetParent: object | null;
  isConnected: boolean;
  children: MockElement[];
  focusCount: number;
  focus: () => void;
  hasAttribute: (name: string) => boolean;
  getAttribute: (name: string) => string | null;
  setAttribute: (name: string, val: string) => void;
  contains: (node: unknown) => boolean;
  querySelectorAll: (selector: string) => MockElement[];
}

function createMockElement(
  tagName: string,
  opts: {
    attrs?: Record<string, string>;
    visible?: boolean;
    computedVisibility?: 'visible' | 'hidden';
    computedDisplay?: string;
    connected?: boolean;
    children?: MockElement[];
    onFocus?: (el: MockElement) => void;
  } = {}
): MockElement {
  const attributes: Record<string, string> = { ...(opts.attrs ?? {}) };
  const children = opts.children ?? [];
  const el: MockElement = {
    tagName: tagName.toUpperCase(),
    attributes,
    computedStyle: {
      display: opts.computedDisplay ?? 'block',
      visibility: opts.computedVisibility ?? 'visible',
      position: 'static',
    },
    offsetParent: opts.visible === false ? null : {},
    isConnected: opts.connected ?? true,
    children,
    focusCount: 0,
    focus() {
      el.focusCount += 1;
      opts.onFocus?.(el);
    },
    hasAttribute(name: string) {
      return Object.prototype.hasOwnProperty.call(attributes, name);
    },
    getAttribute(name: string): string | null {
      return Object.prototype.hasOwnProperty.call(attributes, name) ? (attributes[name] ?? null) : null;
    },
    setAttribute(name: string, val: string) {
      attributes[name] = val;
    },
    contains(node: unknown): boolean {
      if (node === el) return true;
      return children.some((child) => child.contains(node));
    },
    querySelectorAll(_selector: string): MockElement[] {
      const result: MockElement[] = [];
      const visit = (nodes: MockElement[]) => {
        for (const n of nodes) {
          const isCandidate =
            (n.tagName === 'A' && n.hasAttribute('href')) ||
            ((n.tagName === 'BUTTON' || n.tagName === 'SELECT' || n.tagName === 'TEXTAREA') &&
              !n.hasAttribute('disabled')) ||
            (n.tagName === 'INPUT' &&
              !n.hasAttribute('disabled') &&
              n.getAttribute('type') !== 'hidden') ||
            (n.hasAttribute('tabindex') && n.getAttribute('tabindex') !== '-1');
          if (isCandidate) {
            result.push(n);
          }
          if (n.children.length > 0) {
            visit(n.children);
          }
        }
      };
      visit(children);
      return result;
    },
  };
  return el;
}

interface HarnessEnv {
  activeElement: MockElement | null;
  setActiveElement: (el: MockElement | null) => void;
  flushRaf: () => void;
  dispatchKeyDown: (init: {
    key: string;
    shiftKey?: boolean;
    isComposing?: boolean;
  }) => { defaultPrevented: boolean; propagationStopped: boolean };
  keydownListenerCount: () => number;
  cleanupEnv: () => void;
}

function setupDomHarness(): HarnessEnv {
  const origWindow = globalThis.window;
  const origDocument = globalThis.document;
  const origHTMLElement = globalThis.HTMLElement;

  let activeElement: MockElement | null = null;
  let rafSeq = 0;
  const rafQueue = new Map<number, () => void>();
  const keydownListeners = new Set<(e: KeyboardEvent) => void>();

  class FakeHTMLElement {}

  const fakeDoc = {
    get activeElement() {
      return activeElement;
    },
  };

  const fakeWindow = {
    requestAnimationFrame(cb: () => void): number {
      const id = ++rafSeq;
      rafQueue.set(id, cb);
      return id;
    },
    cancelAnimationFrame(id: number): void {
      rafQueue.delete(id);
    },
    addEventListener(type: string, listener: (e: KeyboardEvent) => void) {
      if (type === 'keydown') keydownListeners.add(listener);
    },
    removeEventListener(type: string, listener: (e: KeyboardEvent) => void) {
      if (type === 'keydown') keydownListeners.delete(listener);
    },
    getComputedStyle(el: MockElement) {
      return el.computedStyle ?? { display: 'block', visibility: 'visible', position: 'static' };
    },
  };

  Object.defineProperty(globalThis, 'HTMLElement', { value: FakeHTMLElement, configurable: true });
  Object.defineProperty(globalThis, 'document', { value: fakeDoc, configurable: true });
  Object.defineProperty(globalThis, 'window', { value: fakeWindow, configurable: true });

  return {
    get activeElement() {
      return activeElement;
    },
    setActiveElement(el: MockElement | null) {
      if (el) Object.setPrototypeOf(el, FakeHTMLElement.prototype);
      activeElement = el;
    },
    flushRaf() {
      const callbacks = Array.from(rafQueue.entries());
      rafQueue.clear();
      for (const [, cb] of callbacks) {
        cb();
      }
    },
    dispatchKeyDown(init) {
      let defaultPrevented = false;
      let propagationStopped = false;
      const evt = {
        key: init.key,
        shiftKey: Boolean(init.shiftKey),
        isComposing: Boolean(init.isComposing),
        preventDefault() {
          defaultPrevented = true;
        },
        stopPropagation() {
          propagationStopped = true;
        },
      } as unknown as KeyboardEvent;

      for (const listener of Array.from(keydownListeners)) {
        listener(evt);
      }
      return { defaultPrevented, propagationStopped };
    },
    keydownListenerCount() {
      return keydownListeners.size;
    },
    cleanupEnv() {
      Object.defineProperty(globalThis, 'window', { value: origWindow, configurable: true });
      Object.defineProperty(globalThis, 'document', { value: origDocument, configurable: true });
      Object.defineProperty(globalThis, 'HTMLElement', {
        value: origHTMLElement,
        configurable: true,
      });
    },
  };
}

describe('useFocusTrap', () => {
  let harness: HarnessEnv | null = null;

  afterEach(() => {
    vi.resetModules();
    vi.clearAllMocks();
    harness?.cleanupEnv();
    harness = null;
  });

  async function loadHookWithMockReact() {
    let effectCleanup: (() => void) | void;
    let effectFn: (() => (() => void) | void) | null = null;

    vi.doMock('react', () => ({
      useRef: <T,>(initial: T) => ({ current: initial }),
      useEffect: (fn: () => (() => void) | void) => {
        effectFn = fn;
      },
    }));

    const mod = await import('../src/renderer/src/hooks/useFocusTrap');
    return {
      useFocusTrap: mod.useFocusTrap,
      runEffect() {
        effectCleanup = effectFn?.();
      },
      runCleanup() {
        if (typeof effectCleanup === 'function') {
          effectCleanup();
          effectCleanup = undefined;
        }
      },
    };
  }

  it('does nothing when isOpen is false', async () => {
    harness = setupDomHarness();
    const { useFocusTrap, runEffect, runCleanup } = await loadHookWithMockReact();
    const container = createMockElement('div');

    useFocusTrap(false, { current: container as unknown as HTMLElement });
    runEffect();

    expect(harness.keydownListenerCount()).toBe(0);
    runCleanup();
  });

  it('auto-focuses the first visible focusable element, skips disabled/hidden/aria-hidden, and restores focus on close', async () => {
    harness = setupDomHarness();
    const triggerBtn = createMockElement('button', {
      onFocus: (el) => harness!.setActiveElement(el),
    });
    harness.setActiveElement(triggerBtn);

    const disabledBtn = createMockElement('button', { attrs: { disabled: '' } });
    const ariaHiddenBtn = createMockElement('button', { attrs: { 'aria-hidden': 'true' } });
    const hiddenInput = createMockElement('input', { visible: false });
    const firstValidBtn = createMockElement('button', {
      onFocus: (el) => harness!.setActiveElement(el),
    });
    const lastValidLink = createMockElement('a', {
      attrs: { href: 'https://aether.dev' },
      onFocus: (el) => harness!.setActiveElement(el),
    });

    const container = createMockElement('div', {
      children: [disabledBtn, ariaHiddenBtn, hiddenInput, firstValidBtn, lastValidLink],
    });

    const { useFocusTrap, runEffect, runCleanup } = await loadHookWithMockReact();
    useFocusTrap(true, { current: container as unknown as HTMLElement });
    runEffect();

    expect(harness.keydownListenerCount()).toBe(1);
    harness.flushRaf();

    expect(firstValidBtn.focusCount).toBe(1);
    expect(disabledBtn.focusCount).toBe(0);
    expect(ariaHiddenBtn.focusCount).toBe(0);
    expect(hiddenInput.focusCount).toBe(0);
    expect(harness.activeElement).toBe(firstValidBtn);

    // Tab forward on firstValidBtn should NOT preventDefault (native moves to lastValidLink)
    const tabMiddle = harness.dispatchKeyDown({ key: 'Tab' });
    expect(tabMiddle.defaultPrevented).toBe(false);

    // Shift+Tab on firstValidBtn wraps around to lastValidLink
    const shiftTabWrap = harness.dispatchKeyDown({ key: 'Tab', shiftKey: true });
    expect(shiftTabWrap.defaultPrevented).toBe(true);
    expect(lastValidLink.focusCount).toBe(1);
    expect(harness.activeElement).toBe(lastValidLink);

    // Tab on lastValidLink wraps around to firstValidBtn
    const tabWrap = harness.dispatchKeyDown({ key: 'Tab' });
    expect(tabWrap.defaultPrevented).toBe(true);
    expect(firstValidBtn.focusCount).toBe(2);
    expect(harness.activeElement).toBe(firstValidBtn);

    // Cleanup removes keydown listener and restores focus to triggerBtn
    runCleanup();
    expect(harness.keydownListenerCount()).toBe(0);
    harness.flushRaf();
    expect(triggerBtn.focusCount).toBe(1);
    expect(harness.activeElement).toBe(triggerBtn);
  });

  it('respects initialFocusRef and autoFocus=false, and falls back to container tabindex=-1 when empty', async () => {
    harness = setupDomHarness();
    const { useFocusTrap, runEffect, runCleanup } = await loadHookWithMockReact();

    // 1. initialFocusRef inside container
    const firstBtn = createMockElement('button', {
      onFocus: (el) => harness!.setActiveElement(el),
    });
    const preferredInput = createMockElement('input', {
      onFocus: (el) => harness!.setActiveElement(el),
    });
    const container1 = createMockElement('div', { children: [firstBtn, preferredInput] });

    useFocusTrap(true, { current: container1 as unknown as HTMLElement }, {
      initialFocusRef: { current: preferredInput as unknown as HTMLElement },
    });
    runEffect();
    harness.flushRaf();
    expect(preferredInput.focusCount).toBe(1);
    expect(firstBtn.focusCount).toBe(0);
    runCleanup();
    harness.flushRaf();

    // 2. Empty container sets tabindex=-1 and focuses container; Tab prevents default
    const emptyContainer = createMockElement('div', {
      onFocus: (el) => harness!.setActiveElement(el),
    });
    useFocusTrap(true, { current: emptyContainer as unknown as HTMLElement });
    runEffect();
    harness.flushRaf();
    expect(emptyContainer.getAttribute('tabindex')).toBe('-1');
    expect(emptyContainer.focusCount).toBe(1);
    const emptyTab = harness.dispatchKeyDown({ key: 'Tab' });
    expect(emptyTab.defaultPrevented).toBe(true);
    runCleanup();
    harness.flushRaf();

    // 3. autoFocus=false does not steal focus
    const otherBtn = createMockElement('button', {
      onFocus: (el) => harness!.setActiveElement(el),
    });
    const container3 = createMockElement('div', { children: [otherBtn] });
    useFocusTrap(
      true,
      { current: container3 as unknown as HTMLElement },
      { autoFocus: false }
    );
    runEffect();
    harness.flushRaf();
    expect(otherBtn.focusCount).toBe(0);
    runCleanup();
  });

  it('invokes onEscape with preventDefault and stopPropagation and skips restoring disconnected previous element', async () => {
    harness = setupDomHarness();
    const prevEl = createMockElement('button', { connected: false });
    harness.setActiveElement(prevEl);

    const onEscape = vi.fn();
    const btn = createMockElement('button', {
      onFocus: (el) => harness!.setActiveElement(el),
    });
    const container = createMockElement('div', { children: [btn] });

    const { useFocusTrap, runEffect, runCleanup } = await loadHookWithMockReact();
    useFocusTrap(true, { current: container as unknown as HTMLElement }, { onEscape });
    runEffect();
    harness.flushRaf();

    const escRes = harness.dispatchKeyDown({ key: 'Escape' });
    expect(escRes.defaultPrevented).toBe(true);
    expect(escRes.propagationStopped).toBe(true);
    expect(onEscape).toHaveBeenCalledTimes(1);

    runCleanup();
    harness.flushRaf();
    expect(prevEl.focusCount).toBe(0);
  });

  it('skips visibility:hidden elements even with offsetParent and ignores IME composing keys', async () => {
    harness = setupDomHarness();
    const onEscape = vi.fn();
    const hiddenVisBtn = createMockElement('button', {
      visible: true,
      computedVisibility: 'hidden',
      onFocus: (el) => harness!.setActiveElement(el),
    });
    const visibleBtn = createMockElement('button', {
      visible: true,
      onFocus: (el) => harness!.setActiveElement(el),
    });
    const container = createMockElement('div', { children: [hiddenVisBtn, visibleBtn] });

    const { useFocusTrap, runEffect, runCleanup } = await loadHookWithMockReact();
    useFocusTrap(true, { current: container as unknown as HTMLElement }, { onEscape });
    runEffect();
    harness.flushRaf();

    expect(hiddenVisBtn.focusCount).toBe(0);
    expect(visibleBtn.focusCount).toBe(1);
    expect(harness.activeElement).toBe(visibleBtn);

    // Escape during IME composition must not trigger onEscape
    const imeEsc = harness.dispatchKeyDown({ key: 'Escape', isComposing: true });
    expect(imeEsc.defaultPrevented).toBe(false);
    expect(onEscape).not.toHaveBeenCalled();

    runCleanup();
  });
});
