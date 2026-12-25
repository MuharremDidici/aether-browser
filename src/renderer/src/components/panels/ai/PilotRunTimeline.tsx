import React, { useId, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Cpu,
  Loader2,
  ShieldAlert,
  Square,
  X,
  XCircle,
} from 'lucide-react';

import type { PilotRunState, PilotRunStatus, PilotStepRecord } from '@shared/types';

export type { PilotRunState, PilotRunStatus, PilotStepRecord };

type PilotStepRiskTier = PilotStepRecord['riskTier'];

interface PilotRunTimelineProps {
  run: PilotRunState;
  onCancel: () => void;
  onDismiss: () => void;
  tl: (key: string, fallback: string) => string;
}

export function isPilotRunActive(status: PilotRunStatus): boolean {
  return status === 'running' || status === 'paused-checkpoint';
}

function normalizeRiskTier(tier: PilotStepRiskTier): 0 | 1 | 2 | 3 {
  return tier;
}

const RISK_TIER_TOOLTIPS: Record<0 | 1 | 2 | 3, { key: string; fallback: string }> = {
  0: {
    key: 'pilot.riskTooltipT0',
    fallback: 'T0 · Read-only: inspects page metadata without modifying content.',
  },
  1: {
    key: 'pilot.riskTooltipT1',
    fallback: 'T1 · Low impact: safe reversible UI or navigation action.',
  },
  2: {
    key: 'pilot.riskTooltipT2',
    fallback: 'T2 · Sensitive: interacts with forms or site state; checkpoint may apply.',
  },
  3: {
    key: 'pilot.riskTooltipT3',
    fallback: 'T3 · Critical: high-risk action blocked without explicit approval.',
  },
};

function getRiskTierBadgeClass(tier: 0 | 1 | 2 | 3): string {
  switch (tier) {
    case 0:
      return 'bg-[var(--aether-tonal-surface)] text-chrome-muted border border-[var(--aether-border)]';
    case 1:
      return 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] border border-transparent';
    case 2:
      return 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] border border-[var(--aether-warning-border)]';
    case 3:
      return 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] border border-[var(--aether-danger-border)]';
  }
}

function getStatusPillMeta(
  status: PilotRunStatus,
  tl: (key: string, fallback: string) => string
): { label: string; className: string; barColor: string } {
  switch (status) {
    case 'running':
      return {
        label: tl('pilot.runStatusRunning', 'Running'),
        className: 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] border border-transparent',
        barColor: 'var(--aether-tonal-indigo)',
      };
    case 'paused-checkpoint':
      return {
        label: tl('pilot.runStatusPausedCheckpoint', 'Paused'),
        className: 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] border border-[var(--aether-warning-border)]',
        barColor: 'var(--aether-warning-fg)',
      };
    case 'completed':
      return {
        label: tl('pilot.runStatusCompleted', 'Completed'),
        className: 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] border border-transparent',
        barColor: 'var(--aether-tonal-teal)',
      };
    case 'budget-exhausted':
      return {
        label: tl('pilot.runStatusBudgetExhausted', 'Budget reached'),
        className: 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] border border-[var(--aether-warning-border)]',
        barColor: 'var(--aether-warning-fg)',
      };
    case 'cancelled':
      return {
        label: tl('pilot.runStatusCancelled', 'Cancelled'),
        className: 'bg-[var(--aether-tonal-surface)] text-chrome-muted border border-[var(--aether-border)]',
        barColor: 'var(--aether-text-muted)',
      };
    case 'failed':
      return {
        label: tl('pilot.runStatusFailed', 'Failed'),
        className: 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] border border-[var(--aether-danger-border)]',
        barColor: 'var(--aether-danger-fg)',
      };
  }
}

function renderStepIcon(stepStatus: string, tier: 0 | 1 | 2 | 3): React.ReactNode {
  const normalized = stepStatus.trim().toLowerCase();
  if (normalized === 'running' || normalized === 'pending' || normalized === 'in-progress') {
    return (
      <Loader2
        aria-hidden="true"
        className="w-3 h-3 shrink-0 mt-0.5 animate-spin motion-reduce:animate-none text-[var(--aether-tonal-indigo)]"
      />
    );
  }
  if (
    normalized === 'paused' ||
    normalized === 'paused-checkpoint' ||
    normalized === 'checkpoint' ||
    normalized === 'awaiting-approval'
  ) {
    return (
      <ShieldAlert
        aria-hidden="true"
        className="w-3 h-3 shrink-0 mt-0.5 text-[var(--aether-warning-fg)]"
      />
    );
  }
  if (
    normalized === 'warning' ||
    normalized === 'blocked' ||
    normalized === 'denied' ||
    normalized === 'budget-exhausted'
  ) {
    return (
      <AlertTriangle
        aria-hidden="true"
        className="w-3 h-3 shrink-0 mt-0.5 text-[var(--aether-warning-fg)]"
      />
    );
  }
  if (
    normalized === 'failed' ||
    normalized === 'error' ||
    normalized === 'cancelled' ||
    normalized === 'rejected'
  ) {
    return (
      <XCircle
        aria-hidden="true"
        className="w-3 h-3 shrink-0 mt-0.5 text-[var(--aether-danger-fg)]"
      />
    );
  }
  if (tier === 3) {
    return (
      <ShieldAlert
        aria-hidden="true"
        className="w-3 h-3 shrink-0 mt-0.5 text-[var(--aether-tonal-teal)]"
      />
    );
  }
  return (
    <CheckCircle2
      aria-hidden="true"
      className="w-3 h-3 shrink-0 mt-0.5 text-[var(--aether-tonal-teal)]"
    />
  );
}

export const PilotRunTimeline: React.FC<PilotRunTimelineProps> = React.memo(
  ({ run, onCancel, onDismiss, tl }) => {
    const [expanded, setExpanded] = useState(true);
    const stepsRegionId = useId();

    const active = isPilotRunActive(run.status);
    const statusMeta = getStatusPillMeta(run.status, tl);
    const safeMaxSteps = Math.max(1, run.maxSteps || 1);
    const clampedUsed = Math.max(0, Math.min(run.stepsUsed, safeMaxSteps));
    const progressRatio = clampedUsed / safeMaxSteps;
    const stopLabel = tl('pilot.runStop', 'Stop');
    const dismissLabel = tl('pilot.runDismiss', 'Dismiss');
    const toggleStepsLabel = expanded
      ? tl('pilot.runCollapseSteps', 'Hide steps')
      : tl('pilot.runExpandSteps', 'Show steps');

    return (
      <section
        data-testid="pilot-run-timeline"
        aria-label={tl('pilot.runTimelineLabel', 'Pilot agent run timeline')}
        className="rounded-ae-lg bg-tonal-tile border border-[var(--aether-border)] shadow-ae-rest p-2.5 space-y-2 text-caption text-chrome"
      >
        <div className="flex items-start justify-between gap-2">
          <div className="flex items-start gap-1.5 min-w-0 flex-1">
            <Cpu
              aria-hidden="true"
              className="w-3.5 h-3.5 shrink-0 mt-0.5 text-tonal-indigo"
            />
            <div className="min-w-0 flex-1 space-y-1">
              <div className="font-semibold text-caption text-chrome truncate" title={run.goal}>
                {run.goal}
              </div>
              <div className="flex items-center gap-1.5 flex-wrap">
                <span
                  role="status"
                  data-testid="pilot-run-status"
                  className={`inline-flex items-center gap-1 px-1.5 py-0.5 rounded-ae-sm text-micro font-semibold leading-none ${statusMeta.className}`}
                >
                  {run.status === 'running' && (
                    <Loader2
                      aria-hidden="true"
                      className="w-3 h-3 animate-spin motion-reduce:animate-none"
                    />
                  )}
                  <span>{statusMeta.label}</span>
                </span>
                <span className="font-mono tabular-nums text-micro text-chrome-muted">
                  {run.stepsUsed} / {run.maxSteps}
                </span>
              </div>
            </div>
          </div>

          <div className="flex items-center gap-1 shrink-0">
            {active ? (
              <button
                type="button"
                onClick={onCancel}
                aria-label={stopLabel}
                title={stopLabel}
                className="inline-flex items-center gap-1 min-h-6 px-2 py-0.5 rounded-ae-sm bg-status-danger-bg border border-status-danger-border text-status-danger-fg hover:opacity-90 text-caption font-semibold transition-opacity"
              >
                <Square aria-hidden="true" className="w-3 h-3 fill-current" />
                <span>{stopLabel}</span>
              </button>
            ) : (
              <button
                type="button"
                onClick={onDismiss}
                aria-label={dismissLabel}
                title={dismissLabel}
                className="inline-flex items-center justify-center w-6 h-6 rounded-ae-sm text-chrome-muted hover:text-chrome hover:bg-tonal-surface transition-colors"
              >
                <X aria-hidden="true" className="w-3.5 h-3.5" />
              </button>
            )}
            <button
              type="button"
              aria-expanded={expanded}
              aria-controls={stepsRegionId}
              aria-label={toggleStepsLabel}
              title={toggleStepsLabel}
              onClick={() => setExpanded((prev) => !prev)}
              className="inline-flex items-center justify-center w-6 h-6 rounded-ae-sm text-chrome-muted hover:text-chrome hover:bg-tonal-surface transition-colors"
            >
              {expanded ? (
                <ChevronUp aria-hidden="true" className="w-3.5 h-3.5" />
              ) : (
                <ChevronDown aria-hidden="true" className="w-3.5 h-3.5" />
              )}
            </button>
          </div>
        </div>

        <div
          role="progressbar"
          aria-label={tl('pilot.runStepProgress', 'Pilot step progress')}
          aria-valuemin={0}
          aria-valuemax={safeMaxSteps}
          aria-valuenow={clampedUsed}
          className="h-1.5 w-full rounded-ae-pill bg-tonal-surface overflow-hidden"
        >
          <div
            className="h-full w-full origin-left rtl:origin-right transition-transform duration-ae-state"
            style={{
              backgroundColor: statusMeta.barColor,
              transform: `scaleX(${progressRatio})`,
            }}
          />
        </div>

        {run.status === 'paused-checkpoint' && (
          <div
            role="status"
            data-testid="pilot-checkpoint-banner"
            className="flex items-start gap-1.5 px-2 py-1.5 rounded-ae-sm bg-status-warning-bg border border-status-warning-border text-status-warning-fg text-caption font-medium"
          >
            <ShieldAlert aria-hidden="true" className="w-3.5 h-3.5 shrink-0 mt-0.5" />
            <span>
              {tl('pilot.runCheckpointBanner', 'Awaiting approval in Checkpoint dialog')}
            </span>
          </div>
        )}

        {run.status === 'budget-exhausted' && (
          <div
            role="status"
            className="flex items-start gap-1.5 px-2 py-1.5 rounded-ae-sm bg-status-warning-bg border border-status-warning-border text-status-warning-fg text-caption"
          >
            <AlertTriangle aria-hidden="true" className="w-3.5 h-3.5 shrink-0 mt-0.5" />
            <span>
              {tl('pilot.runBudgetReached', 'Step budget reached before completion.')}
            </span>
          </div>
        )}

        {run.status === 'failed' && run.error && (
          <div
            role="alert"
            className="flex items-start gap-1.5 px-2 py-1.5 rounded-ae-sm bg-status-danger-bg border border-status-danger-border text-status-danger-fg text-caption break-words"
          >
            <XCircle aria-hidden="true" className="w-3.5 h-3.5 shrink-0 mt-0.5" />
            <span>{run.error}</span>
          </div>
        )}

        {expanded && (
          <div id={stepsRegionId} className="pt-1 border-t border-[var(--aether-border)]">
            {run.steps.length === 0 ? (
              <p className="text-caption text-chrome-muted py-0.5">
                {active
                  ? tl('pilot.runWaitingStep', 'Waiting for first step…')
                  : tl('pilot.runNoSteps', 'No steps recorded.')}
              </p>
            ) : (
              <ol className="max-h-40 overflow-y-auto space-y-1">
                {run.steps.map((step) => {
                  const tier = normalizeRiskTier(step.riskTier);
                  const tierTipMeta = RISK_TIER_TOOLTIPS[tier];
                  const tierTip = tl(tierTipMeta.key, tierTipMeta.fallback);
                  return (
                    <li
                      key={`${step.stepIndex}-${step.timestampMs}`}
                      className="flex items-start gap-1.5 px-2 py-1.5 rounded-ae-sm bg-tonal-surface"
                    >
                      {renderStepIcon(step.status, tier)}
                      <div className="min-w-0 flex-1 space-y-0.5">
                        <div className="flex items-center gap-1 flex-wrap">
                          <span className="font-mono tabular-nums text-micro font-semibold text-chrome-muted shrink-0">
                            #{step.stepIndex}
                          </span>
                          {step.toolName && (
                            <span
                              title={step.toolName}
                              className="px-1.5 py-0.5 rounded-ae-xs bg-tonal-tile border border-[var(--aether-border)] font-mono text-micro text-chrome truncate max-w-[120px] leading-none"
                            >
                              {step.toolName}
                            </span>
                          )}
                          <span
                            title={tierTip}
                            aria-label={tierTip}
                            className={`px-1.5 py-0.5 rounded-ae-sm font-mono text-micro font-semibold leading-none shrink-0 ${getRiskTierBadgeClass(tier)}`}
                          >
                            T{tier}
                          </span>
                        </div>
                        <p className="text-caption text-chrome-secondary leading-snug break-words">
                          {step.summary}
                        </p>
                      </div>
                    </li>
                  );
                })}
              </ol>
            )}
          </div>
        )}
      </section>
    );
  }
);
PilotRunTimeline.displayName = 'PilotRunTimeline';
