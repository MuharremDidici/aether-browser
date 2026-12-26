import React from 'react';
import type { WorkExpedition } from '@shared/types';
import { getHostname } from '../../../utils/format';
import { getStatusBadgeMeta } from './workCanvasUtils';

interface WorkExpeditionSidebarProps {
  activeExpedition: WorkExpedition | null;
  expeditions: WorkExpedition[];
  onSelectExpedition: (expeditionId: string) => void;
  tl: (key: string, fallback: string) => string;
}

export const WorkExpeditionSidebar: React.FC<WorkExpeditionSidebarProps> = ({
  activeExpedition,
  expeditions,
  onSelectExpedition,
  tl,
}) => (
  <aside className="space-y-4 min-w-0">
    <section className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-2.5">
      <h2 className="text-caption font-medium text-chrome-muted">
        {tl('work.stepLogTitle', 'Expedition Steps')}
      </h2>
      {!activeExpedition || activeExpedition.steps.length === 0 ? (
        <p className="text-caption text-chrome-muted">
          {tl('work.noStepsYet', 'No expedition steps recorded yet.')}
        </p>
      ) : (
        <ol className="max-h-64 overflow-y-auto space-y-1.5">
          {activeExpedition.steps.map((step) => (
            <li
              key={`${step.stepIndex}-${step.timestampUnix}`}
              className="px-2.5 py-2 rounded-ae-md bg-tonal-tile space-y-0.5 text-micro"
            >
              <div className="flex items-center gap-1.5 font-mono text-chrome-muted">
                <span className="font-semibold">#{step.stepIndex}</span>
                <span className="truncate text-chrome">{step.action}</span>
              </div>
              <p className="text-chrome-secondary break-words">{step.summary}</p>
              {step.targetUrl && (
                <div className="font-mono text-chrome-muted truncate">
                  {getHostname(step.targetUrl)}
                </div>
              )}
            </li>
          ))}
        </ol>
      )}
    </section>

    <section className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-2.5">
      <h2 className="text-caption font-medium text-chrome-muted">
        {tl('work.recentExpeditions', 'Recent Expeditions')}
      </h2>
      {expeditions.length === 0 ? (
        <p className="text-caption text-chrome-muted">
          {tl('work.noExpeditions', 'No expeditions yet.')}
        </p>
      ) : (
        <ul className="max-h-56 overflow-y-auto space-y-1.5">
          {expeditions.map((exp) => {
            const selected = exp.id === activeExpedition?.id;
            const badge = getStatusBadgeMeta(exp.status, tl);
            return (
              <li key={exp.id}>
                <button
                  type="button"
                  onClick={() => onSelectExpedition(exp.id)}
                  className={`w-full text-start px-2.5 py-2 rounded-ae-md transition-colors space-y-1 ${
                    selected
                      ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
                      : 'bg-tonal-tile hover:bg-tonal-surface'
                  }`}
                >
                  <div className="text-micro font-semibold text-chrome truncate">
                    {exp.goal}
                  </div>
                  <div className="flex items-center justify-between gap-2 text-micro">
                    <span className={`px-1.5 py-0.5 rounded-full font-medium leading-none ${badge.className}`}>
                      {badge.label}
                    </span>
                    <span className="font-mono tabular-nums text-chrome-muted">
                      {exp.stepsUsed}/{exp.maxSteps}
                    </span>
                  </div>
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  </aside>
);
