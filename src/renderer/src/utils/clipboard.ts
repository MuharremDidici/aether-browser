export interface NativeClipboardBridge {
  writeSensitive(text: string): Promise<boolean>;
  clearIfMatches(expected: string): Promise<boolean>;
}

let activeClearTimer: ReturnType<typeof setTimeout> | null = null;
let pendingExpectedValue: string | null = null;
let pendingFocusCleanup: (() => void) | null = null;
let nativeClipboardBridge: NativeClipboardBridge | null = null;

/**
 * Registers (or clears with `null`) the native OS clipboard bridge used for
 * blur-safe sensitive writes and atomic match-conditional scrubs.
 */
export function registerNativeClipboardBridge(bridge: NativeClipboardBridge | null): void {
  nativeClipboardBridge = bridge;
}

function clearPendingFocusListener(): void {
  if (pendingFocusCleanup) {
    pendingFocusCleanup();
    pendingFocusCleanup = null;
  }
}

export async function scrubClipboardIfUnchanged(expected: string): Promise<void> {
  if (nativeClipboardBridge) {
    try {
      await nativeClipboardBridge.clearIfMatches(expected);
    } catch {
      // Ignore native IPC / clipboard contention errors silently
    }
    return;
  }
  if (typeof navigator === 'undefined' || !navigator.clipboard?.writeText) {
    return;
  }
  try {
    if (typeof navigator.clipboard.readText !== 'function') {
      return;
    }
    const current = await navigator.clipboard.readText();
    if (current !== expected) {
      return;
    }
    await navigator.clipboard.writeText('');
  } catch {
    // Ignore NotAllowedError / focus loss silently
  }
}

export function cancelClipboardAutoClear(): void {
  if (activeClearTimer !== null) {
    clearTimeout(activeClearTimer);
    activeClearTimer = null;
  }
  clearPendingFocusListener();
  pendingExpectedValue = null;
}

/**
 * Immediately cancels any pending auto-clear timer and scrubs the clipboard if it
 * still contains the pending sensitive value (e.g., when the Password Vault locks).
 */
export async function flushClipboardAutoClear(): Promise<void> {
  if (activeClearTimer !== null) {
    clearTimeout(activeClearTimer);
    activeClearTimer = null;
  }
  clearPendingFocusListener();
  const expected = pendingExpectedValue;
  pendingExpectedValue = null;
  if (expected !== null) {
    await scrubClipboardIfUnchanged(expected);
  }
}

/**
 * Schedules clearing the clipboard after `delayMs` (default 30s) ONLY if the clipboard
 * still contains `value`. When a native clipboard bridge is registered, scrubs directly
 * via Win32 even while the window is blurred; otherwise defers DOM clipboard scrub until focus.
 */
export function scheduleClipboardAutoClear(value: string, delayMs = 30_000): void {
  if (activeClearTimer !== null) {
    clearTimeout(activeClearTimer);
    activeClearTimer = null;
  }
  clearPendingFocusListener();
  pendingExpectedValue = value;

  if (!value || delayMs <= 0) {
    pendingExpectedValue = null;
    return;
  }

  activeClearTimer = setTimeout(() => {
    const expected = pendingExpectedValue;
    activeClearTimer = null;
    pendingExpectedValue = null;

    if (expected === null) {
      return;
    }
    if (nativeClipboardBridge) {
      void scrubClipboardIfUnchanged(expected);
      return;
    }
    if (typeof navigator === 'undefined' || !navigator.clipboard?.writeText) {
      return;
    }
    if (typeof document !== 'undefined' && typeof document.hasFocus === 'function' && !document.hasFocus()) {
      // Do not attempt DOM clipboard read/write while blurred (avoids phantom NotAllowedError);
      // instead scrub once the window regains focus.
      if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
        const onFocus = () => {
          clearPendingFocusListener();
          if (typeof document.hasFocus !== 'function' || document.hasFocus()) {
            void scrubClipboardIfUnchanged(expected);
          }
        };
        window.addEventListener('focus', onFocus, { once: true });
        pendingFocusCleanup = () => {
          window.removeEventListener('focus', onFocus);
        };
      }
      return;
    }

    void scrubClipboardIfUnchanged(expected);
  }, delayMs);
}

/**
 * Copies `value` to clipboard and schedules auto-clear after `delayMs`.
 * Uses the native clipboard bridge when registered, falling back to `navigator.clipboard.writeText`.
 */
export async function clipboardAutoClear(value: string, delayMs = 30_000): Promise<boolean> {
  if (nativeClipboardBridge) {
    try {
      const ok = await nativeClipboardBridge.writeSensitive(value);
      if (ok) {
        scheduleClipboardAutoClear(value, delayMs);
        return true;
      }
    } catch {
      // Fall back to DOM clipboard below
    }
  }
  if (typeof navigator === 'undefined' || !navigator.clipboard?.writeText) {
    return false;
  }
  try {
    await navigator.clipboard.writeText(value);
    scheduleClipboardAutoClear(value, delayMs);
    return true;
  } catch {
    return false;
  }
}
