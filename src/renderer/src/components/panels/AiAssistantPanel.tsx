import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Database, EyeOff } from 'lucide-react';
import type { AiPosture, PilotRunState } from '@shared/types';
import { useLatestRef } from '../../hooks/useLatestRef';
import {
  isCapabilityEnabled,
  useActiveTab,
  useApi,
  useCapabilities,
  useSettingsCore,
  useTabsActions,
  useTabsList,
  useToast,
} from '../../store/useBrowserStore';
import { createTl, useI18n } from '../../i18n';
import { getHostname, isInternalUrl } from '../../utils/format';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { isSafeHttpUrl } from '../../utils/navigation';
import { setPrivatePendingAiPrompt } from '../../utils/pendingAiPrompt';
import { AI_MAX_CONTEXT_TABS, sanitizeContextTabIds } from './ai/aiChatUtils';
import { AiComposer } from './ai/AiComposer';
import { AiPanelAlerts } from './ai/AiPanelAlerts';
import { AiPanelDrawers } from './ai/AiPanelDrawers';
import { AiPanelIdentityRow } from './ai/AiPanelIdentityRow';
import { AiPanelMessagesArea } from './ai/AiPanelMessagesArea';
import { AiPanelToolStrip } from './ai/AiPanelToolStrip';
import { PilotRunTimeline, isPilotRunActive } from './ai/PilotRunTimeline';
import { useAiControls } from './ai/useAiControls';
import { useAiPanelHandoff } from './ai/useAiPanelHandoff';
import { useAiPanelSendHandlers } from './ai/useAiPanelHandlers';
import { useAiPanelViewCallbacks } from './ai/useAiPanelViewCallbacks';
import { useAiRewrite } from './ai/useAiRewrite';
import { useAiStreams } from './ai/useAiStreams';
import { useAiVisionAttachments } from './ai/AiVisionAttachments';

export { setPrivatePendingAiPrompt };

const MAX_COMPLETED_PILOT_RUN_IDS = 200;

export const AiAssistantPanel: React.FC = () => {
  const { settings } = useSettingsCore();
  const capabilities = useCapabilities();
  if (settings.aiPosture === 'pure' || !isCapabilityEnabled(capabilities, 'aiAssist')) {
    return null;
  }
  return <AiAssistantPanelInner />;
};

const AiAssistantPanelInner: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const capabilities = useCapabilities();
  const { showToast } = useToast();
  const { tabs, workspaces, activeWorkspace, workspaceTabs } = useTabsList();
  const { activeTab, activeTabId } = useActiveTab();
  const { openInternalPage } = useTabsActions();
  const { t, lang } = useI18n();
  const tl = useMemo(() => createTl(t), [t]);

  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const privateSessionKey = activeWorkspace?.isPrivate
    ? `private:ws:${activeWorkspace.id}`
    : `private:tab:${activeTabId ?? 'default'}`;
  const sessionKey = isPrivateMode ? privateSessionKey : 'normal';
  const isPrivateModeRef = useLatestRef(isPrivateMode);
  const activeTabIdRef = useLatestRef(activeTabId);

  const isWebPage = Boolean(activeTab && !isInternalUrl(activeTab.url));
  const canUsePageContext = isWebPage && !isPrivateMode;
  const activeHost = canUsePageContext && activeTab ? getHostname(activeTab.url) : '';
  const provider = settings.aiProvider || 'ollama';
  const model = settings.aiModel || 'llama3.2';
  const isLocalProvider = provider === 'ollama' || provider === 'lmstudio' || provider === 'llamacpp';
  const needsKey = !isLocalProvider && provider !== 'custom' && !settings.aiApiKeyConfigured;
  const needsEndpoint = provider === 'custom' && !isSafeHttpUrl(settings.aiEndpoint);
  const configIncomplete = needsKey || needsEndpoint;
  const activePosture: Exclude<AiPosture, 'pure'> =
    settings.aiPosture === 'assist'
      ? 'assist'
      : settings.aiPosture === 'pilot' || capabilities.aiPosture === 'pilot'
        ? 'pilot'
        : 'assist';

  const providerLabel =
    provider === 'openai'
      ? t('ai.providerOpenAi')
      : provider === 'anthropic'
        ? t('ai.providerAnthropic')
        : provider === 'lmstudio'
          ? 'LM Studio'
          : provider === 'llamacpp'
            ? 'llama.cpp'
            : provider === 'custom'
              ? t('doh.custom')
              : t('ai.providerOllama');

  const [input, setInput] = useState('');
  const [includeContext, setIncludeContext] = useState(true);
  const [includeMemory, setIncludeMemory] = useState(true);
  const [selectedContextTabIds, setSelectedContextTabIds] = useState<string[]>([]);
  const [confirmClear, setConfirmClear] = useState(false);
  const [skillsOpen, setSkillsOpen] = useState(false);
  const [ragOpen, setRagOpen] = useState(false);
  const [skillPilotRun, setSkillPilotRun] = useState<PilotRunState | null>(null);
  const [copiedIdx, setCopiedIdx] = useState<number | null>(null);

  const eligibleContextTabs = useMemo(
    () =>
      isPrivateMode
        ? []
        : workspaceTabs.filter((tab) => !tab.isPrivate && !isInternalUrl(tab.url)),
    [isPrivateMode, workspaceTabs]
  );
  const eligibleContextTabsRef = useLatestRef(eligibleContextTabs);
  const effectiveIncludeMemory = isPrivateMode ? false : includeMemory;

  useEffect(() => {
    if (isPrivateMode) {
      setSelectedContextTabIds((prev) => (prev.length === 0 ? prev : []));
      return;
    }
    setSelectedContextTabIds((prev) => {
      if (prev.length === 0) return prev;
      const next = sanitizeContextTabIds(prev, eligibleContextTabs, AI_MAX_CONTEXT_TABS);
      return next.length === prev.length && next.every((id, i) => id === prev[i]) ? prev : next;
    });
  }, [isPrivateMode, eligibleContextTabs]);

  const vision = useAiVisionAttachments({ api, activeTabId, sessionKey, showToast, tl });
  const controls = useAiControls({
    api,
    settings,
    activeWorkspace,
    activePosture,
    provider,
    showToast,
    t,
  });

  const {
    messages,
    loading,
    errorBanner,
    setErrorBanner,
    stoppedNotice,
    setStoppedNotice,
    autoScrollPausedRef,
    setSessionMessages,
    runChatRequest,
    runSummarizeRequest,
    handleStop,
  } = useAiStreams({
    api,
    tabs,
    workspaces,
    activeTabId,
    isPrivateMode,
    isWebPage,
    includeContext,
    includeMemory: effectiveIncludeMemory,
    selectedContextTabIds,
    sessionKey,
    privateSessionKey,
    showToast,
    t,
  });

  const bottomRef = useRef<HTMLDivElement>(null);
  const messagesContainerRef = useRef<HTMLDivElement>(null);
  const scrollRafRef = useRef<number | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const messagesRef = useLatestRef(messages);
  const sessionKeyRef = useLatestRef(sessionKey);
  const loadingRef = useLatestRef(loading);
  const langRef = useLatestRef(lang);
  const configIncompleteRef = useLatestRef(configIncomplete);
  const completedPilotRunIdsRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    const runStatus = api.pilot?.runStatus;
    if (typeof runStatus !== 'function') return;
    let active = true;
    void runStatus()
      .then((res) => {
        if (!active || !res?.ok) return;
        const candidate =
          res.activeRun ??
          res.run ??
          res.runs?.find((r) => isPilotRunActive(r.status)) ??
          null;
        if (candidate && isPilotRunActive(candidate.status)) {
          controls.rehydratePilotRun(candidate);
        }
      })
      .catch((err) => logIgnoredError('AiAssistantPanel.pilotRunStatus', err));
    return () => {
      active = false;
    };
  }, [api, controls.rehydratePilotRun]);

  useEffect(() => {
    if ((activePosture !== 'pilot' || isPrivateMode) && controls.pilotAgentMode) {
      controls.setPilotAgentMode(false);
    }
  }, [activePosture, isPrivateMode, controls.pilotAgentMode, controls.setPilotAgentMode]);

  useEffect(() => {
    if (controls.pilotRun) setSkillPilotRun(null);
  }, [controls.pilotRun]);

  useEffect(() => {
    const run = controls.pilotRun;
    if (!run || run.status !== 'completed') return;
    const answer = run.finalAnswer?.trim();
    if (!answer) return;
    const seen = completedPilotRunIdsRef.current;
    if (seen.has(run.runId)) return;
    seen.add(run.runId);
    if (seen.size > MAX_COMPLETED_PILOT_RUN_IDS) {
      const oldest = seen.values().next().value;
      if (oldest !== undefined) seen.delete(oldest);
    }
    setSessionMessages('normal', (prev) => [
      ...prev,
      {
        role: 'assistant',
        content: answer,
        timestamp: Date.now(),
        requestId: `pilot:${run.runId}`,
      },
    ]);
  }, [controls.pilotRun, setSessionMessages]);

  const handlers = useAiPanelSendHandlers({
    api,
    input,
    activeTab,
    activeTabId,
    activePosture,
    canUsePageContext,
    loading,
    configIncomplete,
    sessionKey,
    lang,
    attachments: vision.attachments,
    clearAttachments: vision.clearAttachments,
    pilotAgentMode: controls.pilotAgentMode,
    startingPilotRun: controls.startingPilotRun,
    startPilotRun: controls.startPilotRun,
    messagesRef,
    sessionKeyRef,
    isPrivateModeRef,
    activeTabIdRef,
    eligibleContextTabsRef,
    loadingRef,
    langRef,
    configIncompleteRef,
    setInput,
    setConfirmClear,
    setCopiedIdx,
    setSelectedContextTabIds,
    setSessionMessages,
    runChatRequest,
    runSummarizeRequest,
    showToast,
    t,
    tl,
  });

  const handleSendRef = useLatestRef(handlers.handleSend);
  const rewrite = useAiRewrite({
    api,
    langRef,
    configIncompleteRef,
    handleSendRef,
    showToast,
    t,
    tl,
  });

  useAiPanelHandoff({
    api,
    isPrivateModeRef,
    activeTabIdRef,
    eligibleContextTabsRef,
    loadingRef,
    configIncompleteRef,
    textareaRef,
    handleSendRef,
    setInput,
    setSelectedContextTabIds,
    openRewrite: rewrite.openRewrite,
    t,
  });

  useEffect(() => {
    setConfirmClear(false);
    setCopiedIdx(null);
    rewrite.resetRewrite();
    controls.setSwitcherOpen(false);
  }, [sessionKey, isPrivateMode, activeTabId, controls.setSwitcherOpen, rewrite.resetRewrite]);

  const handleMessagesScroll = useCallback(() => {
    const el = messagesContainerRef.current;
    if (!el) return;
    autoScrollPausedRef.current = el.scrollHeight - el.scrollTop - el.clientHeight > 40;
  }, [autoScrollPausedRef]);

  useEffect(() => {
    if (autoScrollPausedRef.current) return;
    if (scrollRafRef.current !== null) window.cancelAnimationFrame(scrollRafRef.current);
    scrollRafRef.current = window.requestAnimationFrame(() => {
      scrollRafRef.current = null;
      if (!autoScrollPausedRef.current && typeof bottomRef.current?.scrollIntoView === 'function') {
        const prefersReducedMotion =
          (typeof window.matchMedia === 'function' &&
            window.matchMedia('(prefers-reduced-motion: reduce)').matches) ||
          document.documentElement.classList.contains('eco-reduced-motion');
        bottomRef.current.scrollIntoView({
          behavior: loading || prefersReducedMotion ? 'auto' : 'smooth',
        });
      }
    });
    return () => {
      if (scrollRafRef.current !== null) {
        window.cancelAnimationFrame(scrollRafRef.current);
        scrollRafRef.current = null;
      }
    };
  }, [messages, loading, autoScrollPausedRef]);

  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${Math.min(120, Math.max(44, el.scrollHeight))}px`;
  }, [input]);

  const cb = useAiPanelViewCallbacks({
    api,
    activeTab,
    canUsePageContext,
    configIncomplete,
    isPrivateMode,
    sessionKey,
    textareaRef,
    skillPilotRun,
    controlsPilotRun: controls.pilotRun,
    openInternalPage,
    setSwitcherOpen: controls.setSwitcherOpen,
    setMemoryOpen: controls.setMemoryOpen,
    setRagOpen,
    setSkillsOpen,
    setConfirmClear,
    setErrorBanner,
    setStoppedNotice,
    setInput,
    setSkillPilotRun,
    setSessionMessages,
    handleStop,
    handleSend: handlers.handleSend,
    handleSummarize: handlers.handleSummarize,
    handleOpenLink: handlers.handleOpenLink,
    fetchOllamaModels: controls.fetchOllamaModels,
    handleSelectProvider: controls.handleSelectProvider,
    handleSelectModel: controls.handleSelectModel,
    handleTogglePosture: controls.handleTogglePosture,
    handleTidyTabs: controls.handleTidyTabs,
    handleDeleteMemory: controls.handleDeleteMemory,
    cancelPilotRun: controls.cancelPilotRun,
    dismissPilotRun: controls.dismissPilotRun,
    runRewrite: rewrite.handleRunRewrite,
    copyRewrite: rewrite.handleCopyRewrite,
    captureActiveTab: vision.captureActiveTab,
    addImageFiles: vision.addFiles,
    showToast,
    t,
    tl,
  });

  const displayedPilotRun = skillPilotRun ?? controls.pilotRun;
  const copyCodeLabel = t('markdown.copyCode');
  const copiedCodeLabel = t('markdown.copied');
  const copyLabel = t('ai.copy');
  const copiedLabel = t('ai.copied');
  const commonCopyLabel = t('common.copy');
  const regenerateLabel = t('ai.regenerate');

  return (
    <div className="h-full flex flex-col bg-tonal-surface-low text-chrome">
      <div className="px-3 py-2.5 border-b border-[var(--aether-border)] bg-tonal-surface-lowest/75 space-y-2 shrink-0">
        <AiPanelIdentityRow
          api={api}
          switcherRef={controls.switcherRef}
          switcherOpen={controls.switcherOpen}
          provider={provider}
          providerLabel={providerLabel}
          model={model}
          updatingModel={controls.updatingModel}
          ollamaModels={controls.ollamaModels}
          loadingModels={controls.loadingModels}
          modelsError={controls.modelsError}
          configIncomplete={configIncomplete}
          canUsePageContext={canUsePageContext}
          loading={loading}
          hasMessages={messages.length > 0}
          confirmClear={confirmClear}
          onToggleOpen={cb.handleToggleSwitcher}
          onRefreshModels={cb.handleRefreshModels}
          onSelectProvider={cb.handleSelectProviderCb}
          onSelectModel={cb.handleSelectModelCb}
          onOpenSettings={cb.handleOpenAiSettings}
          onVoiceTranscript={cb.handleVoiceTranscript}
          onSummarize={cb.handleSummarizeClick}
          onRequestClear={cb.handleRequestClear}
          showToast={showToast}
          t={t}
          tl={tl}
        />

        <AiPanelToolStrip
          activePosture={activePosture}
          updatingPosture={controls.updatingPosture}
          tidyingTabs={controls.tidyingTabs}
          loading={loading}
          configIncomplete={configIncomplete}
          ragOpen={ragOpen}
          skillsOpen={skillsOpen}
          memoryOpen={controls.memoryOpen}
          onTogglePosture={cb.handleTogglePostureCb}
          onTidyTabs={cb.handleTidyTabsCb}
          onCompareWork={handlers.handleCompareWork}
          onOpenWorkCanvas={cb.handleOpenWorkCanvas}
          onToggleRag={cb.handleToggleRag}
          onToggleSkills={cb.handleToggleSkills}
          onToggleMemory={cb.handleToggleMemory}
          t={t}
          tl={tl}
        />

        <AiPanelAlerts
          confirmClear={confirmClear}
          needsKey={needsKey}
          needsEndpoint={needsEndpoint}
          errorBanner={errorBanner}
          stoppedNotice={stoppedNotice}
          onConfirmClear={cb.handleConfirmClear}
          onCancelClear={cb.handleCancelClear}
          onOpenAiSettings={cb.handleOpenAiSettingsOnly}
          onDismissError={cb.handleDismissError}
          onDismissStopped={cb.handleDismissStopped}
          t={t}
        />

        <AiPanelDrawers
          api={api}
          isPrivateMode={isPrivateMode}
          activePosture={activePosture}
          activeTabId={activeTabId}
          activeTabTitle={activeTab?.title}
          ragOpen={ragOpen}
          skillsOpen={skillsOpen}
          memoryOpen={controls.memoryOpen}
          memories={controls.memories}
          loadingMemories={controls.loadingMemories}
          savingMemory={controls.savingMemory}
          includeMemory={effectiveIncludeMemory}
          rewriteState={rewrite.rewriteState}
          rewriteModes={rewrite.rewriteModes}
          configIncomplete={configIncomplete}
          copiedLabel={copiedLabel}
          copyLabel={commonCopyLabel}
          onCloseRag={cb.handleCloseRag}
          onCloseSkills={cb.handleCloseSkills}
          onCloseMemory={cb.handleCloseMemory}
          onQuoteInPrompt={cb.handleQuoteInPrompt}
          onOpenLink={cb.handleOpenLinkSafe}
          onSkillExecuted={cb.handleSkillExecuted}
          onChangeIncludeMemory={setIncludeMemory}
          onSaveMemory={controls.handleSaveMemory}
          onDeleteMemory={cb.handleDeleteMemoryCb}
          onDismissRewrite={rewrite.resetRewrite}
          onRunRewrite={cb.handleRunRewriteCb}
          onCopyRewrite={cb.handleCopyRewriteCb}
          showToast={showToast}
          t={t}
          tl={tl}
        />
      </div>

      <AiPanelMessagesArea
        messagesContainerRef={messagesContainerRef}
        bottomRef={bottomRef}
        messages={messages}
        starterChips={cb.starterChips}
        loading={loading}
        configIncomplete={configIncomplete}
        model={model}
        copiedIdx={copiedIdx}
        copyCodeLabel={copyCodeLabel}
        copiedCodeLabel={copiedCodeLabel}
        copyLabel={copyLabel}
        copiedLabel={copiedLabel}
        commonCopyLabel={commonCopyLabel}
        regenerateLabel={regenerateLabel}
        onScroll={handleMessagesScroll}
        onOpenLink={cb.handleOpenLinkSafe}
        onCopy={handlers.handleCopyMessage}
        onRegenerate={handlers.handleRegenerate}
        onStop={cb.handleStopClick}
        t={t}
      />

      {displayedPilotRun && (
        <div className="px-3 py-2 shrink-0 border-t border-[var(--aether-border)] bg-tonal-surface-low">
          <PilotRunTimeline
            run={displayedPilotRun}
            onCancel={cb.handleCancelPilotRun}
            onDismiss={cb.handleDismissPilotRun}
            tl={tl}
          />
        </div>
      )}

      <AiComposer
        textareaRef={textareaRef}
        input={input}
        onChangeInput={setInput}
        onSubmit={cb.handleSubmitForm}
        onStop={cb.handleStopClick}
        loading={loading}
        configIncomplete={configIncomplete}
        canUsePageContext={canUsePageContext}
        includeContext={includeContext}
        onChangeIncludeContext={setIncludeContext}
        activeHost={activeHost}
        eligibleContextTabs={eligibleContextTabs}
        selectedContextTabIds={selectedContextTabIds}
        onToggleContextTab={handlers.handleToggleContextTab}
        onRemoveContextTab={handlers.handleRemoveContextTab}
        isPrivateMode={isPrivateMode}
        activePosture={activePosture}
        pilotAgentMode={controls.pilotAgentMode}
        onChangePilotAgentMode={controls.setPilotAgentMode}
        pilotMaxSteps={controls.pilotMaxSteps}
        onChangePilotMaxSteps={controls.setPilotMaxSteps}
        attachments={vision.attachments}
        capturingTab={vision.capturing}
        canCaptureTab={isWebPage}
        onCaptureTab={cb.handleCaptureTabCb}
        onAddImageFiles={cb.handleAddImageFilesCb}
        onRemoveAttachment={vision.removeAttachment}
        t={t}
        tl={tl}
      />

      <div className="px-3 pb-2 pt-0.5 flex items-center justify-between gap-2 text-micro text-chrome-muted bg-tonal-surface-low shrink-0">
        <span
          data-testid="ai-persistence-indicator"
          className={`inline-flex items-center gap-1 min-w-0 truncate ${isPrivateMode ? 'text-status-warning-fg font-medium' : 'text-chrome-muted'}`}
        >
          {isPrivateMode ? (
            <EyeOff className="w-3 h-3 shrink-0" />
          ) : (
            <Database className="w-3 h-3 shrink-0 text-tonal-teal" />
          )}
          <span className="truncate">
            {isPrivateMode
              ? tl('ai.privateMemoryOnly', 'Private mode — not saved')
              : tl('ai.historyPersisted', 'History saved locally')}
          </span>
        </span>
        {activePosture === 'assist' && !loading && (
          <span className="text-micro text-chrome-muted shrink-0">{t('pilot.dormantBadge')}</span>
        )}
      </div>
    </div>
  );
};
