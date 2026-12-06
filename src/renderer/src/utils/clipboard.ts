let activeClearTimer: ReturnType<typeof setTimeout> | null = null;
let pendingExpectedValue: string | null = null;

export function cancelClipboardAutoClear(): void {
  if (activeClearTimer !== null) {
    clearTimeout(activeClearTimer);
    activeClearTimer = null;
  }
  pendingExpectedValue = null;
}

/**
 * Schedules clearing the clipboard after `delayMs` (default 30s) ONLY if the clipboard
 * still contains `value`. Never throws when the document is blurred/unfocused, and keeps
 * its timer at module scope so component unmount never cancels the pending scrub.
 */
export function scheduleClipboardAutoClear(value: string, delayMs = 30_000): void {
  if (activeClearTimer !== null) {
    clearTimeout(activeClearTimer);
    activeClearTimer = null;
  }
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
      // Do not attempt clipboard read/write while blurred (avoids phantom NotAllowedError).
      return;
    }

    const performClearIfUnchanged = async () => {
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
    };

    void performClearIfUnchanged();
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
