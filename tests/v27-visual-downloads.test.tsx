// @vitest-environment happy-dom
import fs from 'node:fs';
import path from 'node:path';
import React from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import type { DownloadItem } from '@shared/types';
import {
  ApiContext,
  DownloadsContext,
  OverlayContext,
  OverlayCoreContext,
  SettingsCoreContext,
  TabsCoreContext,
  ToastActionsContext,
} from '../src/renderer/src/store/contexts';
import type {
  DownloadsContextValue,
  OverlayContextValue,
  OverlayCoreContextValue,
  SettingsCoreContextValue,
  TabsCoreContextValue,
  ToastTone,
} from '../src/renderer/src/store/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { TRANSLATIONS } from '../src/renderer/src/i18n/translations';
import {
  createPreviewFallbackAPI,
  resetAetherAPICache,
} from '../src/renderer/src/services/aetherClient';
import { registerNativeClipboardBridge } from '../src/renderer/src/utils/clipboard';
import { DownloadsPopover } from '../src/renderer/src/components/popovers/DownloadsPopover';
import { DownloadsPage } from '../src/renderer/src/components/pages/DownloadsPage';

const ROOT = path.resolve(__dirname, '..');

function makeDownload(overrides: Partial<DownloadItem> = {}): DownloadItem {
  return {
    id: 'dl-1',
    filename: 'aether-installer.exe',
    url: 'https://releases.aether.dev/v2.7.0/aether-installer.exe',
    savePath: 'C:\\Users\\Test\\Downloads\\aether-installer.exe',
    mimeType: 'application/octet-stream',
    totalBytes: 10_000_000,
    receivedBytes: 5_000_000,
    speedBytesPerSec: 1_000_000,
    state: 'progressing',
    startedAt: Date.now() - 5_000,
    isDangerous: false,
    ...overrides,
  };
}

function makeOverlayCore(overrides: Partial<OverlayCoreContextValue> = {}): OverlayCoreContextValue {
  return {
    sidebarPanel: 'none',
    setSidebarPanel: () => {},
    toggleSidebarPanel: () => {},
    verticalTabsCollapsed: false,
    setVerticalTabsCollapsed: () => {},
    glassDrawerOpen: false,
    setGlassDrawerOpen: () => {},
    activePopover: 'downloads',
    setActivePopover: () => {},
    focusOmnibox: () => {},
    commandPaletteOpen: false,
    setCommandPaletteOpen: () => {},
    findBarOpen: false,
    setFindBarOpen: () => {},
    clearDataModalOpen: false,
    setClearDataModalOpen: () => {},
    zenMode: false,
    setZenMode: () => {},
    visualSwitcherOpen: false,
    setVisualSwitcherOpen: () => {},
    qrModalOpen: false,
    setQrModalOpen: () => {},
    regionCaptureOpen: false,
    setRegionCaptureOpen: () => {},
    readerContent: null,
    setReaderContent: () => {},
    tabContextMenu: null,
    setTabContextMenu: () => {},
    hasOverlay: true,
    closeAllOverlays: () => {},
    ...overrides,
  };
}

function makeOverlayValue(overrides: Partial<OverlayContextValue> = {}): OverlayContextValue {
  return {
    ...makeOverlayCore(),
    lastScreenshot: null,
    setLastScreenshot: () => {},
    passwordPrompt: null,
    setPasswordPrompt: () => {},
    autofillState: null,
    setAutofillState: () => {},
    registerDismissHandler: () => () => {},
    cutoutCacheVersion: 0,
    invalidateCutouts: () => {},
    ...overrides,
  };
}

function makeTabsCoreValue(): TabsCoreContextValue {
  const ws = DEFAULT_WORKSPACES[0]!;
  return {
    ready: true,
    tabs: [],
    workspaceTabs: [],
    activeTabId: null,
    activeTab: null,
    tabGroups: [],
    workspaces: DEFAULT_WORKSPACES,
    activeWorkspaceId: ws.id,
    activeWorkspace: ws,
    splitView: {
      enabled: false,
      leftTabId: null,
      rightTabId: null,
      activePane: 'left',
      ratio: 0.5,
    },
    uncleanShutdown: false,
    dismissCrashBanner: () => {},
    openInternalPage: async () => {},
    toggleReaderMode: async () => {},
    closeTabsToRight: async () => 0,
  };
}

function renderWithDownloadsHarness(
  ui: React.ReactElement,
  options: {
    downloads: DownloadItem[];
    api?: AetherAPI;
    showToast?: (message: string, tone?: ToastTone) => void;
    clearUnreadDownload?: () => void;
  }
) {
  const api = options.api ?? createPreviewFallbackAPI();
  const downloadsValue: DownloadsContextValue = {
    downloads: options.downloads,
    hasUnreadDownload: false,
    clearUnreadDownload: options.clearUnreadDownload ?? (() => {}),
  };
  const overlayCore = makeOverlayCore();
  const overlayValue = makeOverlayValue();
  const toastActions = {
    showToast: options.showToast ?? (() => {}),
    dismissToast: () => {},
  };
  const settingsCore: SettingsCoreContextValue = {
    settings: { ...DEFAULT_SETTINGS, language: 'en' },
    accentId: 'indigo',
    setAccentId: () => {},
    customAccentHex: '',
    setCustomAccentHex: () => {},
    hydrated: true,
  };

  return render(
    <ApiContext.Provider value={api}>
      <SettingsCoreContext.Provider value={settingsCore}>
        <I18nProvider>
          <ToastActionsContext.Provider value={toastActions}>
            <TabsCoreContext.Provider value={makeTabsCoreValue()}>
              <OverlayCoreContext.Provider value={overlayCore}>
                <OverlayContext.Provider value={overlayValue}>
                  <DownloadsContext.Provider value={downloadsValue}>
                    {ui}
                  </DownloadsContext.Provider>
                </OverlayContext.Provider>
              </OverlayCoreContext.Provider>
            </TabsCoreContext.Provider>
          </ToastActionsContext.Provider>
        </I18nProvider>
      </SettingsCoreContext.Provider>
    </ApiContext.Provider>
  );
}

describe('v2.7 FR-2: Aura Glass 120Hz CSS & Downloads UX Polish', () => {
  beforeEach(async () => {
    await loadLocale('en');
    localStorage.setItem('aether.lang', 'en');
  });

  afterEach(() => {
    cleanup();
    registerNativeClipboardBridge(null);
    resetLocaleCache();
    resetAetherAPICache();
    vi.restoreAllMocks();
    localStorage.clear();
  });

  it('enforces zero transition-all, 120Hz GPU transitions, Aura motion tokens, and Eco/HC/PRM parity in index.css and Downloads components', () => {
    const css = fs.readFileSync(path.join(ROOT, 'src/renderer/src/index.css'), 'utf8');
    const popoverSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/popovers/DownloadsPopover.tsx'),
      'utf8'
    );
    const pageSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/pages/DownloadsPage.tsx'),
      'utf8'
    );

    for (const [name, src] of [
      ['index.css', css],
      ['DownloadsPopover.tsx', popoverSrc],
      ['DownloadsPage.tsx', pageSrc],
    ] as const) {
      expect(src, `${name} must not use transition-all`).not.toMatch(
        /\btransition-all\b|transition\s*:\s*all\b/
      );
      expect(src, `${name} must not transition width or max-width`).not.toMatch(
        /transition-\[(?:max-)?width\]/
      );
    }

    expect(css).toContain('--aether-ease-snappy:');
    expect(css).toContain('--aether-dur-micro:');
    expect(css).toContain('--aether-dur-state:');
    expect(css).toContain('.aether-streaming-cursor');
    expect(css).toContain('html.aether-eco .aether-glass');
    expect(css).toContain('html.aether-eco .aether-glass-popover');
    expect(css).toContain('html.aether-eco .aether-glass-capsule');
    expect(css).toContain('.high-contrast .unified-frame');
    expect(css).toContain('html.aether-mica.high-contrast .unified-frame');
    expect(css).toContain('.aether-btn-primary');
    expect(css).toMatch(/\.eco-reduced-motion[\s\S]*\.aether-streaming-cursor/);
    expect(css).toMatch(/@media\s*\(prefers-reduced-motion:\s*reduce\)[\s\S]*\.aether-streaming-cursor/);
  });

  it('renders DownloadsPopover with scaleX progress bars, status pills, tabular-nums speed+ETA, and Copy URL + IPC actions', async () => {
    const baseApi = createPreviewFallbackAPI();
    const pauseSpy = vi.spyOn(baseApi.downloads, 'pause').mockResolvedValue(true);
    const resumeSpy = vi.spyOn(baseApi.downloads, 'resume').mockResolvedValue(true);
    const cancelSpy = vi.spyOn(baseApi.downloads, 'cancel').mockResolvedValue(true);
    const openSpy = vi.spyOn(baseApi.downloads, 'open').mockResolvedValue(true);
    const folderSpy = vi.spyOn(baseApi.downloads, 'showInFolder').mockResolvedValue(true);
    const writeTextMock = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText: writeTextMock },
      configurable: true,
    });
    const toastSpy = vi.fn();

    const downloads: DownloadItem[] = [
      makeDownload({
        id: 'dl-active',
        filename: 'fedora.iso',
        url: 'https://cdn.example.org/fedora.iso',
        totalBytes: 10_000_000,
        receivedBytes: 5_000_000,
        speedBytesPerSec: 1_000_000,
        state: 'progressing',
      }),
      makeDownload({
        id: 'dl-paused',
        filename: 'archive.zip',
        url: 'https://cdn.example.org/archive.zip',
        totalBytes: 2_000_000,
        receivedBytes: 1_000_000,
        speedBytesPerSec: 0,
        state: 'paused',
      }),
      makeDownload({
        id: 'dl-done',
        filename: 'notes.pdf',
        url: 'https://cdn.example.org/notes.pdf',
        totalBytes: 2048,
        receivedBytes: 2048,
        speedBytesPerSec: 0,
        state: 'completed',
      }),
      makeDownload({
        id: 'dl-danger',
        filename: 'patch.bat',
        url: 'javascript:alert(1)',
        totalBytes: 512,
        receivedBytes: 512,
        speedBytesPerSec: 0,
        state: 'completed',
        isDangerous: true,
        dangerReason: 'Executable script',
      }),
    ];

    renderWithDownloadsHarness(<DownloadsPopover />, {
      downloads,
      api: baseApi,
      showToast: toastSpy,
    });

    // GPU-composited scaleX progress bar instead of width percentage
    const bars = screen.getAllByRole('progressbar');
    expect(bars.length).toBe(2);
    const activeFill = bars[0]!.firstElementChild as HTMLElement;
    expect(activeFill.className).toContain('transition-transform');
    expect(activeFill.className).toContain('origin-left');
    expect(activeFill.style.transform).toBe('scaleX(0.5)');

    // Speed + ETA formatted with tabular-nums (~5s remaining for 5MB @ 1MB/s)
    expect(screen.getByText(/\/s · ~5s/)).toBeTruthy();

    // Clear status pills
    expect(screen.getByText(TRANSLATIONS.en['downloads.filterInProgress']!)).toBeTruthy();
    expect(screen.getByText(TRANSLATIONS.en['downloads.filterCompleted']!)).toBeTruthy();
    expect(screen.getByText(TRANSLATIONS.en['downloads.execRisk']!)).toBeTruthy();

    // Pause / Resume / Cancel / Open / Show in folder / Copy URL
    fireEvent.click(screen.getByRole('button', { name: TRANSLATIONS.en['downloads.pause']! }));
    fireEvent.click(screen.getByRole('button', { name: TRANSLATIONS.en['downloads.resume']! }));
    fireEvent.click(screen.getAllByRole('button', { name: TRANSLATIONS.en['common.cancel']! })[0]!);
    fireEvent.click(screen.getAllByRole('button', { name: TRANSLATIONS.en['downloads.openFile']! })[0]!);
    fireEvent.click(screen.getAllByRole('button', { name: TRANSLATIONS.en['downloads.showInFolder']! })[0]!);

    await waitFor(() => {
      expect(pauseSpy).toHaveBeenCalledWith('dl-active');
      expect(resumeSpy).toHaveBeenCalledWith('dl-paused');
      expect(cancelSpy).toHaveBeenCalledWith('dl-active');
      expect(openSpy).toHaveBeenCalledWith('dl-done');
      expect(folderSpy).toHaveBeenCalledWith('dl-done');
    });

    // Copy URL is rendered only for safe http(s) URLs (3 out of 4 items; javascript: excluded)
    const copyUrlButtons = screen.getAllByRole('button', {
      name: TRANSLATIONS.en['downloads.copyUrl']!,
    });
    expect(copyUrlButtons.length).toBe(3);
    await act(async () => {
      fireEvent.click(copyUrlButtons[0]!);
    });
    expect(writeTextMock).toHaveBeenCalledWith('https://cdn.example.org/fedora.iso');
    expect(toastSpy).toHaveBeenCalledWith(TRANSLATIONS.en['tabs.copiedUrl'], 'success');

    // Dangerous file confirmation gate stays intact
    const openButtons = screen.getAllByRole('button', {
      name: TRANSLATIONS.en['downloads.openFile']!,
    });
    fireEvent.click(openButtons[1]!);
    expect(openSpy).not.toHaveBeenCalledWith('dl-danger');
    fireEvent.click(screen.getByRole('button', { name: TRANSLATIONS.en['downloads.openAnyway']! }));
    await waitFor(() => {
      expect(openSpy).toHaveBeenCalledWith('dl-danger', true);
    });
  });

  it('falls back to utils/clipboard.ts native bridge when navigator.clipboard is unavailable and polishes DownloadsPage actions', async () => {
    const baseApi = createPreviewFallbackAPI();
    const openSpy = vi.spyOn(baseApi.downloads, 'open').mockResolvedValue(true);
    const writeSensitiveSpy = vi.fn().mockResolvedValue(true);
    const clearIfMatchesSpy = vi.fn().mockResolvedValue(true);
    registerNativeClipboardBridge({
      writeSensitive: writeSensitiveSpy,
      clearIfMatches: clearIfMatchesSpy,
    });
    Object.defineProperty(navigator, 'clipboard', {
      value: undefined,
      configurable: true,
    });
    const toastSpy = vi.fn();

    const downloads: DownloadItem[] = [
      makeDownload({
        id: 'page-active',
        filename: 'sdk.tar.gz',
        url: 'https://downloads.aether.dev/sdk.tar.gz',
        totalBytes: 4_000_000,
        receivedBytes: 1_000_000,
        speedBytesPerSec: 500_000,
        state: 'progressing',
      }),
      makeDownload({
        id: 'page-failed',
        filename: 'broken.zip',
        url: 'https://downloads.aether.dev/broken.zip',
        totalBytes: 1_000_000,
        receivedBytes: 250_000,
        speedBytesPerSec: 0,
        state: 'interrupted',
      }),
      makeDownload({
        id: 'page-danger',
        filename: 'setup.exe',
        url: 'https://downloads.aether.dev/setup.exe',
        totalBytes: 1024,
        receivedBytes: 1024,
        speedBytesPerSec: 0,
        state: 'completed',
        isDangerous: true,
        dangerReason: 'Executable binary',
      }),
    ];

    renderWithDownloadsHarness(<DownloadsPage />, {
      downloads,
      api: baseApi,
      showToast: toastSpy,
    });

    // GPU-composited scaleX progress bar in DownloadsPage
    const progressBar = screen.getByRole('progressbar');
    const fill = progressBar.firstElementChild as HTMLElement;
    expect(fill.className).toContain('transition-transform');
    expect(fill.className).toContain('origin-left');
    expect(fill.style.transform).toBe('scaleX(0.25)');

    // Copy Download URL falls back to native clipboard bridge cleanly
    const copyButtons = screen.getAllByRole('button', {
      name: TRANSLATIONS.en['downloads.copyUrl']!,
    });
    expect(copyButtons.length).toBe(3);
    await act(async () => {
      fireEvent.click(copyButtons[0]!);
    });
    expect(writeSensitiveSpy).toHaveBeenCalledWith('https://downloads.aether.dev/sdk.tar.gz');
    expect(toastSpy).toHaveBeenCalledWith(TRANSLATIONS.en['tabs.copiedUrl'], 'success');

    // Dangerous file confirmation modal in DownloadsPage
    fireEvent.click(screen.getByRole('button', { name: TRANSLATIONS.en['downloads.openFile']! }));
    expect(openSpy).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: TRANSLATIONS.en['downloads.openAnyway']! }));
    await waitFor(() => {
      expect(openSpy).toHaveBeenCalledWith('page-danger', true);
    });
  });
});
