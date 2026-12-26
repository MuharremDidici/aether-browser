import type { ScheduledTaskStatus } from '@shared/types';

export const VOICE_MODEL_OPTIONS = [
  { id: 'ggml-tiny.bin', langType: 'multilingual' },
  { id: 'ggml-tiny.en.bin', langType: 'english' },
  { id: 'ggml-base.bin', langType: 'multilingual' },
  { id: 'ggml-base.en.bin', langType: 'english' },
  { id: 'ggml-small.bin', langType: 'multilingual' },
  { id: 'ggml-small.en.bin', langType: 'english' },
] as const;

export const TASK_STATUS_STYLE: Record<ScheduledTaskStatus, [string, string, string]> = {
  running: ['tasks.statusRunning', 'Running', 'bg-tonal-indigo text-tonal-on-indigo'],
  'paused-checkpoint': [
    'tasks.statusPausedCheckpoint',
    'Checkpoint',
    'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] border border-[var(--aether-warning-border)]',
  ],
  completed: ['tasks.statusCompleted', 'Completed', 'bg-tonal-teal-soft text-tonal-on-teal-soft'],
  'budget-exhausted': [
    'tasks.statusBudgetExhausted',
    'Budget Reached',
    'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] border border-[var(--aether-warning-border)]',
  ],
  failed: [
    'tasks.statusFailed',
    'Failed',
    'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] border border-[var(--aether-danger-border)]',
  ],
  paused: ['tasks.statusPaused', 'Paused', 'bg-tonal-tile text-chrome-muted border border-chrome'],
  idle: [
    'tasks.statusIdle',
    'Idle',
    'bg-tonal-tile text-chrome-secondary border border-chrome',
  ],
};

export const MAX_WAV_BYTES = 10 * 1024 * 1024;

export function arrayBufferToBase64(buffer: ArrayBuffer): string {
  const bytes = new Uint8Array(buffer);
  const chunkSize = 0x8000;
  const parts: string[] = [];
  for (let i = 0; i < bytes.length; i += chunkSize) {
    parts.push(String.fromCharCode(...bytes.subarray(i, i + chunkSize)));
  }
  return btoa(parts.join(''));
}

export const INPUT_CLS = 'aether-input w-full px-2.5 py-1.5 text-caption';
export const SHIELD_BADGE_CLS = 'aether-badge bg-tonal-teal-soft text-tonal-on-teal-soft';
