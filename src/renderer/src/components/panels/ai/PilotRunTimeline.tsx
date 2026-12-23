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

export type PilotRunStatus =
  | 'running'
  | 'paused-checkpoint'
  | 'completed'
  | 'budget-exhausted'
  | 'cancelled'
  | 'failed';

export type PilotStepRiskTier =
  | 0
  | 1
  | 2
  | 3
  | 'Tier0ReadOnly'
  | 'Tier1LowRisk'
  | 'Tier2MediumConfirm'
  | 'Tier3HardStop';

export interface PilotStepRecord {
  stepIndex: number;
  toolName?: string | null;
  riskTier: PilotStepRiskTier;
  summary: string;
  status: string;
  timestampMs: number;
}

export interface PilotRunState {
  runId: string;
  tabId: string;
  goal: string;
  stepsUsed: number;
  maxSteps: number;
  status: PilotRunStatus;
  steps: PilotStepRecord[];
  finalAnswer?: string | null;
  error?: string | null;
}

export interface PilotRunTimelineProps {
  run: PilotRunState;
  onCancel: () => void;
  onDismiss: () => void;
  tl: (key: string, fallback: string) => string;
}

export function isPilotRunActive(status: PilotRunStatus): boolean {
  return status === 'running' || status === 'paused-checkpoint';
}

function normalizeRiskTier(tier: PilotStepRiskTier): 0 | 1 | 2 | 3 {
  if (tier === 0 || tier === 'Tier0ReadOnly') return 0;
  if (tier === 1 || tier === 'Tier1LowRisk') return 1;
  if (tier === 2 || tier === 'Tier2MediumConfirm') return 2;
  return 3;
}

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
        className="rounded-r-lg bg-tonal-tile border border-[var(--aether-border)] shadow-[var(--aether-shadow-rest)] p-2.5 space-y-2 text-[11px] text-chrome"
      >
        <div className="flex items-start justify-between gap-2">
          <div className="flex items-start gap-1.5 min-w-0 flex-1">
            <Cpu
              aria-hidden="true"
              className="w-3.5 h-3.5 shrink-0 mt-0.5 text-[var(--aether-tonal-indigo)]"
            />
            <div className="min-w-0 flex-1 space-y-1">
              <div className="font-semibold text-[11px] text-chrome truncate" title={run.goal}>
                {run.goal}
              </div>
              <div className="flex items-center gap-1.5 flex-wrap">
                <span
                  data-testid="pilot-run-status"
                  className={`inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full text-[11px] font-semibold leading-none ${statusMeta.className}`}
                >
                  {run.status === 'running' && (
                    <Loader2
                      aria-hidden="true"
                      className="w-2.5 h-2.5 animate-spin motion-reduce:animate-none"
                    />
                  )}
                  <span>{statusMeta.label}</span>
                </span>
                <span className="font-mono tabular-nums text-[11px] text-chrome-muted">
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
                className="inline-flex items-center gap-1 px-2 py-0.5 rounded-[8px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[11px] font-semibold transition-opacity"
              >
                <Square aria-hidden="true" className="w-2.5 h-2.5 fill-current" />
                <span>{stopLabel}</span>
              </button>
            ) : (
              <button
                type="button"
                onClick={onDismiss}
                aria-label={dismissLabel}
                title={dismissLabel}
                className="inline-flex items-center justify-center w-6 h-6 rounded-[8px] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors"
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
              className="inline-flex items-center justify-center w-6 h-6 rounded-[8px] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors"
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
          className="h-1.5 w-full rounded-full bg-[var(--aether-tonal-surface)] overflow-hidden"
        >
          <div
            className="h-full w-full origin-left transition-transform duration-150"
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
            className="flex items-start gap-1.5 px-2 py-1.5 rounded-[8px] bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[var(--aether-warning-fg)] text-[11px] font-medium"
          >
            <ShieldAlert aria-hidden="true" className="w-3.5 h-3.5 shrink-0 mt-0.5" />
            <span>
              {tl('pilot.runCheckpointBanner', 'Awaiting approval in Checkpoint dialog')}
            </span>
          </div>
        )}

        {run.status === 'budget-exhausted' && (
          <div className="flex items-start gap-1.5 px-2 py-1.5 rounded-[8px] bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[var(--aether-warning-fg)] text-[11px]">
            <AlertTriangle aria-hidden="true" className="w-3.5 h-3.5 shrink-0 mt-0.5" />
            <span>
              {tl('pilot.runBudgetReached', 'Step budget reached before completion.')}
            </span>
          </div>
        )}

        {run.status === 'failed' && run.error && (
          <div className="flex items-start gap-1.5 px-2 py-1.5 rounded-[8px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[11px] break-words">
            <XCircle aria-hidden="true" className="w-3.5 h-3.5 shrink-0 mt-0.5" />
            <span>{run.error}</span>
          </div>
        )}

        {expanded && (
          <div id={stepsRegionId} className="pt-1 border-t border-[var(--aether-border)]">
            {run.steps.length === 0 ? (
              <p className="text-[11px] text-chrome-muted py-0.5">
                {active
                  ? tl('pilot.runWaitingStep', 'Waiting for first step…')
                  : tl('pilot.runNoSteps', 'No steps recorded.')}
              </p>
            ) : (
              <ol className="max-h-40 overflow-y-auto space-y-1">
                {run.steps.map((step) => {
                  const tier = normalizeRiskTier(step.riskTier);
                  return (
                    <li
                      key={`${step.stepIndex}-${step.timestampMs}`}
                      className="flex items-start gap-1.5 px-2 py-1.5 rounded-[8px] bg-[var(--aether-tonal-surface)]"
                    >
                      {renderStepIcon(step.status, tier)}
                      <div className="min-w-0 flex-1 space-y-0.5">
                        <div className="flex items-center gap-1 flex-wrap">
                          <span className="font-mono tabular-nums text-[11px] font-semibold text-chrome-muted shrink-0">
                            #{step.stepIndex}
                          </span>
                          {step.toolName && (
                            <span
                              title={step.toolName}
                              className="px-1.5 py-0.5 rounded-[6px] bg-tonal-tile border border-[var(--aether-border)] font-mono text-[11px] text-chrome truncate max-w-[120px] leading-none"
                            >
                              {step.toolName}
                            </span>
                          )}
                          <span
                            className={`px-1.5 py-0.5 rounded-full font-mono text-[11px] font-semibold leading-none shrink-0 ${getRiskTierBadgeClass(tier)}`}
                          >
                            T{tier}
                          </span>
                        </div>
                        <p className="text-[11px] text-chrome-secondary leading-snug break-words">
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
