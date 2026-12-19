import React from 'react';
import { Bot, Check, Cpu, ShieldOff } from 'lucide-react';
import type { AiPosture } from '@shared/types';
import { useApi, useSettingsCore, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { SettingCard } from '../SettingsPrimitives';

export const AiPostureCard: React.FC<{
  compact: boolean;
  onSettingSaved?: () => void;
}> = ({ compact, onSettingSaved }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { t } = useI18n();

  const activePosture: AiPosture = settings.aiPosture ?? 'pure';

  const handleSelectPosture = async (posture: AiPosture) => {
    try {
      await api.pilot?.setPosture(posture);
      await api.settings.update({
        aiPosture: posture,
        featureCapabilitiesOverride: {
          ...(settings.featureCapabilitiesOverride ?? {}),
          aiPosture: posture,
        },
      });
      onSettingSaved?.();
      showToast(t('settings.savedToast'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const options = [
    {
      id: 'pure' as AiPosture,
      title: t('pilot.posturePure'),
      desc: t('pilot.posturePureDesc'),
      icon: <ShieldOff className="w-4 h-4 text-chrome-muted shrink-0" />,
    },
    {
      id: 'assist' as AiPosture,
      title: t('pilot.postureAssist'),
      desc: t('pilot.postureAssistDesc'),
      icon: <Bot className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />,
    },
    {
      id: 'pilot' as AiPosture,
      title: t('pilot.posturePilot'),
      desc: t('pilot.posturePilotDesc'),
      icon: <Cpu className="w-4 h-4 text-[var(--aether-tonal-indigo)] shrink-0" />,
    },
  ] as const;

  return (
    <SettingCard title={t('pilot.postureLabel')}>
      <div
        role="group"
        aria-label={t('pilot.postureLabel')}
        className={`grid gap-2.5 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-3'}`}
      >
        {options.map((opt) => {
          const active = activePosture === opt.id;
          return (
            <button
              key={opt.id}
              type="button"
              data-ai-posture={opt.id}
              aria-pressed={active}
              onClick={() => void handleSelectPosture(opt.id)}
              className={`flex flex-col gap-1.5 p-3 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-left transition-colors ${
                active
                  ? 'ring-2 ring-[var(--aether-tonal-indigo)]'
                  : 'hover:bg-[var(--aether-tonal-surface)]'
              }`}
            >
              <div className="flex items-center justify-between gap-1.5">
                <span className="inline-flex items-center gap-1.5 min-w-0">
                  {opt.icon}
                  <span
                    className={`text-[12px] font-semibold truncate ${
                      active ? 'text-[var(--aether-tonal-indigo)]' : 'text-chrome'
                    }`}
                  >
                    {opt.title}
                  </span>
                </span>
                {active && (
                  <Check className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
                )}
              </div>
              <p className="text-[11px] text-chrome-muted leading-snug">{opt.desc}</p>
            </button>
          );
        })}
      </div>
    </SettingCard>
  );
};
