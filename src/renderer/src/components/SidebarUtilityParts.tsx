import React from 'react';
import { Bot, Cpu, Settings, ShieldOff } from 'lucide-react';
import type { AiPosture } from '@shared/types';

export const SidebarRailButton: React.FC<{
  title: string;
  active: boolean;
  accentTone?: 'accent' | 'emerald';
  onClick: () => void;
  children: React.ReactNode;
}> = ({ title, active, accentTone = 'accent', onClick, children }) => (
  <button
    type="button"
    title={title}
    aria-label={title}
    aria-pressed={active}
    onClick={onClick}
    className={`relative w-8 h-8 rounded-ae-md flex items-center justify-center transition-[background-color,color,opacity] duration-ae-micro ease-ae-out ${
      active
        ? accentTone === 'emerald'
          ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shadow-ae-rest'
          : 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shadow-ae-rest'
        : accentTone === 'emerald'
          ? 'text-[var(--aether-tonal-teal)] hover:bg-[var(--aether-tonal-surface)]'
          : 'text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
    }`}
  >
    {active && (
      <span
        aria-hidden="true"
        className={`absolute -end-[6px] top-1/2 -translate-y-1/2 w-[3px] h-4 rounded-s-full ${
          accentTone === 'emerald' ? 'bg-[var(--aether-tonal-teal)]' : 'bg-[var(--aether-tonal-indigo)]'
        }`}
      />
    )}
    {children}
  </button>
);

export const PureAiDormantState: React.FC<{
  tl: (key: string, fallback: string) => string;
  busyPosture: Exclude<AiPosture, 'pure'> | null;
  onEnablePosture: (mode: Exclude<AiPosture, 'pure'>) => void;
  onOpenSettings: () => void;
}> = ({ tl, busyPosture, onEnablePosture, onOpenSettings }) => {
  const heading = tl('ai.pureDormantTitle', 'Pure Mode — AI is Dormant');
  const description = tl(
    'ai.pureDormantDesc',
    'AI is dormant in Pure mode (0 threads, 0 RAM, 0 network sockets). Switch to Assist or Pilot to continue.'
  );

  return (
    <div
      role="region"
      aria-label={heading}
      data-ai-dormant="true"
      className="flex-1 min-h-0 flex flex-col items-center justify-center p-5 text-center gap-4 overflow-y-auto"
    >
      <div className="w-11 h-11 rounded-ae-xl bg-[var(--aether-tonal-surface)] border border-[var(--aether-border)] shadow-ae-rest flex items-center justify-center text-chrome-muted shrink-0">
        <ShieldOff className="w-5 h-5" />
      </div>

      <div className="flex flex-col gap-1.5 max-w-[260px]">
        <h2 className="text-body font-semibold text-chrome">{heading}</h2>
        <p className="text-caption text-chrome-muted leading-relaxed">{description}</p>
      </div>

      <div className="w-full max-w-[260px] flex flex-col gap-2">
        <button
          type="button"
          data-ai-posture="assist"
          disabled={busyPosture !== null}
          onClick={() => onEnablePosture('assist')}
          className="w-full flex items-center gap-2.5 p-3 rounded-ae-lg bg-tonal-tile border border-[var(--aether-border)] hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-start transition-colors disabled:opacity-60 disabled:cursor-not-allowed"
        >
          <Bot className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
          <div className="min-w-0">
            <div className="text-caption font-semibold text-chrome">
              {tl('ai.switchToAssist', 'Switch to Assist')}
            </div>
            <div className="text-micro text-chrome-muted leading-snug">
              {tl('ai.switchToAssistDesc', 'On-demand chat & summaries')}
            </div>
          </div>
        </button>

        <button
          type="button"
          data-ai-posture="pilot"
          disabled={busyPosture !== null}
          onClick={() => onEnablePosture('pilot')}
          className="w-full flex items-center gap-2.5 p-3 rounded-ae-lg bg-tonal-tile border border-[var(--aether-tonal-indigo)]/40 hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-start transition-colors disabled:opacity-60 disabled:cursor-not-allowed"
        >
          <Cpu className="w-4 h-4 text-[var(--aether-tonal-indigo)] shrink-0" />
          <div className="min-w-0">
            <div className="text-caption font-semibold text-[var(--aether-tonal-indigo)]">
              {tl('ai.switchToPilot', 'Switch to Pilot')}
            </div>
            <div className="text-micro text-chrome-muted leading-snug">
              {tl('ai.switchToPilotDesc', 'Tab tidy, memory & local agents')}
            </div>
          </div>
        </button>
      </div>

      <button
        type="button"
        onClick={onOpenSettings}
        className="btn-ghost px-3 py-1.5 rounded-ae-md inline-flex items-center gap-1.5 text-caption text-chrome-muted hover:text-chrome"
      >
        <Settings className="w-3.5 h-3.5 shrink-0" />
        <span>{tl('ai.openAiSettings', 'Open AI Settings')}</span>
      </button>
    </div>
  );
};
