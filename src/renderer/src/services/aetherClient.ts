/// <reference types="vite/client" />
import type { AetherAPI } from '@shared/ipc';
import type {
  BrowserProfile,
  CustomSearchEngine,
  ExtensionInstallResult,
  ExtensionsManifest,
  FilterListInfo,
  FilterListsStatus,
  ImportOptions,
  ImportResult,
  InstalledExtension,
  PasskeyAlgorithm,
  ProfileSwitchResult,
  ProfilesManifest,
  ReadingListItem,
  ScreenshotClip,
  ScreenshotMode,
  ScreenshotResult,
  SessionSnapshot,
  SidebarAppState,
  SiteBoostConfig,
  SpaceRouteEventPayload,
  SshKeyAlgorithm,
  TranslateCancelResult,
  TranslateErrorCode,
  TranslatePageOptions,
  TranslatePageResult,
  TranslatePageStatus,
  TranslateRenderMode,
  TranslateRestoreResult,
  TranslateStatePayload,
  TranslateTextOptions,
  TranslateTextResult,
  UserAgentPreset,
  VaultPasskeySummary,
  VaultSshKeySummary,
} from '@shared/types';
import type {
  FolderPickResult,
  ForgetfulDomainToggleResult,
  InlineAutofillKind,
  InlineAutofillRequest,
  InlineAutofillResult,
  PermissionPromptPayload,
  PermissionPromptResponsePayload,
  VaultAddress,
  VaultAddressInput,
  VaultBreachReport,
  VaultCard,
  VaultCardInput,
  VaultCardSummary,
} from '@shared/security-types';
import {
  DEFAULT_BOOST_CONFIG,
  compileBoostCss,
  isBoostActive,
  normalizeBoostConfig,
  sanitizeBoostFontFamily,
  sanitizeBoostSelector,
} from './boostUtils';
import {
  createNativeRustAPI,
  isNativeRustBridgeAvailable,
  normalizeContextActionResult,
  normalizeOkResult,
  normalizePdfResult,
  normalizeScreenshotResult,
  rangeToMs,
  resetNativeTransportRefs,
  stripTrackingParamsLocal,
  type NativeIpcWindow,
  type WebViewHostBridge,
  type WebViewMessageListenerEvent,
  type WebViewPostMessageEnvelope,
} from './nativeTransport';
import { createPreviewFallbackAPI } from './previewFallback';

export type {
  BrowserProfile,
  CustomSearchEngine,
  ExtensionInstallResult,
  ExtensionsManifest,
  FilterListInfo,
  FilterListsStatus,
  FolderPickResult,
  ForgetfulDomainToggleResult,
  ImportOptions,
  ImportResult,
  InlineAutofillKind,
  InlineAutofillRequest,
  InlineAutofillResult,
  InstalledExtension,
  NativeIpcWindow,
  PasskeyAlgorithm,
  PermissionPromptPayload,
  PermissionPromptResponsePayload,
  ProfileSwitchResult,
  ProfilesManifest,
  ReadingListItem,
  ScreenshotClip,
  ScreenshotMode,
  ScreenshotResult,
  SessionSnapshot,
  SidebarAppState,
  SiteBoostConfig,
  SpaceRouteEventPayload,
  SshKeyAlgorithm,
  TranslateCancelResult,
  TranslateErrorCode,
  TranslatePageOptions,
  TranslatePageResult,
  TranslatePageStatus,
  TranslateRenderMode,
  TranslateRestoreResult,
  TranslateStatePayload,
  TranslateTextOptions,
  TranslateTextResult,
  UserAgentPreset,
  VaultAddress,
  VaultAddressInput,
  VaultBreachReport,
  VaultCard,
  VaultCardInput,
  VaultCardSummary,
  VaultPasskeySummary,
  VaultSshKeySummary,
  WebViewHostBridge,
  WebViewMessageListenerEvent,
  WebViewPostMessageEnvelope,
};

export {
  DEFAULT_BOOST_CONFIG,
  compileBoostCss,
  isBoostActive,
  normalizeBoostConfig,
  sanitizeBoostFontFamily,
  sanitizeBoostSelector,
  createNativeRustAPI,
  createPreviewFallbackAPI,
  isNativeRustBridgeAvailable,
  normalizeContextActionResult,
  normalizeOkResult,
  normalizePdfResult,
  normalizeScreenshotResult,
  rangeToMs,
  stripTrackingParamsLocal,
};

let cachedClient: AetherAPI | null = null;

/**
 * Returns the active AetherAPI transport:
 * 1. Native Rust WebView2 (`window.ipc.postMessage` + `window.chrome.webview` `message` / `window.__aetherResolve`)
 * 2. Standalone browser / unit-test preview fallback (tree-shaken out of production builds)
 */
export function getAetherAPI(): AetherAPI {
  if (cachedClient) return cachedClient;
  if (typeof window !== 'undefined' && typeof window.ipc?.postMessage === 'function') {
    cachedClient = createNativeRustAPI(window.ipc, window);
    return cachedClient;
  }
  if (import.meta.env.DEV) {
    cachedClient = createPreviewFallbackAPI();
    return cachedClient;
  }
  throw new Error('[aetherClient] Native Rust WebView2 IPC bridge is unavailable in production.');
}

/** Resets cached singleton (used in Vitest unit tests). */
export function resetAetherAPICache(): void {
  cachedClient = null;
  resetNativeTransportRefs();
}

/**
 * Initiates native OS window drag on the frameless titlebar (wry / Windows).
 */
export function startWindowDrag(tabId?: string): void {
  getAetherAPI().window.startDrag(tabId);
}
