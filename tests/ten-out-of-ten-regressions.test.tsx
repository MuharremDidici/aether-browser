// @vitest-environment happy-dom
import fs from 'node:fs';
import path from 'node:path';
import React, { act } from 'react';
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES, SEARCH_ENGINES } from '@shared/constants';
import type { BrowserSettings, Tab, Workspace } from '@shared/types';
import { I18nProvider, loadLocale, resetLocaleCache, useI18n } from '../src/renderer/src/i18n';
import type { LanguageCode } from '../src/renderer/src/i18n/types';
import { TRANSLATIONS } from '../src/renderer/src/i18n/translations';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import {
  ApiContext,
  BookmarksContext,
  OverlayContext,
  SettingsCoreContext,
  TabsCoreContext,
  ToastActionsContext,
  ToastListContext,
} from '../src/renderer/src/store/contexts';
import type {
  OverlayContextValue,
  SettingsCoreContextValue,
  TabsCoreContextValue,
  ToastItem,
} from '../src/renderer/src/store/types';
import { LockedSpaceGate } from '../src/renderer/src/components/LockedSpaceGate';
import { ToastContainer } from '../src/renderer/src/components/ToastContainer';
import { CommandPalette } from '../src/renderer/src/components/CommandPalette';
import { NtpSearchBar } from '../src/renderer/src/components/pages/newtab/NtpSearchBar';
import {
  getTabDragTransformStyle,
  type ActiveTabDragState,
} from '../src/renderer/src/hooks/useTabDrag';
import {
  AI_CHAT_MAX_MESSAGES,
  capMessages,
  pruneClosedPrivateChats,
  type PanelChatMessage,
} from '../src/renderer/src/components/panels/ai/aiChatUtils';

const makeTab = (overrides: Partial<Tab> = {}): Tab => ({
  id: 'tab-1',
  url: 'https://example.com',
  title: 'Example',
  favicon: '',
  isLoading: false,
  canGoBack: false,
  canGoForward: false,
  isPinned: false,
  isMuted: false,
  isAudible: false,
  isHibernated: false,
  groupId: null,
  workspaceId: DEFAULT_WORKSPACES[0]!.id,
  memoryKB: 24_000,
  cpuPercent: 0.2,
  lastActiveAt: 1_000,
  isPrivate: false,
  zoomFactor: 1,
  ...overrides,
});

const makeWorkspace = (overrides: Partial<Workspace> = {}): Workspace => ({
  id: 'ws-1',
  name: 'Work',
  icon: 'briefcase',
  color: 'indigo',
  partition: 'persist:ws-1',
  isPrivate: false,
  strictIsolation: false,
  ...overrides,
});

const makeOverlay = (overrides: Partial<OverlayContextValue> = {}): OverlayContextValue => ({
  sidebarPanel: 'none',
  setSidebarPanel: () => {},
  toggleSidebarPanel: () => {},
  verticalTabsCollapsed: false,
  setVerticalTabsCollapsed: () => {},
  activePopover: 'none',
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
  ...overrides,
});

const makeTabsCore = (overrides: Partial<TabsCoreContextValue> = {}): TabsCoreContextValue => {
  const ws = makeWorkspace();
  const tab = makeTab({ workspaceId: ws.id });
  return {
    ready: true,
    tabs: [tab],
    workspaceTabs: [tab],
    activeTabId: tab.id,
    activeTab: tab,
    tabGroups: [],
    workspaces: [ws],
    activeWorkspaceId: ws.id,
    activeWorkspace: ws,
    splitView: {
      enabled: false,
      leftTabId: null,
      rightTabId: null,
      activePane: 'left',
      ratio: 0.5,
      layout: 'cols-2',
    },
    uncleanShutdown: false,
    dismissCrashBanner: () => {},
    openInternalPage: async () => {},
    toggleReaderMode: async () => {},
    closeTabsToRight: async () => 0,
    ...overrides,
  };
};

const TestShell: React.FC<{
  settings?: BrowserSettings;
  tabsCore?: TabsCoreContextValue;
  overlay?: OverlayContextValue;
  toasts?: ToastItem[];
  children: React.ReactNode;
}> = ({ settings, tabsCore, overlay, toasts = [], children }) => {
  const api = React.useMemo(() => createPreviewFallbackAPI(), []);
  const settingsCore: SettingsCoreContextValue = {
    settings: settings ?? structuredClone(DEFAULT_SETTINGS),
    accentId: 'indigo',
    setAccentId: () => {},
    customAccentHex: '',
    setCustomAccentHex: () => {},
    hydrated: true,
  };
  return (
    <ApiContext.Provider value={api}>
      <SettingsCoreContext.Provider value={settingsCore}>
        <TabsCoreContext.Provider value={tabsCore ?? makeTabsCore()}>
          <BookmarksContext.Provider value={{ bookmarks: [], refreshBookmarks: async () => {} }}>
            <OverlayContext.Provider value={overlay ?? makeOverlay()}>
              <ToastActionsContext.Provider value={{ showToast: () => {}, dismissToast: () => {} }}>
                <ToastListContext.Provider value={{ toasts }}>
                  <I18nProvider>{children}</I18nProvider>
                </ToastListContext.Provider>
              </ToastActionsContext.Provider>
            </OverlayContext.Provider>
          </BookmarksContext.Provider>
        </TabsCoreContext.Provider>
      </SettingsCoreContext.Provider>
    </ApiContext.Provider>
  );
};

describe('10/10 Behavioral Regressions', () => {
  beforeEach(async () => {
    resetLocaleCache();
    await loadLocale('en');
    const floating = document.createElement('div');
    floating.id = 'aether-floating-layer';
    document.body.appendChild(floating);
  });

  afterEach(() => {
    cleanup();
    document.body.innerHTML = '';
    vi.restoreAllMocks();
  });

  it('LockedSpaceGate traps Tab / Shift+Tab focus inside the modal dialog', async () => {
    const lockedWs = makeWorkspace({ id: 'ws-lock', name: 'Private Vault', lockedByBiometric: true });
    const unlockedWs = makeWorkspace({ id: 'ws-open', name: 'General', lockedByBiometric: false });

    const { container } = render(
      <div>
        <button type="button">Outside Before</button>
        <TestShell
          tabsCore={makeTabsCore({
            workspaces: [lockedWs, unlockedWs],
            activeWorkspaceId: lockedWs.id,
            activeWorkspace: lockedWs,
            lockedWorkspaceIds: [lockedWs.id],
          })}
        >
          <LockedSpaceGate />
        </TestShell>
        <button type="button">Outside After</button>
      </div>
    );

    const dialog = screen.getByRole('dialog');
    const focusables = Array.from(dialog.querySelectorAll('button')) as HTMLButtonElement[];
    expect(focusables.length).toBe(2);
    const first = focusables[0]!;
    const last = focusables[1]!;

    // Make buttons visible to useFocusTrap's offsetParent check in happy-dom
    for (const btn of focusables) {
      Object.defineProperty(btn, 'offsetParent', { configurable: true, get: () => container });
    }

    last.focus();
    const tabForward = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true });
    act(() => {
      window.dispatchEvent(tabForward);
    });
    expect(tabForward.defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(first);

    first.focus();
    const tabBack = new KeyboardEvent('keydown', {
      key: 'Tab',
      shiftKey: true,
      bubbles: true,
      cancelable: true,
    });
    act(() => {
      window.dispatchEvent(tabBack);
    });
    expect(tabBack.defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(last);
  });

  it('ToastContainer uses role="alert" + aria-live="assertive" for errors and status/polite for info', () => {
    render(
      <TestShell
        toasts={[
          { id: 1, message: 'Saved bookmark', tone: 'info' },
          { id: 2, message: 'Network failed', tone: 'error' },
        ]}
      >
        <ToastContainer />
      </TestShell>
    );

    const statusRegion = screen.getByRole('status');
    expect(statusRegion.getAttribute('aria-live')).toBe('polite');
    expect(statusRegion.textContent).toContain('Saved bookmark');
    expect(statusRegion.textContent).not.toContain('Network failed');

    const alertRegion = screen.getByRole('alert');
    expect(alertRegion.getAttribute('aria-live')).toBe('assertive');
    expect(alertRegion.textContent).toContain('Network failed');
    expect(alertRegion.textContent).not.toContain('Saved bookmark');
  });

  it('CommandPalette dynamically renders custom shortcutOverrides', async () => {
    const settings: BrowserSettings = {
      ...structuredClone(DEFAULT_SETTINGS),
      shortcutOverrides: {
        'tab.new': 'Ctrl+Alt+N',
        'privacy.shieldPanel': 'Ctrl+Alt+S',
      },
    };

    await act(async () => {
      render(
        <TestShell settings={settings} overlay={makeOverlay({ commandPaletteOpen: true })}>
          <CommandPalette />
        </TestShell>
      );
      await Promise.resolve();
    });

    const floating = document.getElementById('aether-floating-layer')!;
    expect(floating.textContent).toContain('Ctrl+Alt+N');
    expect(floating.textContent).toContain('Ctrl+Alt+S');
  });

  it('NtpSearchBar exposes full combobox ARIA attributes reflecting suggestion visibility', () => {
    const ws = makeWorkspace();
    const wsMap = new Map<string, Workspace>([[ws.id, ws]]);
    const defaultEngine = SEARCH_ENGINES[0]!;
    const commonProps = {
      isPrivateMode: false,
      query: 'rust',
      activeEngine: defaultEngine,
      allSearchEngines: SEARCH_ENGINES,
      engineMenuOpen: false,
      safeSelectedIndex: 0,
      activeWorkspaceId: ws.id,
      workspaceMap: wsMap,
      searchPlaceholder: 'Search the web',
      commandPaletteShortcut: 'Ctrl+K',
      onQueryChange: () => {},
      onSearchFocusedChange: () => {},
      onEngineMenuOpenChange: () => {},
      onSelectEngine: () => {},
      onSelectedIndexChange: () => {},
      onManualSelection: () => {},
      onSubmit: (e: React.FormEvent) => e.preventDefault(),
      onExecuteSuggestion: () => {},
      onOpenCommandPalette: () => {},
      t: (key: string) => TRANSLATIONS.en[key as keyof typeof TRANSLATIONS.en] ?? key,
    };

    const { rerender } = render(
      <TestShell>
        <NtpSearchBar {...commonProps} searchFocused={false} ntpSuggestions={[]} />
      </TestShell>
    );
    const combobox = screen.getByRole('combobox');
    expect(combobox.getAttribute('aria-autocomplete')).toBe('list');
    expect(combobox.getAttribute('aria-expanded')).toBe('false');
    expect(combobox.getAttribute('aria-controls')).toBe('aether-omnibox-listbox');

    rerender(
      <TestShell>
        <NtpSearchBar
          {...commonProps}
          searchFocused
          ntpSuggestions={[
            {
              type: 'search',
              title: 'rust language',
              url: 'https://www.rust-lang.org/',
              subtitle: 'Search',
              score: 100,
            },
          ]}
        />
      </TestShell>
    );
    expect(combobox.getAttribute('aria-expanded')).toBe('true');
    expect(combobox.getAttribute('aria-activedescendant')).toBe('aether-omnibox-opt-0');
  });

  it('getTabDragTransformStyle returns the same referential style object when shift === 0', () => {
    const t1 = makeTab({ id: 't1' });
    const dragState: ActiveTabDragState = {
      tabId: 't1',
      tab: t1,
      clientX: 100,
      clientY: 20,
      deltaX: 18,
      deltaY: 0,
      draggedSize: 120,
      draggedIndex: 0,
      targetIndex: 1,
      isDetaching: false,
      dropTarget: { targetTabId: 't2', placeAfter: true },
    };
    const order = ['t1', 't2', 't3', 't4'];

    const styleT3First = getTabDragTransformStyle(dragState, 't3', false, 'horizontal', order);
    const styleT3Second = getTabDragTransformStyle(dragState, 't3', false, 'horizontal', order);
    const styleT4 = getTabDragTransformStyle(dragState, 't4', false, 'horizontal', order);

    expect(styleT3First).toBeDefined();
    expect(styleT3First).toBe(styleT3Second);
    expect(styleT3First).toBe(styleT4);
    expect(styleT3First?.transform).toBe('translate3d(0px, 0px, 0)');
  });

  it('aiChatUtils enforces AI_CHAT_MAX_MESSAGES = 80 in-memory cap and prunes closed private chats', () => {
    expect(AI_CHAT_MAX_MESSAGES).toBe(80);
    const raw: PanelChatMessage[] = Array.from({ length: 120 }, (_, i) => ({
      role: i % 2 === 0 ? 'user' : 'assistant',
      content: `Message ${i}`,
      timestamp: i,
    }));

    const capped = capMessages(raw);
    expect(capped).toHaveLength(80);
    expect(capped[0]?.content).toBe('Message 40');
    expect(capped[79]?.content).toBe('Message 119');

    const pruned = pruneClosedPrivateChats(
      {
        'private:tab:open-tab': capped.slice(0, 2),
        'private:tab:closed-tab': capped.slice(0, 2),
        'private:ws:open-ws': capped.slice(0, 1),
        'private:ws:closed-ws': capped.slice(0, 1),
      },
      new Set(['open-tab']),
      new Set(['open-ws'])
    );
    expect(Object.keys(pruned).sort()).toEqual(['private:tab:open-tab', 'private:ws:open-ws']);
  });

  it('switching I18nProvider to ar/he/fa sets document.documentElement.dir="rtl" and en restores "ltr"', async () => {
    let switchLang!: (code: LanguageCode) => void;
    const LangHarness: React.FC = () => {
      const { lang, setLang } = useI18n();
      switchLang = setLang;
      return <span data-testid="active-lang">{lang}</span>;
    };

    await act(async () => {
      render(
        <TestShell>
          <LangHarness />
        </TestShell>
      );
      await Promise.resolve();
    });

    for (const rtlLang of ['ar', 'he', 'fa'] as const) {
      await act(async () => {
        switchLang(rtlLang);
        await loadLocale(rtlLang);
      });
      await waitFor(() => {
        expect(document.documentElement.dir).toBe('rtl');
        expect(document.documentElement.lang).toBe(rtlLang);
      });
    }

    await act(async () => {
      switchLang('en');
      await loadLocale('en');
    });
    await waitFor(() => {
      expect(document.documentElement.dir).toBe('ltr');
      expect(document.documentElement.lang).toBe('en');
    });
  });

  it('keeps zero non-locale TS/TSX code files over 1,000 LOC under src/', () => {
    const srcRoot = path.resolve(__dirname, '../src');
    const oversized: string[] = [];
    const walk = (dir: string) => {
      for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) {
          walk(full);
          continue;
        }
        if (!entry.name.endsWith('.ts') && !entry.name.endsWith('.tsx')) continue;
        const rel = path.relative(srcRoot, full).replace(/\\/g, '/');
        if (rel.startsWith('renderer/src/i18n/locales/')) continue;
        const raw = fs.readFileSync(full, 'utf8').replace(/\r?\n$/, '');
        const lines = raw.length === 0 ? 0 : raw.split(/\r?\n/).length;
        if (lines > 1000) {
          oversized.push(`${rel} (${lines} LOC)`);
        }
      }
    };
    walk(srcRoot);
    expect(oversized).toEqual([]);
  });
});
