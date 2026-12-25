import { logIgnoredError } from './logIgnoredError';

export interface FireAndForgetIpcOptions {
  /** Scope label recorded in `logIgnoredError` when the promise rejects. */
  label?: string;
  /** Optional custom error handler invoked after recording the failure. */
  onError?: (err: unknown) => void;
  /** Optional toast/notifier callback (e.g. `showToast`) invoked on rejection. */
  notify?: (message: string, tone: 'error') => void;
  /** Optional localized fallback message used with `notify`. */
  errorMessage?: string;
}

/**
 * Safely attaches a rejection handler to a fire-and-forget IPC call so
 * unhandled promise rejections never escape event handlers or effects.
 */
export function fireAndForgetIpc<T>(
  promise: PromiseLike<T> | undefined | null,
  options?: FireAndForgetIpcOptions
): void {
  if (!promise || typeof promise.then !== 'function') return;
  const label = options?.label ?? 'ipc.fireAndForget';
  void Promise.resolve(promise).catch((err: unknown) => {
    logIgnoredError(label, err);
    options?.onError?.(err);
    if (options?.notify) {
      const msg =
        options.errorMessage ??
        (err instanceof Error && err.message.trim() ? err.message : 'Action failed');
      options.notify(msg, 'error');
    }
  });
}
