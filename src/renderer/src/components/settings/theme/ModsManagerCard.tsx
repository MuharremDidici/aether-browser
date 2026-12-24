import React, { useEffect, useState } from 'react';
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
}) => {
  const [confirmRemoveId, setConfirmRemoveId] = useState<string | null>(null);

  useEffect(() => {
    if (confirmRemoveId && !mods.some((m) => m.id === confirmRemoveId)) {
      setConfirmRemoveId(null);
    }
  }, [confirmRemoveId, mods]);

  return (
  <SettingCard
    title={t('mods.title')}
    description={t('mods.desc')}
    headerAction={
      <div className="flex items-center gap-2">
        <span className="text-micro text-chrome-muted">{t('mods.safeMode')}</span>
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
      <div className="flex items-center gap-2 px-3 py-2 rounded-ae-lg bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[var(--aether-warning-fg)] text-micro">
        <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
        <span>{t('mods.safeModeActive')}</span>
      </div>
    )}

    {mods.length === 0 ? (
      <p className="text-caption text-chrome-muted py-2">{t('mods.empty')}</p>
    ) : (
      <div className="space-y-2">
        {mods.map((mod) => (
          <div
            key={mod.id}
            className="flex items-center justify-between gap-3 px-3.5 py-2.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest"
          >
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-2 flex-wrap">
                <Sliders className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)] shrink-0" />
                <span className="text-caption font-semibold text-chrome truncate">{mod.name}</span>
                <span className="text-micro font-mono text-chrome-muted">v{mod.version}</span>
                {mod.safeModeDisabled && (
                  <span className="aether-badge bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-micro">
                    {t('mods.crashDisabled')}
                  </span>
                )}
              </div>
              {mod.description && (
                <p className="text-micro text-chrome-muted truncate mt-0.5">{mod.description}</p>
              )}
            </div>
            <div className="flex items-center gap-2 shrink-0">
              <ToggleSwitch
                size="sm"
                ariaLabel={`${t('mods.toggle')}: ${mod.name}`}
                checked={mod.enabled}
                onChange={(next) => onToggleMod(mod.id, next)}
              />
              {confirmRemoveId === mod.id ? (
                <div className="inline-flex items-center gap-1.5">
                  <span className="text-micro text-[var(--aether-danger-fg)] font-medium">
                    {t('mods.removeConfirm')}
                  </span>
                  <button
                    type="button"
                    aria-label={`${t('mods.removeConfirm')} ${mod.name}`}
                    onClick={() => {
                      setConfirmRemoveId(null);
                      onRemoveMod(mod.id);
                    }}
                    className="aether-btn-danger px-2 py-1 text-micro rounded-ae-md"
                  >
                    {t('common.delete')}
                  </button>
                  <button
                    type="button"
                    onClick={() => setConfirmRemoveId(null)}
                    className="aether-btn-secondary px-2 py-1 text-micro rounded-ae-md"
                  >
                    {t('common.cancel')}
                  </button>
                </div>
              ) : (
                <button
                  type="button"
                  aria-label={`${t('mods.remove')}: ${mod.name}`}
                  title={t('mods.remove')}
                  onClick={() => setConfirmRemoveId(mod.id)}
                  className="p-1.5 rounded-ae-md hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              )}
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
        className="aether-input text-micro"
      />
      <input
        type="text"
        aria-label={t('mods.tokenKeyLabel')}
        value={modTokenKey}
        onChange={(e) => onModTokenKeyChange(e.target.value)}
        placeholder="--mod-radius-scale"
        className="aether-input text-micro font-mono"
      />
      <input
        type="text"
        aria-label={t('mods.tokenValueLabel')}
        value={modTokenValue}
        onChange={(e) => onModTokenValueChange(e.target.value)}
        placeholder="1.15"
        className="aether-input text-micro font-mono"
      />
      <button
        type="submit"
        disabled={!modName.trim()}
        className="aether-btn-primary px-3 py-1.5 text-micro"
      >
        <Plus className="w-3.5 h-3.5" />
        <span>{t('common.add')}</span>
      </button>
    </form>
  </SettingCard>
  );
};
