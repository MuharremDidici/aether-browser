import type { AetherAPI } from '@shared/ipc';
import { registerNativeClipboardBridge } from '../utils/clipboard';
import {
  createNativeTransportContext,
  type NativeIpcWindow,
} from './nativeTransport/core';
import { createNativeDataDomain } from './nativeTransport/data';
import { createNativeEventsDomain } from './nativeTransport/events';
import { createNativeSecurityDomain } from './nativeTransport/security';
import { createNativeSystemDomain } from './nativeTransport/system';
import { createNativeTabsDomain } from './nativeTransport/tabs';

export {
  AETHER_CHROME_STORAGE_PREFIX,
  BOOSTS_STORAGE_KEY,
  NOTES_KEY,
  READING_LIST_KEY,
  SESSIONS_STORAGE_KEY,
  getChannelTimeoutMs,
  isAetherChromeStorageKey,
  isNativeRustBridgeAvailable,
  normalizeContextActionResult,
  normalizeOkResult,
  normalizePdfResult,
  normalizeScreenshotResult,
  preserveAetherChromeLocalStorage,
  rangeToMs,
  readStorageJson,
  resetNativeTransportRefs,
  restoreAetherChromeLocalStorage,
  snapshotAetherChromeLocalStorage,
  stripTrackingParamsLocal,
  writeStorageJson,
  type NativeIpcWindow,
  type StorageSnapshotReader,
  type StorageSnapshotTarget,
  type StorageSnapshotWriter,
  type WebViewHostBridge,
  type WebViewMessageListenerEvent,
  type WebViewPostMessageEnvelope,
} from './nativeTransport/core';

/**
 * Native Rust + WebView2 (wry) JSON-RPC bridge implementing the full `AetherAPI`.
 * - Outgoing invokes: `window.ipc.postMessage(JSON.stringify({ id, channel, args }))`
 * - Incoming `PostWebMessageAsJson` envelopes (`window.chrome.webview` `message` event):
 *   - `{"t":"res","id":...,"ok":...,"p":...}`
 *   - `{"t":"ev","ch":...,"p":...}`
 * - Backwards-compatible fallbacks: `window.__aetherResolve(id, ok, payload)` and
 *   `window.__aetherEmit(channel, payload)`.
 */
export function createNativeRustAPI(
  ipc: { postMessage: (message: string) => void },
  targetWindow: NativeIpcWindow = window
): AetherAPI {
  const { invoke, subscribe } = createNativeTransportContext(ipc, targetWindow);
  const securityDomain = createNativeSecurityDomain(invoke);
  registerNativeClipboardBridge(securityDomain.clipboard);

  return {
    ...createNativeSystemDomain(invoke, (message) => ipc.postMessage(message)),
    ...createNativeTabsDomain(invoke),
    ...createNativeDataDomain(invoke),
    ...securityDomain,
    on: createNativeEventsDomain(subscribe),
  };
}
