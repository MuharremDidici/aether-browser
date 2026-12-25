import { useCallback, useEffect, useMemo, useRef } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { AiImageAttachment, PilotRunState, Tab } from '@shared/types';
import { isSafeNavigationUrl } from '../../../utils/format';
import { fireAndForgetIpc } from '../../../utils/ipcHelpers';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import {
  AI_CHAT_STORAGE_KEY,
  LEGACY_AI_CHAT_STORAGE_KEY,
  type AiRewriteMode,
  type PanelChatMessage,
} from './aiChatUtils';
import type { AiProviderId } from './AiModelSwitcher';
import { isPilotRunActive } from './PilotRunTimeline';

interface UseAiPanelViewCallbacksArgs {
  api: AetherAPI;
  activeTab: Tab | null;
  canUsePageContext: boolean;
  configIncomplete: boolean;
  isPrivateMode: boolean;
  sessionKey: string;
  textareaRef: React.RefObject<HTMLTextAreaElement | null>;
  skillPilotRun: PilotRunState | null;
  controlsPilotRun: PilotRunState | null;
  openInternalPage: (page: string) => Promise<void> | void;
  setSwitcherOpen: React.Dispatch<React.SetStateAction<boolean>>;
  setMemoryOpen: React.Dispatch<React.SetStateAction<boolean>>;
  setRagOpen: React.Dispatch<React.SetStateAction<boolean>>;
  setSkillsOpen: React.Dispatch<React.SetStateAction<boolean>>;
  setConfirmClear: React.Dispatch<React.SetStateAction<boolean>>;
  setErrorBanner: (val: string | null) => void;
  setStoppedNotice: (val: boolean) => void;
  setInput: React.Dispatch<React.SetStateAction<string>>;
  setSkillPilotRun: React.Dispatch<React.SetStateAction<PilotRunState | null>>;
  setSessionMessages: (
    key: string,
    updater: PanelChatMessage[] | ((prev: PanelChatMessage[]) => PanelChatMessage[])
  ) => void;
  handleStop: (showNotice?: boolean) => void;
  handleSend: (
    e?: React.FormEvent,
    overrideText?: string,
    opts?: {
      includeContext?: boolean;
      contextTabIds?: readonly string[];
      includeMemory?: boolean;
      attachments?: AiImageAttachment[];
    }
  ) => Promise<void>;
  handleSummarize: () => Promise<void>;
  handleOpenLink: (url: string) => void;
  fetchOllamaModels: () => Promise<void>;
  handleSelectProvider: (p: AiProviderId) => Promise<void>;
  handleSelectModel: (m: string, p?: string) => Promise<void>;
  handleTogglePosture: (posture: 'assist' | 'pilot') => Promise<void>;
  handleTidyTabs: () => Promise<void>;
  handleDeleteMemory: (id: string) => Promise<void>;
  cancelPilotRun: () => Promise<void>;
  dismissPilotRun: () => void;
  runRewrite: (mode: AiRewriteMode) => Promise<void>;
  copyRewrite: () => Promise<void>;
  captureActiveTab: () => Promise<void>;
  addImageFiles: (files: readonly File[]) => Promise<void>;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
  tl: (key: string, fallback: string) => string;
}

export function useAiPanelViewCallbacks({
  api,
  activeTab,
  canUsePageContext,
  configIncomplete,
  isPrivateMode,
  sessionKey,
  textareaRef,
  skillPilotRun,
  controlsPilotRun,
  openInternalPage,
  setSwitcherOpen,
  setMemoryOpen,
  setRagOpen,
  setSkillsOpen,
  setConfirmClear,
  setErrorBanner,
  setStoppedNotice,
  setInput,
  setSkillPilotRun,
  setSessionMessages,
  handleStop,
  handleSend,
  handleSummarize,
  handleOpenLink,
  fetchOllamaModels,
  handleSelectProvider,
  handleSelectModel,
  handleTogglePosture,
  handleTidyTabs,
  handleDeleteMemory,
  cancelPilotRun,
  dismissPilotRun,
  runRewrite,
  copyRewrite,
  captureActiveTab,
  addImageFiles,
  showToast,
  t,
  tl,
}: UseAiPanelViewCallbacksArgs) {
  const focusRafRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (focusRafRef.current !== null) {
        window.cancelAnimationFrame(focusRafRef.current);
        focusRafRef.current = null;
      }
    };
  }, []);

  const scheduleFocusTextarea = useCallback(() => {
    if (focusRafRef.current !== null) window.cancelAnimationFrame(focusRafRef.current);
    focusRafRef.current = window.requestAnimationFrame(() => {
      focusRafRef.current = null;
      textareaRef.current?.focus();
    });
  }, [textareaRef]);

  const handleOpenLinkSafe = useCallback(
    (url: string) => {
      if (!isSafeNavigationUrl(url)) return;
      handleOpenLink(url);
    },
    [handleOpenLink]
  );

  const handleOpenAiSettings = useCallback(() => {
    setSwitcherOpen(false);
    void openInternalPage('settings?section=ai');
  }, [setSwitcherOpen, openInternalPage]);
  const handleToggleSwitcher = useCallback(
    () => setSwitcherOpen((prev) => !prev),
    [setSwitcherOpen]
  );
  const handleRefreshModels = useCallback(() => void fetchOllamaModels(), [fetchOllamaModels]);
  const handleSelectProviderCb = useCallback(
    (p: AiProviderId) => void handleSelectProvider(p),
    [handleSelectProvider]
  );
  const handleSelectModelCb = useCallback(
    (m: string, p?: string) => void handleSelectModel(m, p),
    [handleSelectModel]
  );
  const handleSummarizeClick = useCallback(() => void handleSummarize(), [handleSummarize]);
  const handleRequestClear = useCallback(() => setConfirmClear(true), [setConfirmClear]);
  const handleCancelClear = useCallback(() => setConfirmClear(false), [setConfirmClear]);
  const handleConfirmClear = useCallback(() => {
    handleStop(false);
    setSessionMessages(sessionKey, []);
    if (!isPrivateMode) {
      try {
        if (typeof localStorage !== 'undefined') localStorage.removeItem(AI_CHAT_STORAGE_KEY);
        if (typeof sessionStorage !== 'undefined') {
          sessionStorage.removeItem(LEGACY_AI_CHAT_STORAGE_KEY);
        }
      } catch (err) {
        logIgnoredError('AiAssistantPanel.clearStorage', err);
      }
    }
    setErrorBanner(null);
    setStoppedNotice(false);
    setConfirmClear(false);
  }, [handleStop, setSessionMessages, sessionKey, isPrivateMode, setErrorBanner, setStoppedNotice, setConfirmClear]);
  const handleOpenAiSettingsOnly = useCallback(
    () => void openInternalPage('settings?section=ai'),
    [openInternalPage]
  );
  const handleOpenWorkCanvas = useCallback(
    () => void openInternalPage('aether://work'),
    [openInternalPage]
  );
  const handleDismissError = useCallback(() => setErrorBanner(null), [setErrorBanner]);
  const handleDismissStopped = useCallback(() => setStoppedNotice(false), [setStoppedNotice]);
  const handleTogglePostureCb = useCallback(
    (posture: 'assist' | 'pilot') => void handleTogglePosture(posture),
    [handleTogglePosture]
  );
  const handleTidyTabsCb = useCallback(() => void handleTidyTabs(), [handleTidyTabs]);
  const handleToggleRag = useCallback(() => {
    setRagOpen((v) => !v);
    setSkillsOpen(false);
    setMemoryOpen(false);
  }, [setRagOpen, setSkillsOpen, setMemoryOpen]);
  const handleToggleSkills = useCallback(() => {
    setSkillsOpen((v) => !v);
    setRagOpen(false);
    setMemoryOpen(false);
  }, [setSkillsOpen, setRagOpen, setMemoryOpen]);
  const handleToggleMemory = useCallback(() => {
    setMemoryOpen((v) => !v);
    setSkillsOpen(false);
    setRagOpen(false);
  }, [setMemoryOpen, setSkillsOpen, setRagOpen]);
  const handleCloseRag = useCallback(() => setRagOpen(false), [setRagOpen]);
  const handleCloseSkills = useCallback(() => setSkillsOpen(false), [setSkillsOpen]);
  const handleCloseMemory = useCallback(() => setMemoryOpen(false), [setMemoryOpen]);
  const handleQuoteInPrompt = useCallback(
    (text: string) => {
      setInput((prev) => (prev.trim() ? `${prev.trimEnd()}\n\n${text}` : text));
      scheduleFocusTextarea();
    },
    [setInput, scheduleFocusTextarea]
  );
  const handleVoiceTranscript = useCallback(
    (text: string) => {
      setInput((prev) => (prev.trim() ? `${prev.trimEnd()} ${text}` : text));
      scheduleFocusTextarea();
    },
    [setInput, scheduleFocusTextarea]
  );
  const handleDeleteMemoryCb = useCallback(
    (id: string) => void handleDeleteMemory(id),
    [handleDeleteMemory]
  );
  const handleRunRewriteCb = useCallback((mode: AiRewriteMode) => void runRewrite(mode), [runRewrite]);
  const handleCopyRewriteCb = useCallback(() => void copyRewrite(), [copyRewrite]);
  const handleCaptureTabCb = useCallback(() => void captureActiveTab(), [captureActiveTab]);
  const handleAddImageFilesCb = useCallback(
    (files: File[]) => void addImageFiles(files),
    [addImageFiles]
  );
  const handleStopClick = useCallback(() => handleStop(), [handleStop]);
  const handleSubmitForm = useCallback((e?: React.FormEvent) => void handleSend(e), [handleSend]);

  const handleCancelPilotRun = useCallback(() => {
    if (skillPilotRun && (!controlsPilotRun || controlsPilotRun.runId !== skillPilotRun.runId)) {
      fireAndForgetIpc(api.pilot?.runCancel?.(skillPilotRun.runId), {
        label: 'AiAssistantPanel.cancelSkillPilotRun',
        notify: showToast,
        errorMessage: t('common.actionFailed'),
      });
      setSkillPilotRun((prev) =>
        prev && isPilotRunActive(prev.status) ? { ...prev, status: 'cancelled' } : prev
      );
      return;
    }
    void cancelPilotRun();
  }, [api, skillPilotRun, controlsPilotRun, cancelPilotRun, setSkillPilotRun, showToast, t]);

  const handleDismissPilotRun = useCallback(() => {
    setSkillPilotRun(null);
    dismissPilotRun();
  }, [setSkillPilotRun, dismissPilotRun]);

  const handleSkillExecuted = useCallback(
    (res: { kind?: 'expedition' | 'pilotRun'; run?: PilotRunState }) => {
      if (res.kind === 'expedition') {
        void openInternalPage('aether://work');
        showToast(tl('skills.runStartedExpedition', 'Opened Aether Work for skill expedition.'), 'success');
      } else if (res.kind === 'pilotRun' && res.run) {
        setSkillPilotRun(res.run);
        showToast(tl('skills.runStartedPilot', 'Skill run started.'), 'success');
      }
    },
    [openInternalPage, setSkillPilotRun, showToast, tl]
  );

  const starterChips = useMemo(
    () => [
      ...(canUsePageContext
        ? [
            { label: t('ai.summarizePage'), onClick: handleSummarizeClick, disabled: configIncomplete },
            {
              label: t('ai.starterBullets'),
              onClick: () =>
                void handleSend(
                  undefined,
                  t('ai.starterBulletsPrompt', { page: activeTab?.title || activeTab?.url || '' })
                ),
              disabled: configIncomplete,
            },
          ]
        : []),
      {
        label: t('ai.starterExplain'),
        onClick: () =>
          void handleSend(
            undefined,
            canUsePageContext ? t('ai.starterExplainPagePrompt') : t('ai.starterHelpPrompt')
          ),
        disabled: configIncomplete,
      },
    ],
    [canUsePageContext, t, handleSummarizeClick, configIncomplete, handleSend, activeTab?.title, activeTab?.url]
  );

  return {
    handleOpenLinkSafe,
    handleOpenAiSettings,
    handleToggleSwitcher,
    handleRefreshModels,
    handleSelectProviderCb,
    handleSelectModelCb,
    handleSummarizeClick,
    handleRequestClear,
    handleCancelClear,
    handleConfirmClear,
    handleOpenAiSettingsOnly,
    handleOpenWorkCanvas,
    handleDismissError,
    handleDismissStopped,
    handleTogglePostureCb,
    handleTidyTabsCb,
    handleToggleRag,
    handleToggleSkills,
    handleToggleMemory,
    handleCloseRag,
    handleCloseSkills,
    handleCloseMemory,
    handleQuoteInPrompt,
    handleVoiceTranscript,
    handleDeleteMemoryCb,
    handleRunRewriteCb,
    handleCopyRewriteCb,
    handleCaptureTabCb,
    handleAddImageFilesCb,
    handleStopClick,
    handleSubmitForm,
    handleCancelPilotRun,
    handleDismissPilotRun,
    handleSkillExecuted,
    starterChips,
  };
}
