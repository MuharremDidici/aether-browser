import React, { useEffect, useMemo, useState } from 'react';
import { AlertTriangle, Check, Pencil, Plus, Sliders, Trash2, X } from 'lucide-react';
import { DESIGN_TOKENS } from '@shared/generatedTokens';
import type { AetherModManifest } from '@shared/types';
import { applyAetherModsToDocument } from '../../../utils/theme';
import { ToggleSwitch } from '../../ToggleSwitch';
import { SettingCard } from '../SettingsPrimitives';

interface ModTokenCatalogEntry {
  readonly name: string;
  readonly label: string;
  readonly valueType: 'number' | 'length' | 'color';
  readonly defaultValue: string;
  readonly placeholder: string;
  readonly min?: number;
  readonly max?: number;
}

interface ModTokenDraftRow {
  id: string;
  key: string;
  value: string;
}

interface ModValidationErrors {
  name?: string;
  rows: Record<string, { key?: string; value?: string }>;
}

const MOD_TOKEN_CATALOG: ReadonlyArray<ModTokenCatalogEntry> = DESIGN_TOKENS.modTokens;
const ALLOWED_MOD_TOKEN_MAP = new Map<string, ModTokenCatalogEntry>(
  MOD_TOKEN_CATALOG.map((entry) => [entry.name, entry])
);
const UNSAFE_CSS_RE = /[{};<>]|@import|\burl\s*\(|expression\s*\(|javascript:|vbscript:/i;
const LENGTH_VALUE_RE = /^(?:0|\d+(?:\.\d+)?(?:px|rem|em|%))$/i;
const COLOR_VALUE_RE = /^(?:transparent|currentColor|#[0-9a-f]{3,8}|rgba?\(\s*[\d.\s,%/]+\)|hsla?\(\s*[\d.\s,%/deg]+\)|oklch\(\s*[\d.\s,%/deg]+\))$/i;

function validateModDraft(
  name: string,
  rows: ModTokenDraftRow[],
  t: (key: string, params?: Record<string, string | number>) => string
): ModValidationErrors | null {
  const errors: ModValidationErrors = { rows: {} };
  if (!name.trim()) {
    errors.name = t('mods.validationNameRequired');
  }
  const seenKeys = new Set<string>();
  for (const row of rows) {
    const rowErr: { key?: string; value?: string } = {};
    const key = row.key.trim();
    const val = row.value.trim();
    const spec = ALLOWED_MOD_TOKEN_MAP.get(key);
    if (!key) {
      rowErr.key = t('mods.validationTokenRequired');
    } else if (!spec) {
      rowErr.key = t('mods.validationTokenInvalid');
    } else if (seenKeys.has(key)) {
      rowErr.key = t('mods.validationTokenDuplicate');
    } else {
      seenKeys.add(key);
    }
    if (!val) {
      rowErr.value = t('mods.validationValueRequired');
    } else if (UNSAFE_CSS_RE.test(val) || val.length > 160) {
      rowErr.value = t('mods.validationValueUnsafe');
    } else if (spec?.valueType === 'number') {
      const parsed = Number(val);
      const min = spec.min ?? 0;
      const max = spec.max ?? 10;
      if (!Number.isFinite(parsed) || parsed < min || parsed > max) {
        rowErr.value = t('mods.validationValueNumber', { min, max });
      }
    } else if (spec?.valueType === 'length' && !LENGTH_VALUE_RE.test(val)) {
      rowErr.value = t('mods.validationValueLength');
    } else if (spec?.valueType === 'color' && !COLOR_VALUE_RE.test(val)) {
      rowErr.value = t('mods.validationValueUnsafe');
    }
    if (rowErr.key || rowErr.value) {
      errors.rows[row.id] = rowErr;
    }
  }
  if (errors.name || Object.keys(errors.rows).length > 0) {
    return errors;
  }
  return null;
}

function makeDraftRow(key: string, value: string, seed: number): ModTokenDraftRow {
  return { id: `tok-${seed}`, key, value };
}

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
  onSaveMod?: (mod: AetherModManifest) => void;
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
  onSaveMod,
  onCreateMod,
  t,
}) => {
  const [confirmRemoveId, setConfirmRemoveId] = useState<string | null>(null);
  const [rowSeq, setRowSeq] = useState(2);
  const [createRows, setCreateRows] = useState<ModTokenDraftRow[]>(() => [
    makeDraftRow(
      ALLOWED_MOD_TOKEN_MAP.has(modTokenKey) ? modTokenKey : MOD_TOKEN_CATALOG[0]!.name,
      modTokenValue || MOD_TOKEN_CATALOG[0]!.placeholder,
      1
    ),
  ]);
  const [createErrors, setCreateErrors] = useState<ModValidationErrors | null>(null);
  const [editingModId, setEditingModId] = useState<string | null>(null);
  const [editName, setEditName] = useState('');
  const [editRows, setEditRows] = useState<ModTokenDraftRow[]>([]);
  const [editErrors, setEditErrors] = useState<ModValidationErrors | null>(null);

  useEffect(() => {
    if (confirmRemoveId && !mods.some((m) => m.id === confirmRemoveId)) {
      setConfirmRemoveId(null);
    }
    if (editingModId && !mods.some((m) => m.id === editingModId)) {
      setEditingModId(null);
      setEditErrors(null);
    }
  }, [confirmRemoveId, editingModId, mods]);

  const tokenOptions = useMemo(() => MOD_TOKEN_CATALOG, []);

  const pickNextUnusedToken = (rows: ModTokenDraftRow[]): ModTokenCatalogEntry => {
    const used = new Set(rows.map((r) => r.key));
    return tokenOptions.find((opt) => !used.has(opt.name)) ?? tokenOptions[0]!;
  };

  const handleSubmitCreate = (e: React.FormEvent) => {
    e.preventDefault();
    if (!onSaveMod) {
      onCreateMod(e);
      return;
    }
    const validation = validateModDraft(modName, createRows, t);
    if (validation) {
      setCreateErrors(validation);
      return;
    }
    const tokens: Record<string, string> = {};
    for (const row of createRows) {
      tokens[row.key.trim()] = row.value.trim();
    }
    onSaveMod({
      id: `mod-${Date.now()}`,
      name: modName.trim(),
      version: '1.0.0',
      enabled: true,
      tokens,
    });
    setCreateErrors(null);
    onModNameChange('');
    const nextSeed = rowSeq + 1;
    setRowSeq(nextSeed);
    setCreateRows([makeDraftRow(tokenOptions[0]!.name, tokenOptions[0]!.placeholder, nextSeed)]);
    onModTokenKeyChange(tokenOptions[0]!.name);
    onModTokenValueChange(tokenOptions[0]!.placeholder);
  };

  const openEditMod = (mod: AetherModManifest) => {
    setEditingModId(mod.id);
    setEditName(mod.name);
    setEditErrors(null);
    const entries = Object.entries(mod.tokens ?? {});
    const startSeed = rowSeq + 1;
    setRowSeq(startSeed + Math.max(1, entries.length));
    if (entries.length === 0) {
      setEditRows([makeDraftRow(tokenOptions[0]!.name, tokenOptions[0]!.placeholder, startSeed)]);
    } else {
      setEditRows(entries.map(([k, v], idx) => makeDraftRow(k, v, startSeed + idx)));
    }
  };

  const handleSaveEdit = (e: React.FormEvent, mod: AetherModManifest) => {
    e.preventDefault();
    if (!onSaveMod) return;
    const validation = validateModDraft(editName, editRows, t);
    if (validation) {
      setEditErrors(validation);
      return;
    }
    const tokens: Record<string, string> = {};
    for (const row of editRows) {
      tokens[row.key.trim()] = row.value.trim();
    }
    onSaveMod({ ...mod, name: editName.trim(), tokens });
    setEditingModId(null);
    setEditErrors(null);
  };

  const renderTokenRows = (
    rows: ModTokenDraftRow[],
    setRows: React.Dispatch<React.SetStateAction<ModTokenDraftRow[]>>,
    errors: ModValidationErrors | null,
    syncPrimary: boolean
  ) => (
    <div className="space-y-2">
      {rows.map((row, idx) => {
        const spec = ALLOWED_MOD_TOKEN_MAP.get(row.key);
        const rowErr = errors?.rows[row.id];
        return (
          <div key={row.id} className="space-y-1">
            <div className="flex items-center gap-2">
              <select
                aria-label={
                  idx === 0 ? t('mods.tokenKeyLabel') : `${t('mods.tokenKeyLabel')} ${idx + 1}`
                }
                value={row.key}
                onChange={(e) => {
                  const nextKey = e.target.value;
                  const nextSpec = ALLOWED_MOD_TOKEN_MAP.get(nextKey);
                  setRows((prev) =>
                    prev.map((r) =>
                      r.id === row.id
                        ? { ...r, key: nextKey, value: nextSpec?.placeholder ?? r.value }
                        : r
                    )
                  );
                  if (syncPrimary && idx === 0) {
                    onModTokenKeyChange(nextKey);
                    if (nextSpec?.placeholder) onModTokenValueChange(nextSpec.placeholder);
                  }
                }}
                className="aether-input text-caption font-mono flex-1 min-w-0"
              >
                {!ALLOWED_MOD_TOKEN_MAP.has(row.key) && row.key && (
                  <option value={row.key}>{row.key}</option>
                )}
                {tokenOptions.map((opt) => (
                  <option key={opt.name} value={opt.name}>
                    {opt.name}
                  </option>
                ))}
              </select>
              <input
                type="text"
                aria-label={
                  idx === 0
                    ? t('mods.tokenValueLabel')
                    : `${t('mods.tokenValueLabel')} ${idx + 1}`
                }
                value={row.value}
                onChange={(e) => {
                  const nextVal = e.target.value;
                  setRows((prev) =>
                    prev.map((r) => (r.id === row.id ? { ...r, value: nextVal } : r))
                  );
                  if (syncPrimary && idx === 0) onModTokenValueChange(nextVal);
                }}
                placeholder={spec?.placeholder ?? '1.15'}
                className={`aether-input text-caption font-mono flex-1 min-w-0 ${
                  rowErr?.value ? 'border-[var(--aether-danger-border)]' : ''
                }`}
              />
              {rows.length > 1 && (
                <button
                  type="button"
                  aria-label={t('mods.removeToken')}
                  title={t('mods.removeToken')}
                  onClick={() => setRows((prev) => prev.filter((r) => r.id !== row.id))}
                  className="p-1.5 rounded-ae-md text-chrome-muted hover:bg-[var(--aether-danger-bg)] hover:text-[var(--aether-danger-fg)] shrink-0"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              )}
            </div>
            {(rowErr?.key || rowErr?.value) && (
              <p role="alert" className="text-caption text-[var(--aether-danger-fg)]">
                {rowErr.key || rowErr.value}
              </p>
            )}
          </div>
        );
      })}
      {rows.length < tokenOptions.length && (
        <button
          type="button"
          onClick={() => {
            const nextToken = pickNextUnusedToken(rows);
            const nextSeed = rowSeq + 1;
            setRowSeq(nextSeed);
            setRows((prev) => [
              ...prev,
              makeDraftRow(nextToken.name, nextToken.placeholder, nextSeed),
            ]);
          }}
          className="inline-flex items-center gap-1 text-caption font-medium text-[var(--aether-tonal-indigo)] hover:underline"
        >
          <Plus className="w-3 h-3" />
          <span>{t('mods.addToken')}</span>
        </button>
      )}
    </div>
  );

  return (
    <SettingCard
      title={t('mods.title')}
      description={t('mods.desc')}
      headerAction={
        <div className="flex items-center gap-2">
          <span className="text-caption text-chrome-muted">{t('mods.safeMode')}</span>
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
        <div className="flex items-center gap-2 px-3 py-2 rounded-ae-lg bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[var(--aether-warning-fg)] text-caption">
          <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
          <span>{t('mods.safeModeActive')}</span>
        </div>
      )}

      {mods.length === 0 ? (
        <p className="text-caption text-chrome-muted py-2">{t('mods.empty')}</p>
      ) : (
        <div className="space-y-2">
          {mods.map((mod) => {
            const isEditing = editingModId === mod.id;
            const tokenEntries = Object.entries(mod.tokens ?? {});
            return (
              <div
                key={mod.id}
                className="px-3.5 py-2.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest space-y-2"
              >
                {isEditing ? (
                  <form onSubmit={(e) => handleSaveEdit(e, mod)} className="space-y-2.5">
                    <div className="space-y-1">
                      <input
                        type="text"
                        aria-label={t('mods.title')}
                        value={editName}
                        onChange={(e) => setEditName(e.target.value)}
                        placeholder={t('mods.namePlaceholder')}
                        className={`aether-input text-caption ${
                          editErrors?.name ? 'border-[var(--aether-danger-border)]' : ''
                        }`}
                      />
                      {editErrors?.name && (
                        <p role="alert" className="text-caption text-[var(--aether-danger-fg)]">
                          {editErrors.name}
                        </p>
                      )}
                    </div>
                    {renderTokenRows(editRows, setEditRows, editErrors, false)}
                    <div className="flex items-center justify-end gap-2">
                      <button
                        type="button"
                        onClick={() => {
                          setEditingModId(null);
                          setEditErrors(null);
                        }}
                        className="aether-btn-secondary px-2.5 py-1 text-caption"
                      >
                        {t('common.cancel')}
                      </button>
                      <button type="submit" className="aether-btn-primary px-2.5 py-1 text-caption">
                        <Check className="w-3.5 h-3.5" />
                        <span>{t('mods.saveChanges')}</span>
                      </button>
                    </div>
                  </form>
                ) : (
                  <div className="flex items-center justify-between gap-3">
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2 flex-wrap">
                        <Sliders className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)] shrink-0" />
                        <span className="text-caption font-semibold text-chrome truncate">
                          {mod.name}
                        </span>
                        <span className="text-micro font-mono text-chrome-muted">
                          v{mod.version}
                        </span>
                        {mod.safeModeDisabled && (
                          <span className="aether-badge bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-micro">
                            {t('mods.crashDisabled')}
                          </span>
                        )}
                      </div>
                      {mod.description && (
                        <p className="text-caption text-chrome-muted truncate mt-0.5">
                          {mod.description}
                        </p>
                      )}
                      {tokenEntries.length > 0 && (
                        <div className="flex flex-wrap gap-1 mt-1">
                          {tokenEntries.map(([k, v]) => (
                            <span
                              key={k}
                              className="px-1.5 py-0.5 rounded-ae-xs bg-[var(--aether-tonal-surface)] text-micro font-mono text-chrome-muted"
                            >
                              {k}: {v}
                            </span>
                          ))}
                        </div>
                      )}
                    </div>
                    <div className="flex items-center gap-2 shrink-0">
                      <ToggleSwitch
                        size="sm"
                        ariaLabel={`${t('mods.toggle')}: ${mod.name}`}
                        checked={mod.enabled}
                        onChange={(next) => onToggleMod(mod.id, next)}
                      />
                      {onSaveMod && (
                        <button
                          type="button"
                          aria-label={`${t('mods.edit')}: ${mod.name}`}
                          title={t('mods.edit')}
                          onClick={() => openEditMod(mod)}
                          className="p-1.5 rounded-ae-md hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
                        >
                          <Pencil className="w-3.5 h-3.5" />
                        </button>
                      )}
                      {confirmRemoveId === mod.id ? (
                        <div className="inline-flex items-center gap-1.5">
                          <span className="text-caption text-[var(--aether-danger-fg)] font-medium">
                            {t('mods.removeConfirm')}
                          </span>
                          <button
                            type="button"
                            aria-label={`${t('mods.removeConfirm')} ${mod.name}`}
                            onClick={() => {
                              setConfirmRemoveId(null);
                              onRemoveMod(mod.id);
                            }}
                            className="aether-btn-danger px-2 py-1 text-caption rounded-ae-md"
                          >
                            {t('common.delete')}
                          </button>
                          <button
                            type="button"
                            onClick={() => setConfirmRemoveId(null)}
                            className="aether-btn-secondary px-2 py-1 text-caption rounded-ae-md"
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
                )}
              </div>
            );
          })}
        </div>
      )}

      <form
        onSubmit={handleSubmitCreate}
        className="pt-2 border-t border-[var(--aether-border)] space-y-2.5"
      >
        <div className="space-y-1">
          <input
            type="text"
            aria-label={t('mods.title')}
            value={modName}
            onChange={(e) => {
              onModNameChange(e.target.value);
              if (createErrors?.name) setCreateErrors({ ...createErrors, name: undefined });
            }}
            placeholder={t('mods.namePlaceholder')}
            className={`aether-input text-caption ${
              createErrors?.name ? 'border-[var(--aether-danger-border)]' : ''
            }`}
          />
          {createErrors?.name && (
            <p role="alert" className="text-caption text-[var(--aether-danger-fg)]">
              {createErrors.name}
            </p>
          )}
        </div>
        {renderTokenRows(createRows, setCreateRows, createErrors, true)}
        <div className="flex justify-end">
          <button type="submit" className="aether-btn-primary px-3 py-1.5 text-caption">
            <Plus className="w-3.5 h-3.5" />
            <span>{t('common.add')}</span>
          </button>
        </div>
      </form>
    </SettingCard>
  );
};
