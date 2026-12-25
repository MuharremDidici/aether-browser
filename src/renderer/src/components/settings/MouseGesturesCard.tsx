import React, { useEffect, useMemo, useRef, useState } from 'react';
import { MousePointerClick, RotateCcw } from 'lucide-react';
import { useApi, useSettingsCore, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { ToggleSwitch } from '../ToggleSwitch';
import { SettingCard, SettingRow } from './SettingsPrimitives';

interface GestureBindingDef {
  seq: string;
  arrows: string;
  defaultAction: string;
  labelKey: string;
}

const GESTURE_DIRECTIONS: ReadonlyArray<GestureBindingDef> = [
  { seq: 'L', arrows: '←', defaultAction: 'nav.back', labelKey: 'gestures.back' },
  { seq: 'R', arrows: '→', defaultAction: 'nav.forward', labelKey: 'gestures.forward' },
  { seq: 'U', arrows: '↑', defaultAction: 'tab.new', labelKey: 'gestures.newTab' },
  { seq: 'DR', arrows: '↓ →', defaultAction: 'tab.close', labelKey: 'gestures.closeTab' },
  { seq: 'D', arrows: '↓', defaultAction: 'nav.reload', labelKey: 'gestures.reload' },
  { seq: 'RL', arrows: '→ ←', defaultAction: 'tab.reopen', labelKey: 'gestures.reopenTab' },
];

const GESTURE_ACTION_OPTIONS: ReadonlyArray<{ id: string; labelKey: string }> = [
  { id: 'nav.back', labelKey: 'gestures.actionBack' },
  { id: 'nav.forward', labelKey: 'gestures.actionForward' },
  { id: 'tab.new', labelKey: 'gestures.actionNewTab' },
  { id: 'tab.close', labelKey: 'gestures.actionCloseTab' },
  { id: 'nav.reload', labelKey: 'gestures.actionReload' },
  { id: 'tab.reopen', labelKey: 'gestures.actionReopenTab' },
  { id: '', labelKey: 'gestures.actionNone' },
];

export const MouseGesturesCard: React.FC<{
  compact?: boolean;
  onSettingSaved?: () => void;
}> = ({ compact = false, onSettingSaved }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [saving, setSaving] = useState(false);
  const rawOverrides = settings.gestureBindings ?? {};
  const overridesRef = useRef<Record<string, string>>(rawOverrides);

  useEffect(() => {
    overridesRef.current = settings.gestureBindings ?? {};
  }, [settings.gestureBindings]);

  const effectiveBindings = useMemo(() => {
    const out: Record<string, string> = {};
    for (const def of GESTURE_DIRECTIONS) {
      if (Object.prototype.hasOwnProperty.call(rawOverrides, def.seq)) {
        out[def.seq] = rawOverrides[def.seq] ?? '';
      } else {
        out[def.seq] = def.defaultAction;
      }
    }
    return out;
  }, [rawOverrides]);

  const hasCustomBindings = Object.keys(rawOverrides).length > 0;

  const updateGestureSetting = async (
    patch: Partial<{
      mouseGesturesEnabled: boolean;
      gestureTrailEnabled: boolean;
      gestureBindings: Record<string, string>;
    }>
  ) => {
    setSaving(true);
    try {
      await api.settings.update(patch);
      onSettingSaved?.();
    } catch (err) {
      logIgnoredError('MouseGesturesCard.update', err);
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setSaving(false);
    }
  };

  const handleChangeBinding = (def: GestureBindingDef, nextAction: string) => {
    const prev = overridesRef.current;
    const next: Record<string, string> = { ...prev };
    if (nextAction === def.defaultAction) {
      delete next[def.seq];
    } else {
      next[def.seq] = nextAction;
    }
    overridesRef.current = next;
    void updateGestureSetting({ gestureBindings: next }).catch(() => {
      overridesRef.current = prev;
    });
  };

  const handleResetBindings = () => {
    const prev = overridesRef.current;
    overridesRef.current = {};
    void updateGestureSetting({ gestureBindings: {} }).catch(() => {
      overridesRef.current = prev;
    });
  };

  return (
    <SettingCard
      title={t('gestures.title')}
      headerAction={
        settings.mouseGesturesEnabled && hasCustomBindings ? (
          <button
            type="button"
            disabled={saving}
            onClick={handleResetBindings}
            className="aether-btn-secondary px-2.5 py-1 text-caption shrink-0"
          >
            <RotateCcw className="w-3.5 h-3.5" />
            <span>{t('gestures.resetBindings')}</span>
          </button>
        ) : undefined
      }
    >
      <SettingRow label={t('gestures.enable')}>
        <ToggleSwitch
          ariaLabel={t('gestures.enable')}
          checked={Boolean(settings.mouseGesturesEnabled)}
          disabled={saving}
          onChange={(v) => void updateGestureSetting({ mouseGesturesEnabled: v })}
        />
      </SettingRow>

      <SettingRow label={t('gestures.trailLabel')} description={t('gestures.trailDesc')}>
        <ToggleSwitch
          ariaLabel={t('gestures.trailLabel')}
          checked={settings.gestureTrailEnabled !== false}
          disabled={saving || !settings.mouseGesturesEnabled}
          onChange={(v) => void updateGestureSetting({ gestureTrailEnabled: v })}
        />
      </SettingRow>

      <p className="text-caption text-chrome-muted flex items-center gap-1.5">
        <MousePointerClick className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
        <span>{t('gestures.hint')}</span>
      </p>

      {settings.mouseGesturesEnabled && (
        <div className="pt-2 border-t border-chrome space-y-2.5">
          <div className="text-caption font-semibold text-chrome-secondary">
            {t('gestures.bindingsTitle')}
          </div>
          <div className={`grid gap-2 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}>
            {GESTURE_DIRECTIONS.map((def) => {
              const currentValue = effectiveBindings[def.seq] ?? def.defaultAction;
              return (
                <div
                  key={def.seq}
                  className="flex items-center justify-between gap-2 px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest"
                >
                  <div className="flex items-center gap-2 min-w-0">
                    <span
                      dir="ltr"
                      className="aether-kbd font-mono text-micro text-chrome shrink-0 [unicode-bidi:isolate]"
                    >
                      {def.arrows}
                    </span>
                    <span className="text-caption text-chrome-secondary truncate">
                      {t(def.labelKey)}
                    </span>
                  </div>
                  <select
                    aria-label={`${t(def.labelKey)} (${def.seq})`}
                    value={currentValue}
                    disabled={saving}
                    onChange={(e) => handleChangeBinding(def, e.target.value)}
                    className="aether-input w-auto max-w-[160px] py-1 px-2 text-caption shrink-0"
                  >
                    {GESTURE_ACTION_OPTIONS.map((opt) => (
                      <option key={opt.id || 'none'} value={opt.id}>
                        {t(opt.labelKey)}
                      </option>
                    ))}
                  </select>
                </div>
              );
            })}
          </div>
        </div>
      )}
    </SettingCard>
  );
};
