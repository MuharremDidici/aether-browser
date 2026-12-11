let activeClearTimer: ReturnType<typeof setTimeout> | null = null;
let pendingExpectedValue: string | null = null;
let pendingFocusCleanup: (() => void) | null = null;

function clearPendingFocusListener(): void {
  if (pendingFocusCleanup) {
    pendingFocusCleanup();
    pendingFocusCleanup = null;
  }
}

async function scrubClipboardIfUnchanged(expected: string): Promise<void> {
  if (typeof navigator === 'undefined' || !navigator.clipboard?.writeText) {
    return;
  }
  try {
    if (typeof navigator.clipboard.readText === 'function') {
      const current = await navigator.clipboard.readText();
      if (current !== expected) {
        return;
      }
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
 * Schedules clearing the clipboard after `delayMs` (default 30s) ONLY if the clipboard
 * still contains `value`. Never throws when the document is blurred/unfocused, and keeps
 * its timer at module scope so component unmount never cancels the pending scrub.
 * If the window is blurred when the timer fires, defers the scrub until focus returns.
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

    if (expected === null || typeof navigator === 'undefined' || !navigator.clipboard?.writeText) {
      return;
    }
    if (typeof document !== 'undefined' && typeof document.hasFocus === 'function' && !document.hasFocus()) {
      // Do not attempt clipboard read/write while blurred (avoids phantom NotAllowedError);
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
 * Returns `true` if `writeText` succeeded, `false` otherwise (without throwing).
 */
export async function clipboardAutoClear(value: string, delayMs = 30_000): Promise<boolean> {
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
