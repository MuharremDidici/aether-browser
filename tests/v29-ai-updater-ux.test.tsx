// @vitest-environment happy-dom
import React from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import type { AppUpdateState, BrowserSettings, Tab } from '@shared/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import {
  ApiContext,
  AppUpdateContext,
  SettingsCoreContext,
  TabsCoreContext,
  ToastActionsContext,
} from '../src/renderer/src/store/contexts';
import { AiAssistantPanel } from '../src/renderer/src/components/panels/AiAssistantPanel';
import { SafeMarkdownPreview } from '../src/renderer/src/components/panels/SafeMarkdownPreview';
import { UpdateBanner } from '../src/renderer/src/components/UpdateBanner';
import { UpdaterAboutSection } from '../src/renderer/src/components/settings/StartupUpdaterSection';

const AI_CHAT_STORAGE_KEY = 'aether:ai-chat-history:v1';
const LEGACY_AI_CHAT_STORAGE_KEY = 'aether.ai.chatHistory';
const GITHUB_RELEASES_LATEST_URL = 'https://github.com/MuharremDidici/aether-browser/releases/latest';

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
    title: 'Example Page',
    url: 'https://example.com',
    favicon: '',
    isLoading: false,
    isPinned: false,
    isMuted: false,
    isAudible: false,
    isPrivate: false,
    isHibernated: false,
    canGoBack: false,
    canGoForward: false,
    groupId: null,
    zoomFactor: 1,
    memoryKB: 32_000,
    cpuPercent: 0.2,
    lastActiveAt: Date.now(),
    workspaceId: DEFAULT_WORKSPACES[0]!.id,
    ...overrides,
  };
}

function makeAppUpdateState(overrides: Partial<AppUpdateState> = {}): AppUpdateState {
  return {
    status: 'idle',
    currentVersion: '2.8.0',
    latestVersion: null,
    releaseName: null,
    releaseNotes: null,
    releaseUrl: null,
    publishedAt: null,
    assetName: null,
    downloadUrl: null,
    sha256Url: null,
    assetSize: null,
    downloadedBytes: 0,
    totalBytes: 0,
    percent: 0,
    sha256Verified: false,
    stagedPath: null,
    checkedAt: null,
    error: null,
    ...overrides,
  };
}

function TestProviders({
  children,
  api,
  tabs,
  activeTabId,
  settings,
  openInternalPage = vi.fn(async () => {}),
  showToast = vi.fn(),
  updateState,
  checkForUpdates = vi.fn(async () => makeAppUpdateState()),
}: {
  children: React.ReactNode;
  api: AetherAPI;
  tabs?: Tab[];
  activeTabId?: string | null;
  settings?: Partial<BrowserSettings>;
  openInternalPage?: (page: string) => Promise<void>;
  showToast?: NonNullable<React.ContextType<typeof ToastActionsContext>>['showToast'];
  updateState?: Partial<AppUpdateState>;
  checkForUpdates?: () => Promise<AppUpdateState>;
}) {
  const effectiveTabs = tabs ?? [makeTab()];
  const effectiveActiveId =
    activeTabId !== undefined ? activeTabId : (effectiveTabs[0]?.id ?? null);
  const activeTab = effectiveTabs.find((t) => t.id === effectiveActiveId) ?? null;
  const activeWorkspace =
    DEFAULT_WORKSPACES.find((w) => w.id === activeTab?.workspaceId) ?? DEFAULT_WORKSPACES[0]!;
  const effectiveSettings: BrowserSettings = {
    ...DEFAULT_SETTINGS,
    personaPreset: 'ai-studio',
    aiPosture: 'assist',
    language: 'en',
    ...settings,
  };

  return (
    <ApiContext.Provider value={api}>
      <SettingsCoreContext.Provider
        value={{
          settings: effectiveSettings,
          accentId: 'indigo',
          setAccentId: vi.fn(),
          customAccentHex: '#6366f1',
          setCustomAccentHex: vi.fn(),
          hydrated: true,
        }}
      >
        <ToastActionsContext.Provider value={{ showToast, dismissToast: vi.fn() }}>
          <AppUpdateContext.Provider
            value={{
              updateState: makeAppUpdateState(updateState),
              bannerDismissed: false,
              dismissBanner: vi.fn(),
              checkForUpdates,
              downloadUpdate: vi.fn(async () => makeAppUpdateState()),
              installAndRestart: vi.fn(async () => true),
            }}
          >
            <TabsCoreContext.Provider
              value={{
                ready: true,
                tabs: effectiveTabs,
                workspaceTabs: effectiveTabs,
                activeTabId: effectiveActiveId,
                activeTab,
                tabGroups: [],
                workspaces: DEFAULT_WORKSPACES,
                activeWorkspaceId: activeWorkspace.id,
                activeWorkspace,
                splitView: {
                  enabled: false,
                  leftTabId: null,
                  rightTabId: null,
                  activePane: 'left',
                  ratio: 0.5,
                },
                uncleanShutdown: false,
                dismissCrashBanner: vi.fn(),
                openInternalPage,
                toggleReaderMode: vi.fn(async () => {}),
                closeTabsToRight: vi.fn(async () => 0),
              }}
            >
              <I18nProvider>{children}</I18nProvider>
            </TabsCoreContext.Provider>
          </AppUpdateContext.Provider>
        </ToastActionsContext.Provider>
      </SettingsCoreContext.Provider>
    </ApiContext.Provider>
  );
}

describe('v2.9 AI Assistant & Updater UX', () => {
  beforeEach(async () => {
    resetLocaleCache();
    await loadLocale('en');
    localStorage.clear();
    sessionStorage.clear();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    cleanup();
  });

  it('migrates legacy sessionStorage once, persists normal chat in localStorage capped at 80 messages, and clears both keys on Clear Chat', async () => {
    sessionStorage.setItem(
      LEGACY_AI_CHAT_STORAGE_KEY,
      JSON.stringify([
        { role: 'user', content: 'Migrated prompt', timestamp: 1700000000000 },
        { role: 'assistant', content: 'Migrated answer', timestamp: 1700000001000 },
      ])
    );

    const api = createPreviewFallbackAPI();
    const { unmount } = render(
      <TestProviders api={api}>
        <AiAssistantPanel />
      </TestProviders>
    );

    expect(screen.getByText('Migrated prompt')).toBeTruthy();
    expect(screen.getByText('Migrated answer')).toBeTruthy();
    expect(screen.getByTestId('ai-persistence-indicator').textContent).toContain(
      'History saved locally'
    );
    expect(sessionStorage.getItem(LEGACY_AI_CHAT_STORAGE_KEY)).toBeNull();
    const migratedLocal = JSON.parse(localStorage.getItem(AI_CHAT_STORAGE_KEY) || '[]');
    expect(migratedLocal).toHaveLength(2);
    unmount();

    // Seed 95 messages and verify 80-message cap on load and subsequent save
    const seeded95 = Array.from({ length: 95 }, (_, idx) => ({
      role: idx % 2 === 0 ? 'user' : 'assistant',
      content: `msg-${idx}`,
      timestamp: 1700000000000 + idx,
    }));
    localStorage.setItem(AI_CHAT_STORAGE_KEY, JSON.stringify(seeded95));
    vi.spyOn(api.ai, 'chat').mockResolvedValue({ ok: true, message: 'Reply 95' });
    (api.ai as { chatStream?: unknown }).chatStream = undefined;

    render(
      <TestProviders api={api}>
        <AiAssistantPanel />
      </TestProviders>
    );

    expect(screen.queryByText('msg-0')).toBeNull();
    expect(screen.queryByText('msg-14')).toBeNull();
    expect(screen.getByText('msg-15')).toBeTruthy();
    expect(screen.getByText('msg-94')).toBeTruthy();

    const textarea = screen.getByLabelText(
      'Ask anything or analyze the current page...'
    ) as HTMLTextAreaElement;
    fireEvent.change(textarea, { target: { value: 'Prompt 95' } });
    fireEvent.submit(textarea.closest('form')!);

    await waitFor(() => {
      expect(screen.getByText('Reply 95')).toBeTruthy();
      const storedAfterSend = JSON.parse(
        localStorage.getItem(AI_CHAT_STORAGE_KEY) || '[]'
      ) as Array<{ content: string }>;
      expect(storedAfterSend).toHaveLength(80);
      expect(storedAfterSend[0]?.content).toBe('msg-17');
      expect(storedAfterSend[79]?.content).toBe('Reply 95');
    });

    // Re-seed legacy key too and confirm Clear Chat removes both keys
    sessionStorage.setItem(LEGACY_AI_CHAT_STORAGE_KEY, '[{"role":"user","content":"old"}]');
    fireEvent.click(screen.getByRole('button', { name: 'Clear Chat' }));
    fireEvent.click(screen.getAllByRole('button', { name: 'Clear Chat' })[0]!);

    expect(localStorage.getItem(AI_CHAT_STORAGE_KEY)).toBeNull();
    expect(sessionStorage.getItem(LEGACY_AI_CHAT_STORAGE_KEY)).toBeNull();
  });

  it('keeps Private mode messages strictly in React state and never reads or writes localStorage/sessionStorage', async () => {
    const existingNormal = JSON.stringify([
      { role: 'user', content: 'Normal secret-free question', timestamp: 1700000000000 },
    ]);
    localStorage.setItem(AI_CHAT_STORAGE_KEY, existingNormal);
    sessionStorage.setItem(LEGACY_AI_CHAT_STORAGE_KEY, existingNormal);

    const getLocalSpy = vi.spyOn(Storage.prototype, 'getItem');
    const setLocalSpy = vi.spyOn(Storage.prototype, 'setItem');
    const removeLocalSpy = vi.spyOn(Storage.prototype, 'removeItem');

    const api = createPreviewFallbackAPI();
    (api.ai as { chatStream?: unknown }).chatStream = undefined;
    vi.spyOn(api.ai, 'chat').mockResolvedValue({ ok: true, message: 'Private memory reply' });

    const privateTab = makeTab({ id: 'tab-priv', isPrivate: true, url: 'https://private.example' });
    render(
      <TestProviders api={api} tabs={[privateTab]} activeTabId="tab-priv">
        <AiAssistantPanel />
      </TestProviders>
    );

    expect(screen.getByTestId('ai-persistence-indicator').textContent).toContain(
      'Private mode — not saved'
    );
    expect(screen.queryByText('Normal secret-free question')).toBeNull();

    const textarea = screen.getByLabelText(
      'Ask anything or analyze the current page...'
    ) as HTMLTextAreaElement;
    fireEvent.change(textarea, { target: { value: 'Private prompt' } });
    fireEvent.submit(textarea.closest('form')!);

    await waitFor(() => expect(screen.getByText('Private memory reply')).toBeTruthy());

    // Confirm Clear Chat in private mode does not touch storage
    fireEvent.click(screen.getByRole('button', { name: 'Clear Chat' }));
    fireEvent.click(screen.getAllByRole('button', { name: 'Clear Chat' })[0]!);

    expect(screen.queryByText('Private memory reply')).toBeNull();
    expect(getLocalSpy).not.toHaveBeenCalledWith(AI_CHAT_STORAGE_KEY);
    expect(getLocalSpy).not.toHaveBeenCalledWith(LEGACY_AI_CHAT_STORAGE_KEY);
    expect(setLocalSpy).not.toHaveBeenCalledWith(AI_CHAT_STORAGE_KEY, expect.anything());
    expect(setLocalSpy).not.toHaveBeenCalledWith(LEGACY_AI_CHAT_STORAGE_KEY, expect.anything());
    expect(removeLocalSpy).not.toHaveBeenCalledWith(AI_CHAT_STORAGE_KEY);
    expect(removeLocalSpy).not.toHaveBeenCalledWith(LEGACY_AI_CHAT_STORAGE_KEY);
    expect(localStorage.getItem(AI_CHAT_STORAGE_KEY)).toBe(existingNormal);
  });

  it('opens inline model/provider switcher, fetches Ollama models, and updates settings via api.settings.update', async () => {
    const api = createPreviewFallbackAPI();
    const listModelsSpy = vi
      .spyOn(api.ai, 'listModels')
      .mockResolvedValue({ ok: true, models: ['llama3.2', 'qwen2.5:7b'] });
    const updateSettingsSpy = vi
      .spyOn(api.settings, 'update')
      .mockResolvedValue({ ...DEFAULT_SETTINGS, aiModel: 'qwen2.5:7b' });
    const openInternalPage = vi.fn(async () => {});

    render(
      <TestProviders
        api={api}
        settings={{ aiProvider: 'ollama', aiModel: 'llama3.2' }}
        openInternalPage={openInternalPage}
      >
        <AiAssistantPanel />
      </TestProviders>
    );

    const trigger = screen.getByRole('button', { name: /Switch model/i });
    fireEvent.click(trigger);

    await waitFor(() => {
      expect(listModelsSpy).toHaveBeenCalledTimes(1);
      expect(screen.getByRole('menuitemradio', { name: 'qwen2.5:7b' })).toBeTruthy();
    });

    fireEvent.click(screen.getByRole('button', { name: 'Refresh models' }));
    await waitFor(() => expect(listModelsSpy).toHaveBeenCalledTimes(2));

    fireEvent.click(screen.getByRole('menuitemradio', { name: 'qwen2.5:7b' }));
    await waitFor(() =>
      expect(updateSettingsSpy).toHaveBeenCalledWith({
        aiProvider: 'ollama',
        aiModel: 'qwen2.5:7b',
      })
    );

    // Re-open and switch provider to OpenAI
    await act(async () => {
      fireEvent.click(trigger);
      await Promise.resolve();
    });
    await act(async () => {
      fireEvent.click(screen.getByRole('menuitemradio', { name: 'OpenAI-Compatible API' }));
      await Promise.resolve();
    });
    await waitFor(() =>
      expect(updateSettingsSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          aiProvider: 'openai',
        })
      )
    );

    // Re-open and click Settings link
    await act(async () => {
      fireEvent.click(trigger);
      await Promise.resolve();
    });
    await act(async () => {
      fireEvent.click(screen.getByRole('menuitem', { name: 'Settings' }));
      await Promise.resolve();
    });
    expect(openInternalPage).toHaveBeenCalledWith('settings?section=ai');
  });

  it('renders GFM pipe tables with inline formatting and strips unsafe XSS/URL payloads', () => {
    const onOpenLink = vi.fn();
    const markdown = [
      'Intro paragraph',
      '| Feature | Status | Link |',
      '| :--- | :---: | ---: |',
      '| **Tables** | `ready` | [Docs](https://docs.example.com/guide) |',
      '| Escaped \\| Pipe | <script>alert(1)</script> | [Evil](javascript:alert(1)) |',
    ].join('\n');

    const { container } = render(
      <SafeMarkdownPreview content={markdown} onOpenLink={onOpenLink} />
    );

    expect(container.querySelector('p')?.textContent).toBe('Intro paragraph');
    const table = container.querySelector('table');
    expect(table).toBeTruthy();
    expect(table?.querySelectorAll('thead th')).toHaveLength(3);
    expect(table?.querySelectorAll('tbody tr')).toHaveLength(2);
    expect(table?.querySelector('strong')?.textContent).toBe('Tables');
    expect(table?.querySelector('code')?.textContent).toBe('ready');

    const links = table?.querySelectorAll('a') ?? [];
    expect(links).toHaveLength(1);
    expect(links[0]?.getAttribute('href')).toBe('https://docs.example.com/guide');
    fireEvent.click(links[0]!);
    expect(onOpenLink).toHaveBeenCalledWith('https://docs.example.com/guide');

    expect(container.querySelector('script')).toBeNull();
    expect(table?.textContent).toContain('<script>alert(1)</script>');
    expect(table?.textContent).toContain('Escaped | Pipe');
  });

  it('renders Retry and Open GitHub Releases recovery CTAs in UpdateBanner and UpdaterAboutSection on error', async () => {
    const api = createPreviewFallbackAPI();
    const createTabSpy = vi.spyOn(api.tabs, 'create').mockResolvedValue(makeTab());
    const checkForUpdates = vi.fn(async () => makeAppUpdateState({ status: 'checking' }));

    const { unmount } = render(
      <TestProviders
        api={api}
        updateState={{ status: 'error', error: 'Checksum verification failed' }}
        checkForUpdates={checkForUpdates}
      >
        <UpdateBanner />
      </TestProviders>
    );

    expect(screen.getByText('Checksum verification failed')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'Try Again' }));
    await waitFor(() => expect(checkForUpdates).toHaveBeenCalledTimes(1));

    fireEvent.click(screen.getByRole('button', { name: 'Open GitHub Releases' }));
    expect(createTabSpy).toHaveBeenCalledWith({
      url: GITHUB_RELEASES_LATEST_URL,
      activate: true,
    });
    unmount();

    vi.spyOn(api.app, 'getInstallStatus').mockResolvedValue({
      installed: false,
      installPath: '',
      isRunningInstalled: false,
      hasStartMenuShortcut: false,
      hasDesktopShortcut: false,
      isRegisteredBrowser: false,
    });

    render(
      <TestProviders
        api={api}
        updateState={{ status: 'idle', error: 'Network error while checking' }}
        checkForUpdates={checkForUpdates}
      >
        <UpdaterAboutSection />
      </TestProviders>
    );

    await waitFor(() =>
      expect(screen.getByText('Network error while checking')).toBeTruthy()
    );
    const recoveryCard = screen.getByText('Network error while checking').parentElement!;
    fireEvent.click(within(recoveryCard).getByRole('button', { name: 'Try Again' }));
    await waitFor(() => expect(checkForUpdates).toHaveBeenCalledTimes(2));

    fireEvent.click(
      within(recoveryCard).getByRole('button', { name: 'Open GitHub Releases' })
    );
    expect(createTabSpy).toHaveBeenNthCalledWith(2, {
      url: GITHUB_RELEASES_LATEST_URL,
      activate: true,
    });
  });
});
