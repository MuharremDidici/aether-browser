import type {
  AetherModManifest, AiCaptureTabScreenshotResult, AiChatMessage, AiChatResponse,
  AiImageAttachment, AiModelsResponse, AiPosture,
  AiRewriteMode, AiRewriteResponse,
  AiStreamStartResponse, AppInstallStatus, AppUpdateState, Bookmark, BounceTrackerStatus, BrowserProfile,
  BrowserSettings, BrowserSnapshot, ByocProvider, ChromeLayoutInsets, ClosedTabEntry,
  DetectedBrowser, DownloadItem, EcoMode, EcoPolicy, ExtensionInstallResult,
  ExtensionsManifest, FilterListInfo, FilterListsStatus, GlanceState, HistoryEntry,
  ImportOptions, ImportResult, MediaSessionInfo, MemoryFact, OmniboxSuggestion,
  OverlayCutoutRect, PasskeyAlgorithm, PilotBoostResult, PilotRunRpcResult,
  PilotRunStartParams, PilotRunState, PilotRunStatusResult, PilotSkillManifest,
  PilotStatus, PilotTidyResult, ProfilesManifest,
  ProfileSwitchResult, PwaManifestSummary, RagQueryResult, ReaderModeContent, ReadingListItem,
  ResourceLimiterConfig, ScheduledPilotTask, ScreenshotClip, ScreenshotMode, ScreenshotResult,
  SessionSnapshot, SidebarAppState, SiteBoostConfig, SpaceRouteTestResult,
  SpaceRoutingRule, SplitLayoutPreset, SplitPaneSlot, SplitViewState, SshKeyAlgorithm,
  SyncPairingResult, SyncTier, SystemMetrics, Tab, TabFolder, TabGroup, TabGroupColor,
  TabPinTier, ThemeMode, TranslateCancelResult, TranslatePageOptions, TranslatePageResult,
  TranslateRenderMode, TranslateRestoreResult, TranslateTextOptions, TranslateTextResult,
  VaultApiSecretSummary, VaultPasskeySummary, VaultSshKeySummary, VoiceSessionState, WindowState,
  WorkCanvas, WorkExpedition, Workspace, WorkspaceTunnelLane, WorkspaceUpdate,
} from '../types';
import type {
  ClearBrowsingDataOptions, FolderPickResult, ForgetfulDomainToggleResult,
  InlineAutofillKind, InlineAutofillResult, PasswordGenOptions, PermissionDecision,
  PermissionPromptResponsePayload, PermissionType, SecurityAuditSummary, ShieldConfig,
  ShieldStats, SitePermissionRecord, SiteSecurityInfo, SiteShieldOverride,
  SyncConfigPatch, SyncOperationResult, SyncSetupResult, SyncStatus, TotpCode,
  TunnelConfig, TunnelMode, TunnelStatus, TunnelTestResult, VaultAddress,
  VaultAddressInput, VaultAutofillStatePayload, VaultBreachReport, VaultCard,
  VaultCardInput, VaultCardSummary, VaultCommitPromptResult, VaultEntry,
  VaultEntrySummary, VaultExportResult, VaultFillGeneratedResult,
  VaultHealthReport, VaultHelloStatus, VaultImportResult,
  VaultModeActionResult, VaultSetupModePayload, VaultStatus,
  VaultSwitchModePayload,
} from '../security-types';
import type { OverlayCutoutViewportMeta } from '../types/tabs';
import type { AetherEventsAPI } from './events';
import type { AiDraftConfig, CreateTabOptions } from './types';

export interface AetherAPI {
  app: {
    getSnapshot(): Promise<BrowserSnapshot>;
    getInstallStatus(): Promise<AppInstallStatus>;
    installToWindows(desktopShortcut?: boolean): Promise<AppInstallStatus>;
    openDefaultApps(): Promise<boolean>;
  };
  window: {
    chromeReady(): Promise<boolean>;
    newWindow(options?: { url?: string; isPrivate?: boolean; workspaceId?: string }): Promise<{ ok: boolean }>;
    startDrag(tabId?: string): void;
    minimize(): Promise<void>;
    toggleMaximize(): Promise<WindowState>;
    close(): Promise<void>;
    toggleFullScreen(): Promise<WindowState>;
    setInsets(insets: ChromeLayoutInsets): Promise<void>;
    setOverlayVisible(visible: boolean): Promise<void>;
    setOverlayCutouts(
      rects: OverlayCutoutRect[],
      interactive?: boolean,
      preserveChromeFocus?: boolean,
      viewportMeta?: OverlayCutoutViewportMeta
    ): Promise<void>;
  };
  tabs: {
    create(options?: CreateTabOptions): Promise<Tab>;
    close(tabId: string): Promise<void>;
    closeToRight(tabId: string): Promise<number>;
    closeMany(tabIds: string[]): Promise<number>;
    activate(tabId: string): Promise<void>;
    reopenClosed(): Promise<Tab | null>;
    getClosed(): Promise<ClosedTabEntry[]>;
    duplicate(tabId: string): Promise<Tab | null>;
    togglePin(tabId: string): Promise<Tab | null>;
    toggleMute(tabId: string): Promise<Tab | null>;
    reorder(tabId: string, toIndexOrId: number | string, placeAfter?: boolean): Promise<void>;
    detachToWindow(
      tabId: string,
      position?: { screenX?: number; screenY?: number }
    ): Promise<{ ok: boolean }>;
    dragHover(active: boolean): Promise<void>;
    navigate(tabId: string, input: string): Promise<void>;
    goBack(tabId: string): Promise<void>;
    goForward(tabId: string): Promise<void>;
    getNavHistory?(tabId: string, dir: 'back' | 'forward'): Promise<HistoryEntry[]>;
    reload(tabId: string, ignoreCache?: boolean): Promise<void>;
    stop(tabId: string): Promise<void>;
    setZoom(tabId: string, factor: number): Promise<number>;
    hibernate(tabId: string): Promise<boolean>;
    wake(tabId: string): Promise<boolean>;
    hibernateInactive(): Promise<number>;
    findInPage(
      tabId: string,
      text: string,
      options?: { forward?: boolean; matchCase?: boolean; findNext?: boolean }
    ): Promise<void>;
    stopFind(tabId: string): Promise<void>;
    toggleDevTools(tabId: string): Promise<void>;
    captureScreenshot(
      tabId: string,
      mode?: ScreenshotMode,
      clip?: ScreenshotClip
    ): Promise<ScreenshotResult | null>;
    print(tabId: string): Promise<void>;
    printToPdf(tabId: string): Promise<{ ok: boolean; path: string | null }>;
    getReaderContent(tabId: string): Promise<ReaderModeContent | null>;
    setGroup(tabId: string, groupId: string | null): Promise<void>;
    moveToWorkspace(tabId: string, workspaceId: string): Promise<void>;
    togglePip(tabId: string): Promise<{ ok: boolean; error?: string }>;
    translate(tabId: string, targetLang: string): Promise<void>;
    translateInPlace(
      tabId: string,
      targetLang: string,
      options?: TranslatePageOptions
    ): Promise<TranslatePageResult>;
    translateRestore(tabId: string): Promise<TranslateRestoreResult>;
    translateCancel?(tabId: string, requestId?: string): Promise<TranslateCancelResult>;
    translateSetMode?(
      tabId: string,
      mode: TranslateRenderMode
    ): Promise<TranslatePageResult>;
    translateText(
      text: string,
      targetLang: string,
      options?: TranslateTextOptions
    ): Promise<TranslateTextResult>;
    copyCleanUrl(tabId: string, fallbackUrl?: string): Promise<string>;
    viewSource(tabId: string): Promise<void>;
    archiveToday?(olderThanHours?: number): Promise<number>;
    setPinTier?(
      tabId: string,
      pinTier: TabPinTier,
      essentialContainerId?: string
    ): Promise<Tab | null>;
    setFolder?(tabId: string, folderId: string | null): Promise<Tab | null>;
  };
  folders?: {
    upsert(folder: TabFolder): Promise<TabFolder[]>;
    delete(folderId: string): Promise<TabFolder[]>;
    refreshLive?(folderId?: string): Promise<TabFolder[]>;
  };
  zoom: {
    get(origin: string): Promise<number>;
    set(origin: string, factor: number): Promise<number>;
  };
  screenshot: {
    capture(mode: ScreenshotMode, clip?: ScreenshotClip): Promise<ScreenshotResult | null>;
  };
  groups: {
    create(name: string, color: TabGroupColor, workspaceId?: string): Promise<TabGroup>;
    update(
      groupId: string,
      patch: Partial<Pick<TabGroup, 'name' | 'color' | 'collapsed'>>
    ): Promise<TabGroup | null>;
    delete(groupId: string): Promise<void>;
  };
  workspaces: {
    create(
      name: string,
      icon: string,
      color: TabGroupColor,
      isPrivate?: boolean,
      strictIsolation?: boolean,
      themeOverride?: ThemeMode | '',
      accentOverride?: string
    ): Promise<Workspace>;
    switch(workspaceId: string, targetTabId?: string): Promise<void>;
    update(
      workspaceId: string,
      patch: Partial<
        Omit<WorkspaceUpdate, 'id'> &
          Pick<
            Workspace,
            'name' | 'icon' | 'color' | 'strictIsolation' | 'themeOverride' | 'accentOverride'
          >
      >
    ): Promise<Workspace | null>;
    delete(workspaceId: string): Promise<void>;
    setRoutingRules?(workspaceId: string, rules: SpaceRoutingRule[]): Promise<Workspace | null>;
    testRoute?(
      url: string,
      currentWorkspaceId?: string,
      openerTabId?: string | null
    ): Promise<SpaceRouteTestResult>;
    lock?(workspaceId: string): Promise<{ ok: boolean; locked: boolean }>;
    unlock?(
      workspaceId: string,
      masterPassword?: string
    ): Promise<{ ok: boolean; locked: boolean; outcome?: string }>;
  };
  splitView: {
    enable(leftTabId?: string, rightTabId?: string): Promise<SplitViewState>;
    disable(): Promise<SplitViewState>;
    setRatio(ratio: number): Promise<SplitViewState>;
    swap(): Promise<SplitViewState>;
    setActivePane(pane: 'left' | 'right' | number): Promise<SplitViewState>;
    setLayout?(layout: SplitLayoutPreset): Promise<SplitViewState>;
    setPanes?(panes: SplitPaneSlot[]): Promise<SplitViewState>;
    setRatios?(ratios: {
      ratio?: number;
      secondaryRatio?: number;
      crossRatio?: number;
    }): Promise<SplitViewState>;
  };
  glance?: {
    open(url: string, sourceTabId?: string | null): Promise<GlanceState>;
    close(): Promise<GlanceState>;
    promoteToTab(): Promise<Tab | null>;
    promoteToSplit(): Promise<SplitViewState>;
  };
  omnibox: {
    suggest(query: string): Promise<OmniboxSuggestion[]>;
  };
  bookmarks: {
    list(): Promise<Bookmark[]>;
    add(bookmark: Omit<Bookmark, 'id' | 'createdAt'>): Promise<Bookmark>;
    remove(id: string): Promise<boolean>;
    update(
      id: string,
      patch: Partial<Pick<Bookmark, 'title' | 'url' | 'folder'>>
    ): Promise<Bookmark | null>;
    reorder(orderedIds: string[]): Promise<Bookmark[]>;
    renameFolder(oldName: string, newName: string): Promise<Bookmark[]>;
    deleteFolder(name: string): Promise<Bookmark[]>;
    isBookmarked(url: string): Promise<boolean>;
    exportHtml(): Promise<string>;
    importHtml(html: string): Promise<number>;
  };
  history: {
    query(search?: string, limit?: number, workspaceId?: string | null): Promise<HistoryEntry[]>;
    delete(id: string): Promise<boolean>;
    deleteDomain(domain: string, workspaceId?: string | null): Promise<number>;
    deleteBatch(ids: string[]): Promise<number>;
    clear(range?: 'hour' | 'day' | 'week' | 'all', workspaceId?: string | null): Promise<void>;
  };
  downloads: {
    list(): Promise<DownloadItem[]>;
    pause(id: string): Promise<boolean>;
    resume(id: string): Promise<boolean>;
    cancel(id: string): Promise<boolean>;
    delete(id: string): Promise<boolean>;
    open(id: string, confirmDangerous?: boolean): Promise<boolean>;
    showInFolder(id: string): Promise<boolean>;
    clearCompleted(): Promise<void>;
  };
  shell?: {
    showFileInFolder(filePath: string): Promise<boolean>;
  };
  dialog: {
    pickFolder(initialDir?: string): Promise<FolderPickResult>;
  };
  settings: {
    get(): Promise<BrowserSettings>;
    update(patch: Partial<BrowserSettings>): Promise<BrowserSettings>;
  };
  performance: {
    getMetrics(): Promise<SystemMetrics>;
    setEcoMode(mode: EcoMode): Promise<EcoPolicy>;
    updateEcoPolicy(patch: Partial<EcoPolicy>): Promise<EcoPolicy>;
    updateLimiter(patch: Partial<ResourceLimiterConfig>): Promise<ResourceLimiterConfig>;
    trimMemory(): Promise<{ ok: boolean; freedMB?: number }>;
    killTab(tabId: string): Promise<boolean>;
    setTelemetryActive(active: boolean): Promise<boolean>;
  };
  security: {
    getShieldConfig(): Promise<ShieldConfig>;
    updateShieldConfig(patch: Partial<ShieldConfig>): Promise<ShieldConfig>;
    setSiteOverride(host: string, override: Partial<SiteShieldOverride> | null): Promise<ShieldConfig>;
    toggleWhitelist(origin: string): Promise<boolean>;
    toggleForgetfulDomain(domain: string): Promise<ForgetfulDomainToggleResult>;
    getShieldStats(): Promise<ShieldStats>;
    resetShieldStats(): Promise<void>;
    getBounceStatus?(): Promise<BounceTrackerStatus>;
    purgeBounceTrackers?(
      minAgeMs?: number
    ): Promise<{ purged: string[]; count: number; status: BounceTrackerStatus }>;
    addBounceProtectedOrigin?(origin: string): Promise<BounceTrackerStatus>;
    removeBounceProtectedOrigin?(
      origin: string
    ): Promise<{ removed: boolean; status: BounceTrackerStatus }>;
    getSiteInfo(url: string, tabId?: string): Promise<SiteSecurityInfo>;
    getPermissions(origin?: string): Promise<SitePermissionRecord[]>;
    setPermission(
      origin: string,
      permission: PermissionType,
      decision: PermissionDecision
    ): Promise<void>;
    respondPermissionPrompt(payload: PermissionPromptResponsePayload): Promise<{ ok: boolean }>;
    clearPermissions(origin?: string): Promise<void>;
    allowCertBypass?(originUrl: string): Promise<{ ok: boolean }>;
    clearBrowsingData(options: ClearBrowsingDataOptions): Promise<void>;
    clearSiteData?(origin: string, partition?: string): Promise<void>;
    panicBurn(): Promise<{ ok: boolean }>;
    getAudit(): Promise<SecurityAuditSummary>;
    getFilterLists(): Promise<FilterListsStatus>;
    updateFilterLists(): Promise<{ ok?: boolean; totalRules?: number; lists?: FilterListInfo[] }>;
    setFilterListEnabled?(
      id: string,
      enabled: boolean
    ): Promise<{ ok?: boolean; totalRules?: number; lists?: FilterListInfo[] }>;
    addCustomFilterUrl?(
      url: string
    ): Promise<{ ok?: boolean; id?: string; totalRules?: number; lists?: FilterListInfo[] }>;
    removeCustomFilterUrl?(
      url: string
    ): Promise<{ ok?: boolean; totalRules?: number; lists?: FilterListInfo[] }>;
  };
  vault: {
    getStatus(): Promise<VaultStatus>;
    setup(masterPassword: string): Promise<boolean>;
    setupMode(payload: VaultSetupModePayload): Promise<VaultModeActionResult>;
    switchMode(payload: VaultSwitchModePayload): Promise<VaultModeActionResult>;
    unlock(masterPassword: string): Promise<boolean>;
    unlockDevice(recoveryKey?: string): Promise<boolean>;
    lock(): Promise<void>;
    setAutoLock(minutes: number): Promise<VaultStatus>;
    changeMasterPassword(
      currentPassword: string,
      newPassword: string
    ): Promise<{ ok: boolean; error?: string }>;
    list(origin?: string): Promise<VaultEntrySummary[]>;
    get(id: string): Promise<VaultEntry | null>;
    save(
      entry: Omit<VaultEntry, 'id' | 'createdAt' | 'updatedAt'> & { id?: string }
    ): Promise<VaultEntrySummary>;
    delete(id: string): Promise<boolean>;
    generatePassword(length?: number, options?: PasswordGenOptions): Promise<string>;
    fillGeneratedPassword(payload?: {
      tabId?: string;
      length?: number;
      options?: PasswordGenOptions;
    }): Promise<VaultFillGeneratedResult>;
    importPasswords(content: string): Promise<VaultImportResult>;
    exportPasswords(format?: 'csv' | 'json'): Promise<VaultExportResult>;
    getTotp(id: string): Promise<TotpCode | null>;
    getHealth(): Promise<VaultHealthReport>;
    checkBreaches(): Promise<VaultBreachReport>;
    commitPrompt(
      promptId: string,
      username?: string,
      title?: string
    ): Promise<VaultCommitPromptResult>;
    dismissPrompt(): Promise<void>;
    fillTab(tabId: string, entryId: string): Promise<{ ok: boolean }>;
    getAutofillState(tabId?: string): Promise<VaultAutofillStatePayload>;
    helloStatus(): Promise<VaultHelloStatus>;
    helloEnable(masterPassword?: string, clearOnLock?: boolean): Promise<VaultHelloStatus>;
    helloDisable(): Promise<VaultHelloStatus>;
    unlockHello(): Promise<boolean>;
    getCards(): Promise<VaultCardSummary[]>;
    getCard(id: string): Promise<VaultCard | null>;
    saveCard(card: VaultCardInput): Promise<VaultCardSummary>;
    deleteCard(id: string): Promise<boolean>;
    getAddresses(): Promise<VaultAddress[]>;
    saveAddress(address: VaultAddressInput): Promise<VaultAddress>;
    deleteAddress(id: string): Promise<boolean>;
    autofillInline(payload: {
      tabId?: string;
      kind: InlineAutofillKind;
      itemId?: string;
    }): Promise<InlineAutofillResult>;
    passkeysList(rpId?: string): Promise<VaultPasskeySummary[]>;
    passkeysCreate(payload: {
      rpId: string;
      userName: string;
      userHandle?: string;
      algorithm: PasskeyAlgorithm;
    }): Promise<VaultPasskeySummary>;
    passkeysDelete(id: string): Promise<boolean>;
    sshList(workspaceId?: string): Promise<VaultSshKeySummary[]>;
    sshGenerate(payload: {
      label: string;
      algorithm: SshKeyAlgorithm;
      comment?: string;
      workspaceScope?: string;
    }): Promise<VaultSshKeySummary>;
    sshImport(payload: {
      label: string;
      privateKey: string;
      algorithm?: SshKeyAlgorithm;
      comment?: string;
      workspaceScope?: string;
    }): Promise<VaultSshKeySummary>;
    sshDelete(id: string): Promise<boolean>;
    sshSign(payload: { id: string; message?: string; dataB64?: string }): Promise<{
      keyId: string;
      algorithm: SshKeyAlgorithm;
      fingerprintSha256: string;
      signatureB64: string;
    }>;
    apiSecretsList(workspaceId?: string): Promise<VaultApiSecretSummary[]>;
    apiSecretsSave(payload: {
      workspaceId: string;
      name: string;
      service: string;
      envVarName?: string;
      value: string;
      notes?: string;
    }): Promise<VaultApiSecretSummary>;
    apiSecretsGet(payload: {
      id: string;
      workspaceId: string;
    }): Promise<{ id: string; workspaceId: string; value: string }>;
    apiSecretsExportEnv(workspaceId: string): Promise<{
      workspaceId: string;
      envText: string;
      count: number;
    }>;
    apiSecretsDelete(id: string): Promise<boolean>;
  };
  extensions: {
    list(): Promise<ExtensionsManifest>;
    installUnpacked(path?: string): Promise<ExtensionInstallResult>;
    installArchive(path?: string): Promise<ExtensionInstallResult>;
    toggle(id: string, enabled: boolean): Promise<ExtensionsManifest>;
    remove(id: string): Promise<ExtensionsManifest>;
    pin?(id: string, pinned: boolean): Promise<ExtensionsManifest>;
  };
  profiles: {
    list(): Promise<ProfilesManifest>;
    create(
      payload: string | { name: string; avatarColor?: string; avatarEmoji?: string }
    ): Promise<BrowserProfile>;
    update(patch: {
      id: string;
      name?: string;
      avatarColor?: string;
      avatarEmoji?: string;
    }): Promise<BrowserProfile>;
    delete(id: string): Promise<ProfilesManifest>;
    switch(id: string): Promise<ProfileSwitchResult>;
  };
  sidebar: {
    getState(): Promise<SidebarAppState>;
    openApp(payload: { appId: string; url: string; width?: number }): Promise<SidebarAppState>;
    closeApp(): Promise<SidebarAppState>;
    resize(width: number): Promise<SidebarAppState>;
    navigate(url: string): Promise<SidebarAppState>;
  };
  boosts: {
    list(): Promise<Record<string, SiteBoostConfig>>;
    save(origin: string, config: SiteBoostConfig): Promise<void>;
    delete(origin: string): Promise<void>;
    apply(tabId: string, css: string): Promise<void>;
    startZapper?(tabId?: string): Promise<{ ok: boolean; active?: boolean; error?: string }>;
    stopZapper?(tabId?: string): Promise<{ ok: boolean; active?: boolean }>;
  };
  readingList: {
    list(): Promise<ReadingListItem[]>;
    add(item: { url: string; title: string; favicon?: string }): Promise<ReadingListItem>;
    toggleRead(id: string): Promise<void>;
    delete(id: string): Promise<void>;
  };
  notes: {
    get(): Promise<string>;
    save(text: string): Promise<void>;
  };
  sessions: {
    list(): Promise<SessionSnapshot[]>;
    save(name: string, fallbackTabs?: Array<{ url: string; title: string }>): Promise<SessionSnapshot | null>;
    restore(id: string): Promise<void>;
    delete(id: string): Promise<void>;
    restoreCrash(): Promise<{ ok: boolean; restoredCount?: number }>;
  };
  importer: {
    detect(): Promise<DetectedBrowser[]>;
    run(browserId: string, options?: ImportOptions): Promise<ImportResult>;
    run(options: ImportOptions & { browserId: string }): Promise<ImportResult>;
  };
  media: {
    list(): Promise<MediaSessionInfo[]>;
    control(tabId: string, action: 'play' | 'pause' | 'toggle' | 'mute' | 'unmute' | 'pip'): Promise<{ ok: boolean }>;
    redockPip?(tabId: string): Promise<{ ok: boolean; tabId?: string; workspaceId?: string; error?: string }>;
  };
  ai: {
    chat(
      messages: AiChatMessage[],
      options?: {
        tabId?: string;
        includePageContext?: boolean;
        contextTabIds?: string[];
        includeMemory?: boolean;
        attachments?: AiImageAttachment[];
        draftConfig?: AiDraftConfig;
        requestId?: string;
      },
      draftConfig?: AiDraftConfig
    ): Promise<AiChatResponse>;
    chatStream(
      messages: AiChatMessage[],
      options?: {
        tabId?: string;
        includePageContext?: boolean;
        contextTabIds?: string[];
        includeMemory?: boolean;
        summarizeLang?: string;
        attachments?: AiImageAttachment[];
        draftConfig?: AiDraftConfig;
        requestId?: string;
      },
      draftConfig?: AiDraftConfig
    ): Promise<AiStreamStartResponse>;
    summarizeTab(tabId: string, language?: string): Promise<AiChatResponse>;
    rewriteSelection?(options: {
      text: string;
      mode: AiRewriteMode;
      tabId?: string;
      lang?: string;
      customPrompt?: string;
      draftConfig?: AiDraftConfig;
      requestId?: string;
    }): Promise<AiRewriteResponse>;
    listModels(endpoint?: string): Promise<AiModelsResponse>;
    captureTabScreenshot?(tabId?: string): Promise<AiCaptureTabScreenshotResult>;
    cancel(requestId?: string): Promise<boolean>;
  };
  updater: {
    getState(): Promise<AppUpdateState>;
    check(): Promise<AppUpdateState>;
    download(): Promise<AppUpdateState>;
    installAndRestart(): Promise<{ ok: boolean }>;
  };
  tunnel: {
    getStatus(): Promise<TunnelStatus>;
    getConfig(): Promise<TunnelConfig>;
    setMode(mode: TunnelMode): Promise<TunnelStatus>;
    updateConfig(patch: Partial<TunnelConfig>): Promise<TunnelStatus>;
    newTorCircuit(): Promise<{ ok: boolean }>;
    testConnection(): Promise<TunnelTestResult>;
    getWorkspaceLanes?(): Promise<WorkspaceTunnelLane[]>;
    setWorkspaceLane?(policy: WorkspaceTunnelLane): Promise<WorkspaceTunnelLane>;
    removeWorkspaceLane?(workspaceId: string): Promise<{ ok: boolean; workspaceId: string }>;
  };
  shortcuts?: {
    setRecording(recording: boolean): Promise<void>;
  };
  clipboard?: {
    writeSensitive(text: string): Promise<boolean>;
    clearIfMatches(expected: string): Promise<boolean>;
  };
  sync: {
    getStatus(): Promise<SyncStatus>;
    setupKey(passphraseOrSecret: string, isRecoverySecret?: boolean): Promise<SyncSetupResult>;
    configure(config: SyncConfigPatch): Promise<SyncStatus>;
    exportBundle(filePath: string, passphrase?: string): Promise<SyncOperationResult>;
    importBundle(filePath: string, passphrase?: string): Promise<SyncOperationResult>;
    runNow(): Promise<SyncOperationResult>;
    disconnect(wipeLocalState?: boolean): Promise<SyncStatus>;
    createPairing?(opts?: {
      relayUrl?: string;
      allowLoopbackHttp?: boolean;
      ttlSecs?: number;
    }): Promise<SyncPairingResult>;
    joinPairing?(
      codeOrOpts:
        | string
        | {
            code: string;
            pairingSecret?: string;
            roomId?: string;
            roomToken?: string;
            relayUrl?: string;
            allowLoopbackHttp?: boolean;
          }
    ): Promise<SyncOperationResult>;
    setTier?(
      tier: SyncTier,
      config?: {
        byocProvider?: ByocProvider;
        byocPath?: string;
        endpointUrl?: string;
        relayUrl?: string | null;
        relayAllowLoopbackHttp?: boolean;
        webdavUrl?: string | null;
        webdavUsername?: string | null;
        webdavPassword?: string | null;
        webdavToken?: string | null;
      }
    ): Promise<SyncStatus>;
    sendTab?(payload: {
      url: string;
      title?: string;
      targetDeviceId?: string;
      targetWorkspaceId?: string;
    }): Promise<{
      ok: boolean;
      id?: string;
      seq?: number;
      namespaceId?: string;
      createdAtMs?: number;
      error?: string;
    }>;
    pollSentTabs?(opts?: { sinceSeq?: number; consume?: boolean; openInTabs?: boolean }): Promise<{
      ok: boolean;
      headSeq?: number;
      lastSeq?: number;
      items: Array<{
        id: string;
        url: string;
        title: string;
        senderDeviceId: string;
        targetDeviceId?: string | null;
        targetWorkspaceId?: string | null;
        sentAtMs: number;
      }>;
      error?: string;
    }>;
    byocPickFolder?(initialDir?: string): Promise<FolderPickResult>;
    byocSyncNow?(
      folderPath?: string
    ): Promise<
      SyncOperationResult & {
        deltasPulled?: number;
        deltaPushed?: string | null;
        checkpointApplied?: string | null;
      }
    >;
  };
  pilot?: {
    setPosture(posture: AiPosture): Promise<PilotStatus>;
    getStatus(): Promise<PilotStatus>;
    checkpointApprove(challengeId: string): Promise<{ ok: boolean }>;
    checkpointReject(challengeId: string): Promise<{ ok: boolean }>;
    tidyTabs(workspaceId?: string, apply?: boolean): Promise<PilotTidyResult>;
    generateBoost(origin: string, prompt: string): Promise<PilotBoostResult>;
    memoryList(query?: string): Promise<MemoryFact[]>;
    memoryUpsert(
      fact: Partial<MemoryFact> & { key: string; value: string }
    ): Promise<MemoryFact>;
    memoryDelete(id: string): Promise<boolean>;
    runStart?(params: PilotRunStartParams): Promise<PilotRunRpcResult>;
    runCancel?(runId: string): Promise<PilotRunRpcResult>;
    runStatus?(runId?: string): Promise<PilotRunStatusResult>;
    skillsList?(): Promise<
      PilotSkillManifest[] | { ok: boolean; skills?: PilotSkillManifest[]; error?: string }
    >;
    skillsUpsert?(
      manifest: PilotSkillManifest
    ): Promise<
      | PilotSkillManifest
      | { ok: boolean; skill?: PilotSkillManifest; skills?: PilotSkillManifest[]; error?: string }
    >;
    skillsDelete?(
      id: string
    ): Promise<
      | boolean
      | {
          ok: boolean;
          deleted?: boolean;
          deletedId?: string;
          skills?: PilotSkillManifest[];
          error?: string;
        }
    >;
    skillsRun?(params: {
      skillId: string;
      goal: string;
      tabId?: string;
      tabIds?: string[];
    }): Promise<{
      ok: boolean;
      kind?: 'expedition' | 'pilotRun';
      skillId?: string;
      expedition?: WorkExpedition;
      canvas?: WorkCanvas | null;
      run?: PilotRunState;
      error?: string;
    }>;
    workExpeditionStart?(params: {
      goal: string;
      tabIds?: string[];
      maxSteps?: number;
    }): Promise<{
      ok: boolean;
      expedition?: WorkExpedition;
      canvas?: WorkCanvas | null;
      expeditions?: WorkExpedition[];
      error?: string;
    }>;
    workExpeditionCancel?(id: string): Promise<{
      ok: boolean;
      expedition?: WorkExpedition | null;
      cancelled?: boolean;
      error?: string;
    }>;
    workCanvasGet?(expeditionId?: string): Promise<{
      ok: boolean;
      activeExpeditionId?: string | null;
      expeditions?: WorkExpedition[];
      canvas?: WorkCanvas | null;
      error?: string;
    }>;
    workCanvasExportMd?(expeditionId?: string): Promise<{
      ok: boolean;
      expeditionId?: string;
      title?: string;
      markdown?: string;
      error?: string;
    }>;
    tasksList?(): Promise<{ ok: boolean; tasks?: ScheduledPilotTask[]; error?: string }>;
    tasksUpsert?(
      task: Omit<
        ScheduledPilotTask,
        'id' | 'lastRunStatus' | 'lastRunAtUnix' | 'pendingCheckpointReason'
      > & { id?: string }
    ): Promise<{ ok: boolean; task?: ScheduledPilotTask; tasks?: ScheduledPilotTask[]; error?: string }>;
    tasksDelete?(id: string): Promise<{
      ok: boolean;
      deleted?: boolean;
      deletedId?: string;
      tasks?: ScheduledPilotTask[];
      error?: string;
    }>;
    tasksPause?(params: {
      id: string;
      paused: boolean;
    }): Promise<{ ok: boolean; task?: ScheduledPilotTask; tasks?: ScheduledPilotTask[]; error?: string }>;
  };
  rag?: {
    reindex(): Promise<{
      ok: boolean;
      indexedCount?: number;
      skippedPrivateCount?: number;
      updatedAtUnix?: number;
      error?: string;
    }>;
    search(params: {
      query: string;
      limit?: number;
      workspaceId?: string;
    }): Promise<{
      ok: boolean;
      query?: string;
      results?: RagQueryResult[];
      indexedCount?: number;
      error?: string;
    }>;
    clear(): Promise<{ ok: boolean; cleared?: boolean; error?: string }>;
  };
  voice?: {
    status(): Promise<{ ok: boolean; state?: VoiceSessionState; error?: string }>;
    start(params?: {
      modelId?: string;
      audioWavBase64?: string;
    }): Promise<{ ok: boolean; state?: VoiceSessionState; error?: string }>;
    stop(): Promise<{ ok: boolean; state?: VoiceSessionState; error?: string }>;
    modelDownload(params: {
      modelId: string;
      verifyOnly?: boolean;
    }): Promise<{ ok: boolean; installed?: boolean; state?: VoiceSessionState; error?: string }>;
  };
  pwa?: {
    list?(): Promise<PwaManifestSummary[]>;
    inspectManifest(url: string): Promise<PwaManifestSummary | null>;
    installApp(
      manifestUrlOrSummary: string | PwaManifestSummary,
      workspaceId?: string
    ): Promise<PwaManifestSummary>;
    launchApp?(appId: string): Promise<{ ok: boolean }>;
    removeApp?(appId: string): Promise<{ ok: boolean }>;
  };
  mods?: {
    list(): Promise<AetherModManifest[]>;
    save(mod: AetherModManifest): Promise<AetherModManifest[]>;
    toggle(id: string, enabled: boolean): Promise<AetherModManifest[]>;
    remove(id: string): Promise<AetherModManifest[]>;
  };
  on: AetherEventsAPI;
}
