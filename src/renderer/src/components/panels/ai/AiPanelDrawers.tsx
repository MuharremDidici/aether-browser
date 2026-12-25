import React from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { AiPosture, MemoryFact, PilotRunState } from '@shared/types';
import type { AiRewriteMode } from './aiChatUtils';
import { AiMemoryDrawer } from './AiMemoryDrawer';
import { AiRagCitationsDrawer } from './AiRagCitationsDrawer';
import { AiRewriteBar } from './AiRewriteBar';
import { AiSkillsDrawer } from './AiSkillsDrawer';

interface AiPanelDrawersProps {
  api: AetherAPI;
  isPrivateMode: boolean;
  activePosture: Exclude<AiPosture, 'pure'>;
  activeTabId: string | null;
  activeTabTitle?: string;
  ragOpen: boolean;
  skillsOpen: boolean;
  memoryOpen: boolean;
  memories: MemoryFact[];
  loadingMemories: boolean;
  savingMemory: boolean;
  includeMemory: boolean;
  rewriteState: React.ComponentProps<typeof AiRewriteBar>['state'] | null;
  rewriteModes: ReadonlyArray<{ id: AiRewriteMode; label: string }>;
  configIncomplete: boolean;
  copiedLabel: string;
  copyLabel: string;
  onCloseRag: () => void;
  onCloseSkills: () => void;
  onCloseMemory: () => void;
  onQuoteInPrompt: (text: string) => void;
  onOpenLink: (url: string) => void;
  onSkillExecuted: (res: { kind?: 'expedition' | 'pilotRun'; run?: PilotRunState }) => void;
  onChangeIncludeMemory: (checked: boolean) => void;
  onSaveMemory: (fact: {
    id?: string;
    key: string;
    value: string;
    tags?: string[];
  }) => Promise<boolean>;
  onDeleteMemory: (id: string) => void;
  onDismissRewrite: () => void;
  onRunRewrite: (mode: AiRewriteMode) => void;
  onCopyRewrite: () => void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
  tl: (key: string, fallback: string) => string;
}

export const AiPanelDrawers: React.FC<AiPanelDrawersProps> = ({
  api,
  isPrivateMode,
  activePosture,
  activeTabId,
  activeTabTitle,
  ragOpen,
  skillsOpen,
  memoryOpen,
  memories,
  loadingMemories,
  savingMemory,
  includeMemory,
  rewriteState,
  rewriteModes,
  configIncomplete,
  copiedLabel,
  copyLabel,
  onCloseRag,
  onCloseSkills,
  onCloseMemory,
  onQuoteInPrompt,
  onOpenLink,
  onSkillExecuted,
  onChangeIncludeMemory,
  onSaveMemory,
  onDeleteMemory,
  onDismissRewrite,
  onRunRewrite,
  onCopyRewrite,
  showToast,
  t,
  tl,
}) => (
  <>
    {ragOpen && (
      <AiRagCitationsDrawer
        api={api}
        isPrivateMode={isPrivateMode}
        onClose={onCloseRag}
        onQuoteInPrompt={onQuoteInPrompt}
        onOpenLink={onOpenLink}
        showToast={showToast}
        tl={tl}
      />
    )}

    {skillsOpen && (
      <AiSkillsDrawer
        api={api}
        activePosture={activePosture}
        activeTabId={activeTabId}
        activeTabTitle={activeTabTitle}
        onClose={onCloseSkills}
        onSkillExecuted={onSkillExecuted}
        showToast={showToast}
        tl={tl}
      />
    )}

    {memoryOpen && (
      <AiMemoryDrawer
        memories={memories}
        loadingMemories={loadingMemories}
        savingMemory={savingMemory}
        includeMemory={includeMemory}
        isPrivateMode={isPrivateMode}
        onChangeIncludeMemory={onChangeIncludeMemory}
        onClose={onCloseMemory}
        onSaveMemory={onSaveMemory}
        onDeleteMemory={onDeleteMemory}
        t={t}
        tl={tl}
      />
    )}

    {rewriteState && (
      <AiRewriteBar
        state={rewriteState}
        modes={rewriteModes}
        configIncomplete={configIncomplete}
        titleLabel={tl('ai.rewriteTitle', 'Rewrite Selection')}
        dismissLabel={t('common.dismiss')}
        rewritingLabel={tl('ai.rewriting', 'Rewriting...')}
        copiedLabel={copiedLabel}
        copyLabel={copyLabel}
        onDismiss={onDismissRewrite}
        onRunMode={onRunRewrite}
        onCopy={onCopyRewrite}
      />
    )}
  </>
);
