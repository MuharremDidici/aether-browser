import React from 'react';
import { AlertTriangle, Plus, Sliders, Trash2 } from 'lucide-react';
import type { AetherModManifest } from '@shared/types';
import { applyAetherModsToDocument } from '../../../utils/theme';
import { ToggleSwitch } from '../../ToggleSwitch';
import { SettingCard } from '../SettingsPrimitives';

interface ModsManagerCardProps {
  mods: AetherModManifest[];
  safeMode: boolean;
  modName: string;
  modTokenKey: string;
  modTokenValue: string;
  onModNameChange: (value: string) => void;
  onModTokenKeyChange: (value: string) => void;
  onModTokenValueChange: (value: string) => void;
  onToggleSafeMode: (enabled: boolean) => void;
  onToggleMod: (id: string, enabled: boolean) => void;
  onRemoveMod: (id: string) => void;
  onCreateMod: (e: React.FormEvent) => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const ModsManagerCard: React.FC<ModsManagerCardProps> = ({
  mods,
  safeMode,
  modName,
  modTokenKey,
  modTokenValue,
  onModNameChange,
  onModTokenKeyChange,
  onModTokenValueChange,
  onToggleSafeMode,
  onToggleMod,
  onRemoveMod,
  onCreateMod,
  t,
}) => (
  <SettingCard
    title={t('mods.title')}
    description={t('mods.desc')}
    headerAction={
      <div className="flex items-center gap-2">
        <span className="text-[11px] text-chrome-muted">{t('mods.safeMode')}</span>
        <ToggleSwitch
          size="sm"
          ariaLabel={t('mods.safeMode')}
          checked={safeMode}
          onChange={(v) => {
            applyAetherModsToDocument(mods, v);
            onToggleSafeMode(v);
          }}
        />
      </div>
    }
  >
    {safeMode && (
      <div className="flex items-center gap-2 px-3 py-2 rounded-r-lg bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[var(--aether-warning-fg)] text-[11.5px]">
        <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
        <span>{t('mods.safeModeActive')}</span>
      </div>
    )}

    {mods.length === 0 ? (
      <p className="text-[12px] text-chrome-muted py-2">{t('mods.empty')}</p>
    ) : (
      <div className="space-y-2">
        {mods.map((mod) => (
          <div
            key={mod.id}
            className="flex items-center justify-between gap-3 px-3.5 py-2.5 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)]"
          >
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-2 flex-wrap">
                <Sliders className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)] shrink-0" />
                <span className="text-[12.5px] font-semibold text-chrome truncate">{mod.name}</span>
                <span className="text-[11px] font-mono text-chrome-muted">v{mod.version}</span>
                {mod.safeModeDisabled && (
                  <span className="aether-badge bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-[11px]">
                    {t('mods.crashDisabled')}
                  </span>
                )}
              </div>
              {mod.description && (
                <p className="text-[11px] text-chrome-muted truncate mt-0.5">{mod.description}</p>
              )}
            </div>
            <div className="flex items-center gap-2 shrink-0">
              <ToggleSwitch
                size="sm"
                ariaLabel={`${t('mods.toggle')}: ${mod.name}`}
                checked={mod.enabled}
                onChange={(next) => onToggleMod(mod.id, next)}
              />
              <button
                type="button"
                aria-label={`${t('mods.remove')}: ${mod.name}`}
                title={t('mods.remove')}
                onClick={() => onRemoveMod(mod.id)}
                className="p-1.5 rounded-r-md hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>
        ))}
      </div>
    )}

    <form
      onSubmit={onCreateMod}
      className="pt-2 border-t border-[var(--aether-border)] grid grid-cols-1 sm:grid-cols-4 gap-2"
    >
      <input
        type="text"
        aria-label={t('mods.title')}
        value={modName}
        onChange={(e) => onModNameChange(e.target.value)}
        placeholder={t('mods.namePlaceholder')}
        className="aether-input text-[11.5px]"
      />
      <input
        type="text"
        aria-label={t('mods.tokenKeyLabel')}
        value={modTokenKey}
        onChange={(e) => onModTokenKeyChange(e.target.value)}
        placeholder="--mod-radius"
        className="aether-input text-[11.5px] font-mono"
      />
      <input
        type="text"
        aria-label={t('mods.tokenValueLabel')}
        value={modTokenValue}
        onChange={(e) => onModTokenValueChange(e.target.value)}
        placeholder="14px"
        className="aether-input text-[11.5px] font-mono"
      />
      <button
        type="submit"
        disabled={!modName.trim()}
        className="inline-flex items-center justify-center gap-1 px-3 py-1.5 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11.5px] font-semibold disabled:opacity-45"
      >
        <Plus className="w-3.5 h-3.5" />
        <span>{t('common.add')}</span>
      </button>
    </form>
  </SettingCard>
);
