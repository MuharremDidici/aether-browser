/// <reference types="vite/client" />

export interface IgnoredErrorEntry {
  scope: string;
  error: unknown;
  timestamp: number;
}

const MAX_IGNORED_ERRORS = 50;
const ignoredErrorRing: IgnoredErrorEntry[] = [];

/**
 * Records an intentionally swallowed / non-fatal error into a bounded ring buffer
 * and emits a `console.debug` line in development builds instead of failing silently.
 */
export function logIgnoredError(scope: string, err: unknown): void {
  if (ignoredErrorRing.length >= MAX_IGNORED_ERRORS) {
    ignoredErrorRing.shift();
  }
  ignoredErrorRing.push({
    scope,
    error: err,
    timestamp: Date.now(),
  });
  if (typeof import.meta !== 'undefined' && import.meta.env?.DEV) {
    console.debug(`[ignored:${scope}]`, err);
  }
}

export function getIgnoredErrorsForTests(): ReadonlyArray<IgnoredErrorEntry> {
  return ignoredErrorRing.slice();
}

export function resetIgnoredErrorsForTests(): void {
  ignoredErrorRing.length = 0;
}
