// @vitest-environment happy-dom
import React from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS, DEFAULT_SHIELD_CONFIG, DEFAULT_WORKSPACES } from '@shared/constants';
import { IPC_INVOKE, type AetherAPI } from '@shared/ipc';
import type { Tab, TranslateStatePayload, TranslateTextResult } from '@shared/types';
import { TranslatePopover } from '../src/renderer/src/components/TranslatePopover';
import { OmniboxActions } from '../src/renderer/src/components/omnibox/OmniboxActions';
import {
  ApiContext,
  AutofillOverlayContext,
  BookmarksContext,
  OverlayCoreContext,
  SettingsCoreContext,
  ShieldStatsContext,
  TabsCoreContext,
  ToastActionsContext,
  TranslateStatesContext,
  DEFAULT_SHIELD_STATS,
} from '../src/renderer/src/store/contexts';
import { I18nProvider, loadLocale, resetLocaleCache, translateCached } from '../src/renderer/src/i18n';
import { createNativeRustAPI, createPreviewFallbackAPI, resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
import {
  clearQuickTranslateDraft,
  filterTranslateLanguages,
  formatTranslateError,
  isTranslatableWebUrl,
  matchForgetfulDomain,
  normalizeTranslateUrlForMatch,
} from '../src/renderer/src/utils/translate';
import { TRANSLATE_TARGET_LANGUAGES } from '../src/renderer/src/i18n/types';

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
    url: 'https://example.org/article',
    title: 'Example Article',
    favicon: '',
    isLoading: false,
    canGoBack: false,
    canGoForward: false,
    isPinned: false,
    isMuted: false,
    isAudible: false,
    isHibernated: false,
    groupId: null,
    workspaceId: 'ws-default',
    memoryKB: 32000,
    cpuPercent: 0.4,
    lastActiveAt: Date.now(),
    isPrivate: false,
    zoomFactor: 1,
    blockedCount: 0,
    ...overrides,
  };
}

interface WrapperProps {
  api?: AetherAPI;
  tab?: Tab;
  forgetfulDomains?: string[];
  translateStates?: Record<string, TranslateStatePayload>;
  activePopover?: 'translate' | 'none';
  setActivePopover?: (p: 'translate' | 'none') => void;
  showToast?: (msg: string, tone?: 'info' | 'success' | 'shield' | 'error') => void;
  children: React.ReactNode;
}

const TestWrapper: React.FC<WrapperProps> = ({
  api,
  tab = makeTab(),
  forgetfulDomains = [],
  translateStates = {},
  activePopover = 'translate',
  setActivePopover = vi.fn(),
  showToast = vi.fn(),
  children,
}) => {
  const client = api ?? createPreviewFallbackAPI();
  const ws = DEFAULT_WORKSPACES[0]!;
  return (
    <ApiContext.Provider value={client}>
      <SettingsCoreContext.Provider
        value={{
          settings: {
            ...DEFAULT_SETTINGS,
            language: 'en',
            shield: {
              ...DEFAULT_SHIELD_CONFIG,
              forgetfulDomains,
            },
          },
          accentId: 'blue',
          setAccentId: vi.fn(),
          customAccentHex: '',
          setCustomAccentHex: vi.fn(),
          hydrated: true,
        }}
      >
        <ToastActionsContext.Provider value={{ showToast, dismissToast: vi.fn() }}>
          <OverlayCoreContext.Provider
            value={{
              sidebarPanel: 'none',
              setSidebarPanel: vi.fn(),
              toggleSidebarPanel: vi.fn(),
              verticalTabsCollapsed: false,
              setVerticalTabsCollapsed: vi.fn(),
              activePopover,
              setActivePopover: setActivePopover as (p: unknown) => void as never,
              focusOmnibox: vi.fn(),
              commandPaletteOpen: false,
              setCommandPaletteOpen: vi.fn(),
              findBarOpen: false,
              setFindBarOpen: vi.fn(),
              clearDataModalOpen: false,
              setClearDataModalOpen: vi.fn(),
              zenMode: false,
              setZenMode: vi.fn(),
              visualSwitcherOpen: false,
              setVisualSwitcherOpen: vi.fn(),
              qrModalOpen: false,
              setQrModalOpen: vi.fn(),
              regionCaptureOpen: false,
              setRegionCaptureOpen: vi.fn(),
              readerContent: null,
              setReaderContent: vi.fn(),
              tabContextMenu: null,
              setTabContextMenu: vi.fn(),
              hasOverlay: activePopover !== 'none',
              closeAllOverlays: vi.fn(),
              registerDismissHandler: () => () => {},
            }}
          >
            <TabsCoreContext.Provider
              value={{
                ready: true,
                tabs: [tab],
                workspaceTabs: [tab],
                activeTabId: tab.id,
                activeTab: tab,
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
                dismissCrashBanner: vi.fn(),
                openInternalPage: vi.fn(async () => {}),
                toggleReaderMode: vi.fn(async () => {}),
                closeTabsToRight: vi.fn(async () => 0),
              }}
            >
              <TranslateStatesContext.Provider value={{ translateStates }}>
                <ShieldStatsContext.Provider
                  value={{ shieldStats: DEFAULT_SHIELD_STATS, recentBlocked: [] }}
                >
                  <AutofillOverlayContext.Provider
                    value={{
                      autofillState: null,
                      setAutofillState: vi.fn(),
                      passwordPrompt: null,
                      setPasswordPrompt: vi.fn(),
                      lastScreenshot: null,
                      setLastScreenshot: vi.fn(),
                    }}
                  >
                    <BookmarksContext.Provider
                      value={{ bookmarks: [], refreshBookmarks: vi.fn(async () => {}) }}
                    >
                      <I18nProvider>{children}</I18nProvider>
                    </BookmarksContext.Provider>
                  </AutofillOverlayContext.Provider>
                </ShieldStatsContext.Provider>
              </TranslateStatesContext.Provider>
            </TabsCoreContext.Provider>
          </OverlayCoreContext.Provider>
        </ToastActionsContext.Provider>
      </SettingsCoreContext.Provider>
    </ApiContext.Provider>
  );
};

describe('translate utilities & language catalog', () => {
  it('includes all 8 Aether UI locales (including he and fa) and supports searching native/English/code', () => {
    const codes = new Set(TRANSLATE_TARGET_LANGUAGES.map((l) => l.code));
    for (const ui of ['tr', 'en', 'de', 'fr', 'es', 'ar', 'he', 'fa']) {
      expect(codes.has(ui), `Missing UI locale ${ui} in TRANSLATE_TARGET_LANGUAGES`).toBe(true);
    }
    expect(filterTranslateLanguages('hebrew').some((l) => l.code === 'he')).toBe(true);
    expect(filterTranslateLanguages('فارسی').some((l) => l.code === 'fa')).toBe(true);
    expect(filterTranslateLanguages('zh-tw').some((l) => l.code === 'zh-TW')).toBe(true);
  });

  it('validates translatable URLs, forgetful domains, and hash-ignored URL matching', () => {
    expect(isTranslatableWebUrl('https://example.com/a')).toBe(true);
    expect(isTranslatableWebUrl('http://localhost:3000')).toBe(true);
    expect(isTranslatableWebUrl('aether://settings')).toBe(false);
    expect(isTranslatableWebUrl('about:blank')).toBe(false);
    expect(isTranslatableWebUrl('data:text/html,hi')).toBe(false);
    expect(isTranslatableWebUrl('view-source:https://example.com')).toBe(false);

    expect(matchForgetfulDomain('https://news.example.org/p', ['example.org'])).toBe('example.org');
    expect(matchForgetfulDomain('https://notexample.org/', ['example.org'])).toBeNull();

    expect(normalizeTranslateUrlForMatch('https://example.com/page#sec1')).toBe(
      normalizeTranslateUrlForMatch('https://example.com/page#sec2')
    );
  });
});

describe('nativeTransport translate metadata preservation', () => {
  it('preserves error codes, metadata, cancel, and setMode without stripping fields', async () => {
    const sent: Array<{ id: string; channel: string; args: unknown[] }> = [];
    const win: { __aetherResolve?: (id: string, ok: boolean, p: unknown) => void } = {};
    const api = createNativeRustAPI(
      {
        postMessage(msg: string) {
          const parsed = JSON.parse(msg) as { id: string; channel: string; args: unknown[] };
          sent.push(parsed);
          queueMicrotask(() => {
            if (parsed.channel === IPC_INVOKE.TAB_TRANSLATE_IN_PLACE) {
              win.__aetherResolve?.(parsed.id, true, {
                ok: false,
                status: 'error',
                errorCode: 'rate-limited',
                error: 'HTTP 429',
                detectedSourceLang: 'de',
                provider: 'chrome-dict',
                count: 3,
                totalCount: 10,
                skippedCount: 2,
              });
            } else if (parsed.channel === IPC_INVOKE.TRANSLATE_TEXT) {
              win.__aetherResolve?.(parsed.id, true, {
                ok: true,
                translatedText: 'Merhaba',
                detectedSourceLang: 'en',
                targetLang: 'tr',
                provider: 'chrome-dict',
                cached: true,
                truncated: false,
              });
            } else if (parsed.channel === IPC_INVOKE.TAB_TRANSLATE_CANCEL) {
              win.__aetherResolve?.(parsed.id, true, { ok: true, cancelled: true });
            } else if (parsed.channel === IPC_INVOKE.TAB_TRANSLATE_SET_MODE) {
              win.__aetherResolve?.(parsed.id, true, {
                ok: true,
                status: 'translated',
                mode: 'bilingual',
              });
            } else {
              win.__aetherResolve?.(parsed.id, true, true);
            }
          });
        },
      },
      win
    );

    const pageRes = await api.tabs.translateInPlace('tab-1', 'tr', {
      mode: 'bilingual',
      sourceLang: 'auto',
      requestId: 'req-1',
    });
    expect(pageRes).toMatchObject({
      ok: false,
      status: 'error',
      errorCode: 'rate-limited',
      error: 'HTTP 429',
      detectedSourceLang: 'de',
      provider: 'chrome-dict',
      count: 3,
      totalCount: 10,
      skippedCount: 2,
    });

    const textRes = await api.tabs.translateText('Hello', 'tr', { sourceLang: 'auto' });
    expect(textRes).toMatchObject({
      ok: true,
      translatedText: 'Merhaba',
      detectedSourceLang: 'en',
      targetLang: 'tr',
      provider: 'chrome-dict',
      cached: true,
      truncated: false,
    });

    expect(await api.tabs.translateCancel?.('tab-1', 'req-1')).toEqual({
      ok: true,
      cancelled: true,
    });
    expect(await api.tabs.translateSetMode?.('tab-1', 'bilingual')).toEqual({
      ok: true,
      status: 'translated',
      mode: 'bilingual',
    });
  });
});

describe('TranslatePopover & OmniboxActions overhaul', () => {
  beforeEach(async () => {
    localStorage.clear();
    clearQuickTranslateDraft();
    resetLocaleCache();
    await loadLocale('en');
    resetAetherAPICache();
  });

  afterEach(() => {
    cleanup();
    localStorage.clear();
    clearQuickTranslateDraft();
    vi.restoreAllMocks();
  });

  it('shows proactive Private Mode and Forgetful Domain banners and blocks external actions', () => {
    const { unmount } = render(
      <TestWrapper tab={makeTab({ isPrivate: true })}>
        <TranslatePopover />
      </TestWrapper>
    );
    expect(screen.getByText(translateCached('en', 'translate.blockedPrivate'))).toBeTruthy();
    const translateBtn = screen.getByRole('button', {
      name: translateCached('en', 'translate.translatePage'),
    }) as HTMLButtonElement;
    expect(translateBtn.disabled).toBe(true);
    unmount();

    render(
      <TestWrapper
        tab={makeTab({ url: 'https://sub.secret.example/doc' })}
        forgetfulDomains={['secret.example']}
      >
        <TranslatePopover />
      </TestWrapper>
    );
    expect(
      screen.getByText(
        translateCached('en', 'translate.blockedForgetfulDomain', { domain: 'secret.example' })
      )
    ).toBeTruthy();
  });

  it('renders live progress with cancel button and switches mode via translateSetMode', async () => {
    const api = createPreviewFallbackAPI();
    const cancelSpy = vi.fn(async () => ({ ok: true, cancelled: true }));
    const setModeSpy = vi.fn(async () => ({ ok: true, status: 'translated' as const, mode: 'bilingual' as const }));
    api.tabs.translateCancel = cancelSpy;
    api.tabs.translateSetMode = setModeSpy;

    const { unmount } = render(
      <TestWrapper
        api={api}
        translateStates={{
          'tab-1': {
            tabId: 'tab-1',
            translated: false,
            targetLang: 'tr',
            detectedSourceLang: 'en',
            status: 'translating',
            count: 15,
            totalCount: 30,
            requestId: 'req-live',
          },
        }}
      >
        <TranslatePopover />
      </TestWrapper>
    );

    expect(
      screen.getByText(translateCached('en', 'translate.progress', { count: 15, total: 30 }))
    ).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'translate.cancel') }));
    await waitFor(() => expect(cancelSpy).toHaveBeenCalledWith('tab-1', 'req-live'));
    unmount();

    render(
      <TestWrapper
        api={api}
        translateStates={{
          'tab-1': {
            tabId: 'tab-1',
            translated: true,
            targetLang: 'tr',
            detectedSourceLang: 'en',
            status: 'translated',
            mode: 'replace',
            count: 42,
            provider: 'chrome-dict',
          },
        }}
      >
        <TranslatePopover />
      </TestWrapper>
    );

    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'translate.modeBilingual') })
    );
    await waitFor(() => expect(setModeSpy).toHaveBeenCalledWith('tab-1', 'bilingual'));
  });

  it('displays localized error message on translate failure instead of swallowing error', async () => {
    const api = createPreviewFallbackAPI();
    api.tabs.translateInPlace = vi.fn(async () => ({
      ok: false,
      status: 'error' as const,
      errorCode: 'rate-limited' as const,
      error: '429 Too Many Requests',
    }));
    const showToast = vi.fn();

    render(
      <TestWrapper api={api} showToast={showToast}>
        <TranslatePopover />
      </TestWrapper>
    );

    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'translate.translatePage') })
    );

    await waitFor(() => {
      expect(screen.getByText(translateCached('en', 'translate.errRateLimited'))).toBeTruthy();
    });
    expect(showToast).toHaveBeenCalledWith(
      translateCached('en', 'translate.errRateLimited'),
      'error'
    );
    expect(
      formatTranslateError('timeout', undefined, (k, v) => translateCached('en', k, v))
    ).toBe(translateCached('en', 'translate.errTimeout'));
  });

  it('supports quick-translate Ctrl+Enter, stale response guard, RTL dir, and swap', async () => {
    const resolvers: Array<(v: TranslateTextResult) => void> = [];
    const api = createPreviewFallbackAPI();
    api.tabs.translateText = vi.fn(
      () =>
        new Promise<TranslateTextResult>((resolve) => {
          resolvers.push(resolve);
        })
    );

    render(
      <TestWrapper api={api}>
        <TranslatePopover />
      </TestWrapper>
    );

    const dstTrigger = document.getElementById('aether-quick-dst-lang')!;
    fireEvent.click(dstTrigger);
    const dstSearch = screen.getByLabelText(translateCached('en', 'translate.searchLanguage'));
    fireEvent.change(dstSearch, { target: { value: 'arabic' } });
    fireEvent.click(await screen.findByRole('option', { name: /العربية/ }));

    const textarea = screen.getByPlaceholderText(translateCached('en', 'translate.quickPlaceholder'));
    fireEvent.change(textarea, { target: { value: 'first query' } });
    fireEvent.keyDown(textarea, { key: 'Enter', ctrlKey: true });

    await waitFor(() => expect(resolvers.length).toBe(1));

    // Fire a newer request by clicking Translate after clearing busy via second picker flow?
    // Clear cancels first request so late resolution must be ignored.
    const clearButtons = screen.getAllByRole('button', { name: translateCached('en', 'common.clear') });
    fireEvent.click(clearButtons[0]!);
    fireEvent.change(textarea, { target: { value: 'second query' } });
    fireEvent.keyDown(textarea, { key: 'Enter', ctrlKey: true });

    await waitFor(() => expect(resolvers.length).toBe(2));

    await act(async () => {
      resolvers[1]!({ ok: true, translatedText: 'مرحبا', detectedSourceLang: 'en' });
    });
    const arabicResult = await screen.findByText('مرحبا');
    expect(arabicResult.getAttribute('dir')).toBe('rtl');

    await act(async () => {
      resolvers[0]!({ ok: true, translatedText: 'STALE_RESULT', detectedSourceLang: 'en' });
    });
    expect(screen.queryByText('STALE_RESULT')).toBeNull();
    expect(screen.getByText('مرحبا')).toBeTruthy();

    // Swap puts translated result into input and flips source <-> target.
    const swapButtons = screen.getAllByRole('button', {
      name: translateCached('en', 'translate.swapLanguages'),
    });
    fireEvent.click(swapButtons[1]!);
    expect((textarea as HTMLTextAreaElement).value).toBe('مرحبا');
  });

  it('keeps OmniboxActions translate button hidden when idle and shows live lang badge/spinner when active', () => {
    const tab = makeTab();
    const { rerender } = render(
      <TestWrapper activePopover="none">
        <OmniboxActions
          activeTab={tab}
          isWebPage
          isBookmarked={false}
          isTranslated={false}
          translateState={null}
          hasActiveBoost={false}
          bookmarkPopoverOpen={false}
          onOpenBookmarkPopover={vi.fn()}
          onToggleReaderMode={vi.fn()}
        />
      </TestWrapper>
    );
    expect(
      document.querySelector('[data-popover-trigger="translate"]')
    ).toBeNull();

    rerender(
      <TestWrapper activePopover="none">
        <OmniboxActions
          activeTab={tab}
          isWebPage
          isBookmarked={false}
          isTranslated
          translateState={{
            tabId: 'tab-1',
            translated: true,
            targetLang: 'tr',
            status: 'translated',
          }}
          hasActiveBoost={false}
          bookmarkPopoverOpen={false}
          onOpenBookmarkPopover={vi.fn()}
          onToggleReaderMode={vi.fn()}
        />
      </TestWrapper>
    );
    const badge = document.querySelector('[data-popover-trigger="translate"]');
    expect(badge).toBeTruthy();
    expect(badge?.textContent).toContain('TR');
  });

  it('filters searchable language picker including Hebrew/Persian and never persists recent langs in Private Mode', async () => {
    const api = createPreviewFallbackAPI();
    api.tabs.translateText = vi.fn(async () => ({ ok: true, translatedText: 'שלום', detectedSourceLang: 'en' }));

    const { unmount } = render(
      <TestWrapper api={api} tab={makeTab()}>
        <TranslatePopover />
      </TestWrapper>
    );

    const targetTrigger = document.getElementById('aether-translate-lang')!;
    fireEvent.click(targetTrigger);
    const searchInput = screen.getByLabelText(translateCached('en', 'translate.searchLanguage'));
    fireEvent.change(searchInput, { target: { value: 'hebrew' } });
    const hebrewOpt = await screen.findByRole('option', { name: /עברית/ });
    fireEvent.click(hebrewOpt);
    expect(localStorage.getItem('aether.translate.recentLangs')).toContain('he');
    unmount();

    localStorage.clear();
    render(
      <TestWrapper api={api} tab={makeTab({ isPrivate: true })}>
        <TranslatePopover />
      </TestWrapper>
    );
    const privTrigger = document.getElementById('aether-translate-lang')!;
    fireEvent.click(privTrigger);
    const privSearch = screen.getByLabelText(translateCached('en', 'translate.searchLanguage'));
    fireEvent.change(privSearch, { target: { value: 'persian' } });
    const persianOpt = await screen.findByRole('option', { name: /فارسی/ });
    fireEvent.click(persianOpt);
    expect(localStorage.getItem('aether.translate.recentLangs')).toBeNull();
  });
});
