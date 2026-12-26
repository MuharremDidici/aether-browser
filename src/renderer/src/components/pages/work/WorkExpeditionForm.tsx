import React from 'react';
import { EyeOff, Loader2, Play, Shield } from 'lucide-react';
import type { Tab, Workspace } from '@shared/types';
import { getHostname } from '../../../utils/format';
import { Checkbox } from '../../Checkbox';

interface WorkExpeditionFormProps {
  goal: string;
  maxSteps: 4 | 8 | 12;
  starting: boolean;
  eligibleTabs: Tab[];
  selectedTabIds: string[];
  workspaceMap: Map<string, Workspace>;
  onGoalChange: (value: string) => void;
  onMaxStepsChange: (steps: 4 | 8 | 12) => void;
  onToggleTab: (tabId: string, checked: boolean) => void;
  onSubmit: (e: React.FormEvent) => void;
  tl: (key: string, fallback: string) => string;
}

export const WorkExpeditionForm: React.FC<WorkExpeditionFormProps> = ({
  goal,
  maxSteps,
  starting,
  eligibleTabs,
  selectedTabIds,
  workspaceMap,
  onGoalChange,
  onMaxStepsChange,
  onToggleTab,
  onSubmit,
  tl,
}) => (
  <form
    onSubmit={onSubmit}
    className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-3.5"
  >
    <div className="grid grid-cols-1 lg:grid-cols-[1fr_auto] gap-3 items-end">
      <label className="block space-y-1">
        <span className="text-caption font-medium text-chrome-muted">
          {tl('work.goalLabel', 'Research Goal')}
        </span>
        <input
          type="text"
          value={goal}
          maxLength={500}
          onChange={(e) => onGoalChange(e.target.value)}
          placeholder={tl(
            'work.goalPlaceholder',
            'Compare pricing, features, and limits across selected tabs…'
          )}
          className="aether-input text-caption"
        />
      </label>

      <div className="flex items-end gap-2">
        <label className="space-y-1">
          <span className="block text-caption font-medium text-chrome-muted">
            {tl('work.budgetLabel', 'Step Budget')}
          </span>
          <select
            aria-label={tl('work.budgetLabel', 'Step Budget')}
            value={maxSteps}
            onChange={(e) => onMaxStepsChange(Number(e.target.value) as 4 | 8 | 12)}
            className="px-2.5 py-2 rounded-ae-md bg-tonal-tile shadow-ae-rest font-mono tabular-nums text-caption text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
          >
            {([4, 8, 12] as const).map((budget) => (
              <option key={budget} value={budget}>
                {budget} {tl('work.stepsUnit', 'steps')}
              </option>
            ))}
          </select>
        </label>

        <button
          type="submit"
          disabled={starting}
          className="aether-btn-primary px-4 py-2 shrink-0"
        >
          {starting ? (
            <Loader2 aria-hidden="true" className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
          ) : (
            <Play aria-hidden="true" className="w-3.5 h-3.5 fill-current" />
          )}
          <span>
            {starting
              ? tl('work.startingExpedition', 'Starting…')
              : tl('work.startExpedition', 'Start Expedition')}
          </span>
        </button>
      </div>
    </div>

    <div className="space-y-1.5">
      <div className="flex items-center justify-between text-caption text-chrome-muted">
        <span className="font-medium">
          {tl('work.selectTabsLabel', 'Source Tabs')}
        </span>
        <span className="font-mono tabular-nums">
          {selectedTabIds.length} {tl('work.selectedTabsCount', 'selected')}
        </span>
      </div>
      {eligibleTabs.length === 0 ? (
        <p className="text-caption text-chrome-muted py-1">
          {tl('work.noEligibleTabs', 'Open one or more web pages to start an expedition.')}
        </p>
      ) : (
        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-1.5 max-h-40 overflow-y-auto pe-1">
          {eligibleTabs.map((tab) => {
            const ws = workspaceMap.get(tab.workspaceId);
            const isPrivate = Boolean(tab.isPrivate || ws?.isPrivate);
            const isStrict = Boolean(ws?.strictIsolation);
            const host = getHostname(tab.url);
            const title = tab.title?.trim() || host || tab.url;
            return (
              <div
                key={tab.id}
                className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-ae-md bg-tonal-tile shadow-ae-rest"
              >
                <Checkbox
                  checked={selectedTabIds.includes(tab.id)}
                  onChange={(checked) => onToggleTab(tab.id, checked)}
                  label={
                    <span className="min-w-0 block">
                      <span className="block text-micro font-medium text-chrome truncate">
                        {title}
                      </span>
                      <span className="block text-micro font-mono text-chrome-muted truncate">
                        {host}
                      </span>
                    </span>
                  }
                />
                <div className="flex items-center gap-1 shrink-0">
                  {isPrivate && (
                    <span className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded-full bg-status-warning-bg text-micro font-medium text-status-warning-fg">
                      <EyeOff aria-hidden="true" className="w-2.5 h-2.5" />
                      <span>{tl('work.privateBadge', 'Private')}</span>
                    </span>
                  )}
                  {isStrict && (
                    <span className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded-full bg-tonal-teal-soft text-tonal-on-teal-soft text-micro font-medium">
                      <Shield aria-hidden="true" className="w-2.5 h-2.5" />
                      <span>{tl('work.strictBadge', 'Strict')}</span>
                    </span>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  </form>
);
