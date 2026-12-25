// @vitest-environment happy-dom
import React from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '../src/shared/ipc';
import {
  DEFAULT_SETTINGS,
  DEFAULT_WORKSPACES,
  PERSONA_PRESETS,
} from '../src/shared/constants';
import type {
  AetherModManifest,
  BrowserSettings,
  InstalledExtension,
  MemoryFact,
  PersonaPreset,
  SiteBoostConfig,
  Tab,
} from '../src/shared/types';
import {
  ApiContext,
  BookmarksContext,
  BoostsContext,
  ExtensionsContext,
  OverlayContext,
  SettingsCoreContext,
  TabsCoreContext,
  ToastActionsContext,
  type ExtensionsContextValue,
  type OverlayContextValue,
  type TabsCoreContextValue,
} from '../src/renderer/src/store/useBrowserStore';
import { resolveFeatureCapabilities } from '../src/renderer/src/store/CapabilityGate';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import { resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
import { OnboardingModal } from '../src/renderer/src/components/OnboardingModal';
import { BoostPopover } from '../src/renderer/src/components/BoostPopover';
import { AiAssistantPanel } from '../src/renderer/src/components/panels/AiAssistantPanel';
import { MediaHubPopover } from '../src/renderer/src/components/popovers/MediaHubPopover';
import { MouseGestureOverlay } from '../src/renderer/src/components/shell/MouseGestureOverlay';
import { ExtensionsPage } from '../src/renderer/src/components/pages/ExtensionsPage';
import { ThemeAppearanceSection } from '../src/renderer/src/components/settings/ThemeAppearanceSection';
import { SyncSection } from '../src/renderer/src/components/settings/SyncSection';
import { ShortcutsSection } from '../src/renderer/src/components/settings/ShortcutsSection';
import {
  AiAssistantSection,
  BrowserImporterSection,
} from '../src/renderer/src/components/settings/AiImportSection';

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
    url: 'https://example.com/docs',
    title: 'Example Docs',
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
    memoryKB: 32768,
    cpuPercent: 0.3,
    lastActiveAt: Date.now(),
    isPrivate: false,
    zoomFactor: 1,
    ...overrides,
  };
}

function makeOverlayValue(overrides: Partial<OverlayContextValue> = {}): OverlayContextValue {
  return {
    sidebarPanel: 'none',
    setSidebarPanel: vi.fn(),
    toggleSidebarPanel: vi.fn(),
    verticalTabsCollapsed: false,
    setVerticalTabsCollapsed: vi.fn(),
    activePopover: 'none',
    setActivePopover: vi.fn(),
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
    lastScreenshot: null,
    setLastScreenshot: vi.fn(),
    readerContent: null,
    setReaderContent: vi.fn(),
    tabContextMenu: null,
    setTabContextMenu: vi.fn(),
    hasOverlay: false,
    passwordPrompt: null,
    setPasswordPrompt: vi.fn(),
    autofillState: null,
    setAutofillState: vi.fn(),
    closeAllOverlays: vi.fn(),
    registerDismissHandler: () => () => {},
    cutoutCacheVersion: 0,
    invalidateCutouts: vi.fn(),
    ...overrides,
  };
}

function makeTabsCoreValue(tabs: Tab[]): TabsCoreContextValue {
  const ws = DEFAULT_WORKSPACES[0]!;
  return {
    ready: true,
    tabs,
    workspaceTabs: tabs,
    activeTabId: tabs[0]?.id ?? null,
    activeTab: tabs[0] ?? null,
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
  };
}

function TestProviders({
  children,
  api = createPreviewFallbackAPI(),
  settings = {},
  applyPersonaPreset,
  tabs = [makeTab()],
  boosts = {},
  updateSiteBoost = vi.fn(async () => {}),
  resetSiteBoost = vi.fn(async () => {}),
  overlay = {},
  extensionsCtx,
}: {
  children: React.ReactNode;
  api?: AetherAPI;
  settings?: Partial<BrowserSettings>;
  applyPersonaPreset?: (preset: PersonaPreset) => Promise<void>;
  tabs?: Tab[];
  boosts?: Record<string, SiteBoostConfig>;
  updateSiteBoost?: (origin: string, config: SiteBoostConfig, tabId?: string | null) => Promise<void>;
  resetSiteBoost?: (origin: string, tabId?: string | null) => Promise<void>;
  overlay?: Partial<OverlayContextValue>;
  extensionsCtx?: Partial<ExtensionsContextValue>;
}) {
  const mergedSettings: BrowserSettings = {
    ...DEFAULT_SETTINGS,
    language: 'en',
    ...settings,
  };
  const extValue: ExtensionsContextValue = {
    extensions: [],
    extensionsLoading: false,
    refreshExtensions: vi.fn(async () => []),
    installUnpackedExtension: vi.fn(async () => null),
    installArchiveExtension: vi.fn(async () => null),
    toggleExtension: vi.fn(async () => true),
    removeExtension: vi.fn(async () => true),
    ...extensionsCtx,
  };

  return (
    <ApiContext.Provider value={api}>
      <SettingsCoreContext.Provider
        value={{
          settings: mergedSettings,
          accentId: mergedSettings.accentId,
          setAccentId: vi.fn(),
          customAccentHex: mergedSettings.customAccentHex,
          setCustomAccentHex: vi.fn(),
          hydrated: true,
          applyPersonaPreset,
        }}
      >
        <BoostsContext.Provider value={{ boosts, updateSiteBoost, resetSiteBoost }}>
          <BookmarksContext.Provider value={{ bookmarks: [], refreshBookmarks: vi.fn(async () => {}) }}>
            <ToastActionsContext.Provider value={{ showToast: vi.fn(), dismissToast: vi.fn() }}>
              <TabsCoreContext.Provider value={makeTabsCoreValue(tabs)}>
                <OverlayContext.Provider value={makeOverlayValue(overlay)}>
                  <ExtensionsContext.Provider value={extValue}>
                    <I18nProvider>{children}</I18nProvider>
                  </ExtensionsContext.Provider>
                </OverlayContext.Provider>
              </TabsCoreContext.Provider>
            </ToastActionsContext.Provider>
          </BookmarksContext.Provider>
        </BoostsContext.Provider>
      </SettingsCoreContext.Provider>
    </ApiContext.Provider>
  );
}

describe('v4 Panels, Onboarding Personas, Boosts v2, Sync v2 & Studio Settings', () => {
  beforeEach(async () => {
    resetLocaleCache();
    resetAetherAPICache();
    localStorage.clear();
    sessionStorage.clear();
    await loadLocale('en');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('1. OnboardingModal renders all 5 Adaptive Persona Preset cards on Step 1 and calls applyPersonaPreset', async () => {
    const applyPersonaPreset = vi.fn(async () => {});
    const onClose = vi.fn();

    render(
      <TestProviders applyPersonaPreset={applyPersonaPreset}>
        <OnboardingModal isOpen onClose={onClose} />
      </TestProviders>
    );

    expect(screen.getByText('Step 1 of 3')).toBeTruthy();
    for (const preset of PERSONA_PRESETS) {
      expect(screen.getByText(translateCached('en', preset.labelKey))).toBeTruthy();
    }

    const spatialCard = screen.getByRole('button', {
      name: new RegExp(translateCached('en', 'persona.spatial')),
    });
    await act(async () => {
      fireEvent.click(spatialCard);
    });
    expect(applyPersonaPreset).toHaveBeenCalledWith('spatial');

    const aiStudioCard = screen.getByRole('button', {
      name: new RegExp(translateCached('en', 'persona.aiStudio')),
    });
    await act(async () => {
      fireEvent.click(aiStudioCard);
    });
    expect(applyPersonaPreset).toHaveBeenCalledWith('ai-studio');

    // Step navigation still advances cleanly to Step 2 and Step 3
    await act(async () => {
      fireEvent.click(screen.getByText(translateCached('en', 'onboarding.next')));
    });
    await waitFor(() => expect(screen.getByText('Step 2 of 3')).toBeTruthy());
    await act(async () => {
      fireEvent.click(screen.getByText(translateCached('en', 'onboarding.next')));
    });
    await waitFor(() => expect(screen.getByText('Step 3 of 3')).toBeTruthy());
  });

  it('2. AiAssistantPanel strictly returns null (zero DOM nodes) in Pure mode and surfaces v4 Pilot tools when enabled', async () => {
    const pureRender = render(
      <TestProviders settings={{ personaPreset: 'minimal', aiPosture: 'pure' }}>
        <AiAssistantPanel />
      </TestProviders>
    );
    expect(pureRender.container.innerHTML).toBe('');
    pureRender.unmount();

    const api = createPreviewFallbackAPI();
    const memories: MemoryFact[] = [
      {
        id: 'mem-1',
        key: 'framework',
        value: 'React 19 + Rust',
        tags: ['stack'],
        userVerified: true,
        createdAtUnix: 1700000000,
        updatedAtUnix: 1700000000,
      },
    ];
    const tidySpy = vi.spyOn(api.pilot!, 'tidyTabs').mockResolvedValue({
      ok: true,
      groups: [{ name: 'Docs', color: 'indigo', tabIds: ['tab-1', 'tab-2'] }],
    });
    const memListSpy = vi.spyOn(api.pilot!, 'memoryList').mockResolvedValue(memories);
    const memDelSpy = vi.spyOn(api.pilot!, 'memoryDelete').mockResolvedValue(true);
    const postureSpy = vi.spyOn(api.pilot!, 'setPosture');

    render(
      <TestProviders
        api={api}
        settings={{ personaPreset: 'ai-studio', aiPosture: 'assist', aiProvider: 'ollama' }}
        tabs={[
          makeTab({ id: 'tab-1', url: 'https://aether.dev/docs', title: 'Docs 1' }),
          makeTab({ id: 'tab-2', url: 'https://aether.dev/api', title: 'Docs 2' }),
        ]}
      >
        <AiAssistantPanel />
      </TestProviders>
    );

    // Assist / Pilot posture toggle
    const pilotBtn = screen.getByRole('button', { name: 'Pilot' });
    await act(async () => {
      fireEvent.click(pilotBtn);
    });
    expect(postureSpy).toHaveBeenCalledWith('pilot');

    // 1-click Tidy Tabs
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'pilot.tidyTabs') }));
    });
    expect(tidySpy).toHaveBeenCalled();

    // Aether Work comparison trigger present
    expect(screen.getByRole('button', { name: 'Aether Work' })).toBeTruthy();

    // Local memory list & delete (two-step inline confirmation)
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'pilot.memoryTitle') }));
    });
    expect(memListSpy).toHaveBeenCalled();
    expect(await screen.findByText('React 19 + Rust')).toBeTruthy();
    await act(async () => {
      fireEvent.click(
        screen.getByRole('button', { name: `${translateCached('en', 'pilot.memoryDelete')}: framework` })
      );
    });
    expect(memDelSpy).not.toHaveBeenCalled();
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'common.delete') }));
    });
    expect(memDelSpy).toHaveBeenCalledWith('mem-1');

    // Provider selector includes Ollama, LM Studio, llama.cpp, and BYOK/Custom
    const modelMenuBtn = screen.getByRole('button', { name: /Switch model/i });
    await act(async () => {
      fireEvent.click(modelMenuBtn);
    });
    expect(screen.getByRole('menuitemradio', { name: 'LM Studio' })).toBeTruthy();
    expect(screen.getByRole('menuitemradio', { name: 'llama.cpp' })).toBeTruthy();
    expect(screen.getByRole('menuitemradio', { name: translateCached('en', 'doh.custom') })).toBeTruthy();
  });

  it('3. BoostPopover v2 supports Element Zapper, 1-click Undo hiddenSelectors, fontFamily, .aetherboost JSON, and gates AI Boost in Pure mode', async () => {
    const updateBoostSpy = vi.fn(async () => {});
    const origin = 'https://example.com';

    // Pure mode: AI Boost Generator must NOT be rendered
    const pureBoost = render(
      <TestProviders
        settings={{ personaPreset: 'minimal', aiPosture: 'pure' }}
        overlay={{ activePopover: 'boost' }}
        boosts={{
          [origin]: {
            forceDark: false,
            fontScale: 100,
            sepiaTint: false,
            grayscale: false,
            hideImages: false,
            customCss: '',
            hiddenSelectors: ['.ad-banner'],
          },
        }}
        updateSiteBoost={updateBoostSpy}
      >
        <BoostPopover />
      </TestProviders>
    );

    expect(screen.queryByRole('button', { name: translateCached('en', 'boost.generateAi') })).toBeNull();
    expect(screen.getByText('.ad-banner')).toBeTruthy();

    // 1-click Undo hidden selector
    await act(async () => {
      fireEvent.click(
        screen.getByRole('button', { name: `${translateCached('en', 'common.undo')}: .ad-banner` })
      );
    });
    expect(updateBoostSpy).toHaveBeenCalledWith(
      origin,
      expect.objectContaining({ hiddenSelectors: [] }),
      'tab-1'
    );

    // Font family selector
    const fontSelect = screen.getByLabelText(translateCached('en', 'boost.fontFamily'));
    await act(async () => {
      fireEvent.change(fontSelect, { target: { value: 'Georgia, Cambria, serif' } });
    });
    expect(updateBoostSpy).toHaveBeenCalledWith(
      origin,
      expect.objectContaining({ fontFamily: 'Georgia, Cambria, serif' }),
      'tab-1'
    );

    // Element zapper toggle + add selector
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'boost.elementZapper') }));
    });
    expect(screen.getByText(translateCached('en', 'boost.elementZapperActive'))).toBeTruthy();

    // Export .aetherboost button present
    expect(screen.getByRole('button', { name: 'Export .aetherboost' })).toBeTruthy();
    pureBoost.unmount();

    // Assist/Pilot mode: AI Boost Generator is visible and calls api.pilot.generateBoost
    const api = createPreviewFallbackAPI();
    const genBoostSpy = vi.spyOn(api.pilot!, 'generateBoost').mockResolvedValue({
      ok: true,
      origin,
      css: 'body { background: #fdfaf3; }',
    });

    render(
      <TestProviders
        api={api}
        settings={{ personaPreset: 'ai-studio', aiPosture: 'assist' }}
        overlay={{ activePopover: 'boost' }}
        updateSiteBoost={updateBoostSpy}
      >
        <BoostPopover />
      </TestProviders>
    );

    const promptInput = screen.getByLabelText(translateCached('en', 'boost.aiPromptPlaceholder'));
    fireEvent.change(promptInput, { target: { value: 'warm paper reader' } });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'boost.generateAi') }));
    });
    expect(genBoostSpy).toHaveBeenCalledWith(origin, 'warm paper reader');
  });

  it('4. MediaHubPopover surfaces re-dockable PiP "Return to Tab" jump action', async () => {
    const api = createPreviewFallbackAPI();
    vi.spyOn(api.media, 'list').mockResolvedValue([
      {
        tabId: 'tab-media-1',
        title: 'Demo Video',
        url: 'https://video.example/watch',
        isAudible: true,
        isMuted: false,
        isPaused: false,
        isPip: true,
        workspaceId: DEFAULT_WORKSPACES[0]!.id,
      },
    ]);
    const controlSpy = vi.spyOn(api.media, 'control').mockResolvedValue({ ok: true });
    const onSelectTab = vi.fn();

    render(
      <TestProviders api={api} overlay={{ activePopover: 'media' }}>
        <MediaHubPopover onSelectTab={onSelectTab} />
      </TestProviders>
    );

    const returnBtn = await screen.findByRole('button', { name: /Return to Tab: Demo Video/i });
    await act(async () => {
      fireEvent.click(returnBtn);
    });
    expect(controlSpy).toHaveBeenCalledWith('tab-media-1', 'pip');
    expect(onSelectTab).toHaveBeenCalledWith('tab-media-1');
  });

  it('5. MouseGestureOverlay supports custom multi-segment bindings and suppresses SVG trail in ultra-eco mode', () => {
    const dispatched: string[] = [];
    const listener = (e: Event) => {
      dispatched.push((e as CustomEvent<string>).detail);
    };
    window.addEventListener('aether:run-shortcut', listener);

    try {
      const { rerender } = render(
        <TestProviders
          settings={{
            mouseGesturesEnabled: true,
            gestureBindings: { DRL: 'view.glance' },
            eco: { ...DEFAULT_SETTINGS.eco, mode: 'eco' },
          }}
        >
          <MouseGestureOverlay isFullScreen={false} />
        </TestProviders>
      );

      // Right-click drag D -> R -> L (3 segments)
      fireEvent.mouseDown(window, { button: 2, clientX: 200, clientY: 200 });
      fireEvent.mouseMove(window, { buttons: 2, clientX: 200, clientY: 270 });
      expect(screen.getByTestId('gesture-trail-svg')).toBeTruthy();
      fireEvent.mouseMove(window, { buttons: 2, clientX: 270, clientY: 270 });
      fireEvent.mouseMove(window, { buttons: 2, clientX: 200, clientY: 270 });
      fireEvent.mouseUp(window, { button: 2, clientX: 200, clientY: 270 });

      expect(dispatched).toContain('view.glance');

      // In ultra-eco mode, SVG trail is suppressed
      rerender(
        <TestProviders
          settings={{
            mouseGesturesEnabled: true,
            gestureBindings: { DRL: 'view.glance' },
            eco: { ...DEFAULT_SETTINGS.eco, mode: 'ultra-eco' },
          }}
        >
          <MouseGestureOverlay isFullScreen={false} />
        </TestProviders>
      );

      fireEvent.mouseDown(window, { button: 2, clientX: 200, clientY: 200 });
      fireEvent.mouseMove(window, { buttons: 2, clientX: 200, clientY: 270 });
      expect(screen.queryByTestId('gesture-trail-svg')).toBeNull();
      fireEvent.mouseUp(window, { button: 2, clientX: 200, clientY: 270 });
    } finally {
      window.removeEventListener('aether:run-shortcut', listener);
    }
  });

  it('6. ExtensionsPage renders real iconUrl, chromiumId badge, Pin to Toolbar toggle, and WebView2 notice', async () => {
    const api = createPreviewFallbackAPI();
    const pinSpy = vi.fn(async () => ({ extensions: [] }));
    api.extensions.pin = pinSpy;

    const ext: InstalledExtension = {
      id: 'ext-1',
      name: 'Refined GitHub',
      version: '26.1.0',
      description: 'Simplifies GitHub UI',
      enabled: true,
      manifestVersion: 3,
      permissions: ['storage'],
      installPath: 'C:\\Extensions\\refined-github',
      installedAt: 1700000000000,
      iconUrl: 'aether-chrome://localhost/ext-icon/ext-1',
      chromiumId: 'hlepfoohegkhhmjieoechaddaejaokhf',
      pinnedToToolbar: false,
    };

    render(
      <TestProviders api={api} extensionsCtx={{ extensions: [ext] }}>
        <ExtensionsPage />
      </TestProviders>
    );

    const img = screen.getByAltText('Refined GitHub') as HTMLImageElement;
    expect(img.getAttribute('src')).toBe('aether-chrome://localhost/ext-icon/ext-1');
    expect(screen.getByTestId('ext-chromium-id-ext-1').textContent).toContain(
      'hlepfoohegkhhmjieoechaddaejaokhf'
    );
    expect(screen.getByTestId('extensions-webview2-notice')).toBeTruthy();

    const pinBtn = screen.getByRole('button', { name: 'Pin to Toolbar: Refined GitHub' });
    await act(async () => {
      fireEvent.click(pinBtn);
    });
    expect(pinSpy).toHaveBeenCalledWith('ext-1', true);
  });

  it('7. SyncSection renders 3-Tier Sync v2 (SPAKE2 pairing, BYOC providers, BYOS)', async () => {
    const api = createPreviewFallbackAPI();
    const createPairSpy = vi.spyOn(api.sync, 'createPairing');
    const joinPairSpy = vi.spyOn(api.sync, 'joinPairing');
    const setTierSpy = vi.spyOn(api.sync, 'setTier');

    render(
      <TestProviders api={api}>
        <SyncSection />
      </TestProviders>
    );

    // Tier 1 SPAKE2 create & join pairing
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'sync.pairCreateBtn') }));
    });
    expect(createPairSpy).toHaveBeenCalled();
    expect((await screen.findByTestId('sync-pairing-code')).textContent).toContain('AE7H9R');

    // Reject short 6-char offline pairing secret (SYNC-03) and accept >= 12-char secret
    const pairInput = screen.getByLabelText(translateCached('en', 'sync.pairCodeLabel'));
    const joinBtn = screen.getByRole('button', {
      name: translateCached('en', 'sync.pairJoinBtn'),
    }) as HTMLButtonElement;
    fireEvent.change(pairInput, { target: { value: 'XY92KZ' } });
    expect(joinBtn.disabled).toBe(true);
    fireEvent.change(pairInput, { target: { value: 'AETHER-PAIR-SECRET-123' } });
    expect(joinBtn.disabled).toBe(false);
    await act(async () => {
      fireEvent.click(joinBtn);
    });
    expect(joinPairSpy).toHaveBeenCalledWith('AETHER-PAIR-SECRET-123');

    // Tier 2 BYOC providers (S3 removed as unimplemented per SYNC-08)
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: /Your Own Cloud/i }));
    });
    expect(setTierSpy).toHaveBeenCalledWith('tier2-byoc', expect.any(Object));
    expect(screen.getByRole('button', { name: 'OneDrive' })).toBeTruthy();
    expect(screen.getByRole('button', { name: 'iCloud Drive' })).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Google Drive' })).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Dropbox' })).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'S3' })).toBeNull();
    expect(screen.getByRole('button', { name: 'WebDAV' })).toBeTruthy();

    // Tier 3 BYOS endpoint card is shown when Tier 3 is selected
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: /Tier 3/i }));
    });
    expect(screen.getByLabelText(translateCached('en', 'sync.endpointLabel'))).toBeTruthy();
  });

  it('8. ThemeAppearanceSection renders OKLCH Studio Palette & Aether Mods manager', async () => {
    const api = createPreviewFallbackAPI();
    const initialMod: AetherModManifest = {
      id: 'mod-zen-calm',
      name: 'Zen Calm',
      version: '1.0.0',
      enabled: true,
      tokens: { '--mod-radius': '16px' },
    };
    vi.spyOn(api.mods!, 'list').mockResolvedValue([initialMod]);
    const toggleModSpy = vi.spyOn(api.mods!, 'toggle').mockResolvedValue([
      { ...initialMod, enabled: false },
    ]);
    const settingsUpdateSpy = vi.spyOn(api.settings, 'update');

    render(
      <TestProviders api={api}>
        <ThemeAppearanceSection
          ntpWidgets={DEFAULT_SETTINGS.ntpWidgets}
          onUpdateNtpWidgets={vi.fn(async () => {})}
        />
      </TestProviders>
    );

    expect(await screen.findByText('Zen Calm')).toBeTruthy();
    expect(screen.getByText(translateCached('en', 'studio.title'))).toBeTruthy();

    // Adjust OKLCH Hue slider -> updates studioPalette (150ms debounced per UI-04)
    const hueSlider = screen.getByLabelText(translateCached('en', 'studio.hue'));
    fireEvent.change(hueSlider, { target: { value: '180' } });
    expect(settingsUpdateSpy).not.toHaveBeenCalled();
    await waitFor(
      () => {
        expect(settingsUpdateSpy).toHaveBeenCalledWith(
          expect.objectContaining({
            studioPalette: expect.objectContaining({ customOklch: true, hue: 180 }),
          })
        );
      },
      { timeout: 1000 }
    );

    // Toggle Aether Mod
    await act(async () => {
      fireEvent.click(
        screen.getByRole('switch', { name: `${translateCached('en', 'mods.toggle')}: Zen Calm` })
      );
    });
    expect(toggleModSpy).toHaveBeenCalledWith('mod-zen-calm', false);
  });

  it('9. ShortcutsSection exposes v4 shortcuts & AiImportSection exposes Pure/Assist/Pilot + universal importer cards', async () => {
    const api = createPreviewFallbackAPI();
    const postureSpy = vi.spyOn(api.pilot!, 'setPosture');

    const scRender = render(
      <TestProviders api={api}>
        <ShortcutsSection />
      </TestProviders>
    );

    expect(screen.getByText(translateCached('en', 'settings.scCompactSidebar'))).toBeTruthy();
    expect(screen.getByText(translateCached('en', 'settings.scGlance'))).toBeTruthy();
    expect(screen.getByText(translateCached('en', 'settings.scSplitCycleLayout'))).toBeTruthy();
    expect(screen.getByText(translateCached('en', 'settings.scPinEssential'))).toBeTruthy();
    expect(screen.getByText(translateCached('en', 'settings.scGlobalLauncher'))).toBeTruthy();
    expect(screen.getByText('Switch to Workspace 1')).toBeTruthy();
    expect(screen.getByText('Select Tab 1')).toBeTruthy();
    scRender.unmount();

    render(
      <TestProviders api={api}>
        <AiAssistantSection />
        <BrowserImporterSection />
      </TestProviders>
    );

    // Posture selector
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: /Agentic Studio/i }));
    });
    expect(postureSpy).toHaveBeenCalledWith('pilot');

    // Universal importer cards
    for (const source of ['Zen', 'Arc', 'Ardia', 'Compass', 'Bitwarden', '1Password', 'KeePass']) {
      expect(screen.getByText(source)).toBeTruthy();
    }
  });

  it('10. resolveFeatureCapabilities respects settings.aiPosture across all persona presets without featureCapabilitiesOverride', () => {
    expect(
      resolveFeatureCapabilities({ personaPreset: 'minimal', aiPosture: 'pilot' }).aiPosture
    ).toBe('pilot');
    expect(
      resolveFeatureCapabilities({ personaPreset: 'privacy', aiPosture: 'assist' }).aiPosture
    ).toBe('assist');
    expect(
      resolveFeatureCapabilities({
        personaPreset: 'minimal',
        aiPosture: 'pure',
        featureCapabilitiesOverride: { aiPosture: 'pilot' },
      }).aiPosture
    ).toBe('pilot');

    // Exact state returned by Rust roundtrip: minimal preset, pilot posture, no override
    const pilotRender = render(
      <TestProviders
        settings={{
          personaPreset: 'minimal',
          aiPosture: 'pilot',
          featureCapabilitiesOverride: undefined,
        }}
      >
        <AiAssistantPanel />
      </TestProviders>
    );
    expect(pilotRender.container.innerHTML).not.toBe('');
    expect(screen.getByRole('button', { name: 'Assist' }).getAttribute('aria-pressed')).toBe('false');
    expect(screen.getByRole('button', { name: 'Pilot' }).getAttribute('aria-pressed')).toBe('true');
    pilotRender.unmount();
  });
});
