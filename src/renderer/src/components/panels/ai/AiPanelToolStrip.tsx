import React from 'react';
import { BookOpen, Columns2, Compass, Layers, Search, Workflow } from 'lucide-react';
import type { AiPosture } from '@shared/types';

export interface AiPanelToolStripProps {
  activePosture: Exclude<AiPosture, 'pure'>;
  updatingPosture: boolean;
  tidyingTabs: boolean;
  loading: boolean;
  configIncomplete: boolean;
  ragOpen: boolean;
  skillsOpen: boolean;
  memoryOpen: boolean;
  onTogglePosture: (posture: Exclude<AiPosture, 'pure'>) => void;
  onTidyTabs: () => void;
  onCompareWork: () => void;
  onOpenWorkCanvas: () => void;
  onToggleRag: () => void;
  onToggleSkills: () => void;
  onToggleMemory: () => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
  tl: (key: string, fallback: string) => string;
}

export const AiPanelToolStrip: React.FC<AiPanelToolStripProps> = ({
  activePosture,
  updatingPosture,
  tidyingTabs,
  loading,
  configIncomplete,
  ragOpen,
  skillsOpen,
  memoryOpen,
  onTogglePosture,
  onTidyTabs,
  onCompareWork,
  onOpenWorkCanvas,
  onToggleRag,
  onToggleSkills,
  onToggleMemory,
  t,
  tl,
}) => (
  <div className="flex items-center gap-2 min-w-0">
    <div
      role="group"
      aria-label={t('pilot.postureLabel')}
      className="inline-flex items-center p-0.5 rounded-ae-md bg-tonal-tile shadow-ae-rest shrink-0 text-micro"
    >
      <button
        type="button"
        aria-pressed={activePosture === 'assist'}
        disabled={updatingPosture}
        onClick={() => onTogglePosture('assist')}
        className={`px-2 py-1 rounded-ae-sm font-semibold transition-colors whitespace-nowrap ${
          activePosture === 'assist'
            ? 'bg-tonal-indigo text-tonal-on-indigo'
            : 'text-chrome-muted hover:text-chrome'
        }`}
      >
        {t('ai.postureAssist')}
      </button>
      <button
        type="button"
        aria-pressed={activePosture === 'pilot'}
        disabled={updatingPosture}
        onClick={() => onTogglePosture('pilot')}
        className={`px-2 py-1 rounded-ae-sm font-semibold transition-colors whitespace-nowrap ${
          activePosture === 'pilot'
            ? 'bg-tonal-indigo text-tonal-on-indigo'
            : 'text-chrome-muted hover:text-chrome'
        }`}
      >
        {t('ai.posturePilot')}
      </button>
    </div>
    <div className="flex items-center gap-0.5 overflow-x-auto no-scrollbar min-w-0 flex-1">
      <button
        type="button"
        disabled={tidyingTabs}
        onClick={onTidyTabs}
        className="inline-flex items-center gap-1 px-2 py-1 rounded-ae-md hover:bg-tonal-surface text-micro font-medium text-chrome-secondary hover:text-chrome whitespace-nowrap shrink-0 transition-colors disabled:opacity-50"
      >
        <Layers className="w-3 h-3 text-tonal-teal shrink-0" />
        <span>{t('pilot.tidyTabs')}</span>
      </button>
      <button
        type="button"
        disabled={loading || configIncomplete}
        onClick={onCompareWork}
        className="inline-flex items-center gap-1 px-2 py-1 rounded-ae-md hover:bg-tonal-surface text-micro font-medium text-chrome-secondary hover:text-chrome whitespace-nowrap shrink-0 transition-colors disabled:opacity-45"
      >
        <Columns2 className="w-3 h-3 text-tonal-indigo shrink-0" />
        <span>{t('ai.workLabel')}</span>
      </button>
      <button
        type="button"
        onClick={onOpenWorkCanvas}
        title={tl('work.openCanvasTitle', 'Open Aether Work Canvas')}
        aria-label={tl('work.openCanvasTitle', 'Open Aether Work Canvas')}
        className="inline-flex items-center gap-1 px-2 py-1 rounded-ae-md hover:bg-tonal-surface text-micro font-medium text-chrome-secondary hover:text-chrome whitespace-nowrap shrink-0 transition-colors"
      >
        <Compass className="w-3 h-3 text-tonal-teal shrink-0" />
        <span>{tl('work.openCanvas', 'Canvas')}</span>
      </button>
      <button
        type="button"
        aria-expanded={ragOpen}
        onClick={onToggleRag}
        className={`inline-flex items-center gap-1 px-2 py-1 rounded-ae-md text-micro font-medium whitespace-nowrap shrink-0 transition-colors ${
          ragOpen
            ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
            : 'text-chrome-secondary hover:text-chrome hover:bg-tonal-surface'
        }`}
      >
        <Search className="w-3 h-3 shrink-0" />
        <span>{tl('rag.chipLabel', 'RAG')}</span>
      </button>
      <button
        type="button"
        aria-expanded={skillsOpen}
        onClick={onToggleSkills}
        className={`inline-flex items-center gap-1 px-2 py-1 rounded-ae-md text-micro font-medium whitespace-nowrap shrink-0 transition-colors ${
          skillsOpen
            ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
            : 'text-chrome-secondary hover:text-chrome hover:bg-tonal-surface'
        }`}
      >
        <Workflow className="w-3 h-3 shrink-0" />
        <span>{tl('skills.title', 'Skills')}</span>
      </button>
      <button
        type="button"
        aria-expanded={memoryOpen}
        onClick={onToggleMemory}
        className={`inline-flex items-center gap-1 px-2 py-1 rounded-ae-md text-micro font-medium whitespace-nowrap shrink-0 transition-colors ${
          memoryOpen
            ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
            : 'text-chrome-secondary hover:text-chrome hover:bg-tonal-surface'
        }`}
      >
        <BookOpen className="w-3 h-3 shrink-0" />
        <span>{t('pilot.memoryTitle')}</span>
      </button>
    </div>
  </div>
);
