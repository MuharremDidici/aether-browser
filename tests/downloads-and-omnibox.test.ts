import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import type { DownloadItem, OmniboxSuggestion } from '../src/shared/types';
import {
  collectDownloadNotifications,
  computeAggregateDownloadProgress,
  computeItemDownloadProgress,
  seedDownloadNotificationSets,
} from '../src/renderer/src/utils/downloads';
import {
  buildOmniboxSuggestions,
  shouldExecuteOmniboxSuggestion,
  shouldFetchRemoteOmniboxSuggestions,
} from '../src/renderer/src/components/omnibox/omniboxUtils';
import {
  BrowserProvider,
  DownloadsContext,
  OverlayContext,
} from '../src/renderer/src/store/useBrowserStore';
import { I18nProvider } from '../src/renderer/src/i18n';
import { DownloadsPopover } from '../src/renderer/src/components/popovers/DownloadsPopover';
import { PasswordPopover } from '../src/renderer/src/components/popovers/PasswordPopover';

function makeDownload(overrides: Partial<DownloadItem> = {}): DownloadItem {
  return {
    id: 'dl-1',
    filename: 'installer.exe',
    url: 'https://example.com/installer.exe',
    savePath: 'C:\\Downloads\\installer.exe',
    mimeType: 'application/octet-stream',
    totalBytes: 1024,
    receivedBytes: 512,
    speedBytesPerSec: 256,
    state: 'progressing',
    startedAt: 1000,
    isDangerous: false,
    ...overrides,
  };
}

describe('Downloads progress, notification deduplication & popover', () => {
  it('treats totalBytes === 0 as indeterminate instead of jumping to 100%', () => {
    const indeterminate = makeDownload({ id: 'dl-ind', totalBytes: 0, receivedBytes: 4096 });
    expect(computeItemDownloadProgress(indeterminate)).toEqual({
      hasKnownTotal: false,
      percent: 0,
    });
    expect(computeAggregateDownloadProgress([indeterminate])).toEqual({
      activeCount: 1,
      isIndeterminate: true,
      percent: 0,
    });

    const known = makeDownload({ id: 'dl-known', totalBytes: 1000, receivedBytes: 250 });
    expect(computeAggregateDownloadProgress([indeterminate, known])).toEqual({
      activeCount: 2,
      isIndeterminate: false,
      percent: 25,
    });
  });

  it('skips initial snapshot and deduplicates started, completed (sha256), and interrupted events', () => {
    const startedIds = new Set<string>();
    const terminalIds = new Set<string>();

    const initial = [makeDownload({ id: 'old-1', state: 'completed', receivedBytes: 1024 })];
    seedDownloadNotificationSets(initial, startedIds, terminalIds);
    expect(collectDownloadNotifications(initial, startedIds, terminalIds).events).toEqual([]);

    // New download starts
    const dlStart = makeDownload({ id: 'dl-new', state: 'progressing', receivedBytes: 100 });
    const batch1 = collectDownloadNotifications([...initial, dlStart], startedIds, terminalIds);
    expect(batch1.clearUnread).toBe(true);
    expect(batch1.markUnread).toBe(false);
    expect(batch1.events.map((e) => e.type)).toEqual(['started']);

    // Progress tick does not re-emit started
    const dlTick = makeDownload({ id: 'dl-new', state: 'progressing', receivedBytes: 600 });
    const batch2 = collectDownloadNotifications([...initial, dlTick], startedIds, terminalIds);
    expect(batch2.events).toEqual([]);

    // First completion event (sha256 pending) -> emits completed & marks unread
    const dlDone1 = makeDownload({ id: 'dl-new', state: 'completed', receivedBytes: 1024 });
    const batch3 = collectDownloadNotifications([...initial, dlDone1], startedIds, terminalIds);
    expect(batch3.markUnread).toBe(true);
    expect(batch3.events.map((e) => e.type)).toEqual(['completed']);

    // Second completion event (with sha256) -> deduplicated, no duplicate toast
    const dlDone2 = makeDownload({
      id: 'dl-new',
      state: 'completed',
      receivedBytes: 1024,
      sha256: 'abc123',
    });
    const batch4 = collectDownloadNotifications([...initial, dlDone2], startedIds, terminalIds);
    expect(batch4.events).toEqual([]);

    // Interrupted download emits failed once
    const dlFail = makeDownload({ id: 'dl-fail', state: 'interrupted', receivedBytes: 120 });
    const batch5 = collectDownloadNotifications(
      [...initial, dlDone2, dlFail],
      startedIds,
      terminalIds
    );
    expect(batch5.events.map((e) => e.type)).toEqual(['interrupted']);
    expect(
      collectDownloadNotifications([...initial, dlDone2, dlFail], startedIds, terminalIds).events
    ).toEqual([]);
  });

  it('renders DownloadsPopover with interactive cutout attributes and progress bars', () => {
    const items = [
      makeDownload({ id: 'd1', filename: 'video.mp4', totalBytes: 2000, receivedBytes: 1000 }),
      makeDownload({ id: 'd2', filename: 'stream.bin', totalBytes: 0, receivedBytes: 512 }),
    ];

    const overlayValue = {
      sidebarPanel: 'none' as const,
      setSidebarPanel: () => {},
      toggleSidebarPanel: () => {},
      verticalTabsCollapsed: false,
      setVerticalTabsCollapsed: () => {},
      activePopover: 'downloads' as const,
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
      lastScreenshot: null,
      setLastScreenshot: () => {},
      readerContent: null,
      setReaderContent: () => {},
      tabContextMenu: null,
      setTabContextMenu: () => {},
      hasOverlay: false,
      passwordPrompt: null,
      setPasswordPrompt: () => {},
      autofillState: null,
      setAutofillState: () => {},
      closeAllOverlays: () => {},
    };

    const html = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(
            OverlayContext.Provider,
            { value: overlayValue },
            React.createElement(
              DownloadsContext.Provider,
              {
                value: {
                  downloads: items,
                  hasUnreadDownload: true,
                  clearUnreadDownload: () => {},
                },
              },
              React.createElement(DownloadsPopover)
            )
          )
        )
      )
    );

    expect(html).toContain('role="dialog"');
    expect(html).toContain('data-aether-cutout="true"');
    expect(html).toContain('data-cutout-interactive="true"');
    expect(html).toContain('video.mp4');
    expect(html).toContain('50%');
    expect(html).toContain('stream.bin');
    expect(html).toContain('aether-loading-bar');
  });

  it('renders PasswordPopover save prompt with inline unlock when vault is locked', () => {
    const overlayValue = {
      sidebarPanel: 'none' as const,
      setSidebarPanel: () => {},
      toggleSidebarPanel: () => {},
      verticalTabsCollapsed: false,
      setVerticalTabsCollapsed: () => {},
      activePopover: 'password' as const,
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
      lastScreenshot: null,
      setLastScreenshot: () => {},
      readerContent: null,
      setReaderContent: () => {},
      tabContextMenu: null,
      setTabContextMenu: () => {},
      hasOverlay: false,
      passwordPrompt: {
        id: 'prompt-1',
        tabId: 'tab-1',
        origin: 'https://www.instagram.com',
        title: 'Instagram',
        username: 'alice',
        passwordLength: 12,
        mode: 'save' as const,
        vaultInitialized: true,
        vaultUnlocked: false,
      },
      setPasswordPrompt: () => {},
      autofillState: null,
      setAutofillState: () => {},
      closeAllOverlays: () => {},
    };

    const html = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(
            OverlayContext.Provider,
            { value: overlayValue },
            React.createElement(PasswordPopover)
          )
        )
      )
    );

    expect(html).toContain('role="dialog"');
    expect(html).toContain('data-aether-cutout="true"');
    expect(html).toContain('https://www.instagram.com');
    expect(html).toContain('value="alice"');
    expect(html).toContain('type="password"');
  });
});

describe('Omnibox Row 1 navigation & ? forced search', () => {
  const remoteYouTube: OmniboxSuggestion[] = [
    {
      type: 'url',
      title: 'Youtube — youtube.com',
      subtitle: 'https://www.youtube.com/',
      url: 'https://www.youtube.com/',
      score: 1320,
    },
    {
      type: 'search',
      title: 'Search for "yo"',
      subtitle: 'https://www.google.com/search?q=yo',
      url: 'https://www.google.com/search?q=yo',
      score: 280,
    },
  ];

  it('places synthesized YouTube URL at Row 0 for "yo" and executes it even without inlineAutofill', () => {
    const list = buildOmniboxSuggestions({
      query: 'yo',
      bookmarks: [],
      tabs: [],
      activeTabId: 'tab-1',
      activeWorkspaceId: 'ws-default',
      workspaceMap: new Map(),
      remoteSuggestions: remoteYouTube,
      defaultSearchEngineId: 'google',
      customSearchEngines: [],
    });

    expect(list[0]!.type).toBe('url');
    expect(list[0]!.url).toBe('https://www.youtube.com/');
    expect(shouldExecuteOmniboxSuggestion(list[0], false, false)).toBe(true);
    expect(shouldFetchRemoteOmniboxSuggestions('yo')).toBe(true);
  });

  it('supports "? <query>" to force a search instead of navigating to Row 1 URL match', () => {
    const list = buildOmniboxSuggestions({
      query: '? yo',
      bookmarks: [],
      tabs: [],
      activeTabId: 'tab-1',
      activeWorkspaceId: 'ws-default',
      workspaceMap: new Map(),
      remoteSuggestions: remoteYouTube,
      defaultSearchEngineId: 'google',
      customSearchEngines: [],
    });

    expect(list).toHaveLength(1);
    expect(list[0]!.type).toBe('search');
    expect(list[0]!.url).toBe('https://www.google.com/search?q=yo');
    expect(shouldFetchRemoteOmniboxSuggestions('? yo')).toBe(false);
    expect(shouldExecuteOmniboxSuggestion(list[0], false, false)).toBe(true);
  });

  it('skips remote suggest for bangs, custom @engines, and full URLs', () => {
    expect(shouldFetchRemoteOmniboxSuggestions('!g cats')).toBe(false);
    expect(shouldFetchRemoteOmniboxSuggestions('@yt music')).toBe(false);
    expect(shouldFetchRemoteOmniboxSuggestions('https://youtube.com')).toBe(false);
    expect(shouldFetchRemoteOmniboxSuggestions('youtube.com')).toBe(false);
  });
});
