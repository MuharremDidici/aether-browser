import { scheduleClipboardAutoClear } from '../../src/renderer/src/utils/clipboard';

/**
 * Test helper that cancels any pending clipboard auto-clear timer and focus listener
 * without triggering a DOM or native clipboard read/write.
 */
export function cancelClipboardAutoClear(): void {
  scheduleClipboardAutoClear('', 0);
}
