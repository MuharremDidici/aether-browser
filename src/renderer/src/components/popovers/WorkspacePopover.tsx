import React, { useEffect, useRef, useState } from 'react';
import {
  BookOpen,
  Briefcase,
  Check,
  Globe,
  Layers,
  Palette,
  Pencil,
  Plus,
  RotateCcw,
  Save,
  Shield,
  Trash2,
  X,
} from 'lucide-react';
import { TAB_GROUP_COLORS } from '@shared/constants';
import type { TabGroupColor, ThemeMode, Workspace } from '@shared/types';
import { useOverlay, useSettings, useTabsCore, useToast } from '../../store/useBrowserStore';
import { aetherExtras, type SessionSnapshot } from '../../services/aetherClient';
import { useI18n } from '../../i18n';
import { useFocusTrap } from '../../hooks/useFocusTrap';
import {
  ACCENT_PRESETS,
  THEME_DEFINITIONS,
  getContrastTextColor,
  normalizeHexColor,
} from '../../utils/theme';

const WORKSPACE_ICONS = ['globe', 'briefcase', 'book-open', 'layers', 'shield'] as const;

interface WorkspaceThemeOverrideFieldsProps {
  themeOverride: ThemeMode | '';
  onThemeOverrideChange: (val: ThemeMode | '') => void;
  accentOverride: string;
  onAccentOverrideChange: (val: string) => void;
}

const WorkspaceThemeOverrideFields: React.FC<WorkspaceThemeOverrideFieldsProps> = ({
  themeOverride,
  onThemeOverrideChange,
  accentOverride,
  onAccentOverrideChange,
}) => {
  const { t } = useI18n();
  const [customHexInput, setCustomHexInput] = useState(
    () => normalizeHexColor(accentOverride) ?? ''
  );

  useEffect(() => {
    const normalized = normalizeHexColor(accentOverride);
    setCustomHexInput(normalized ?? '');
  }, [accentOverride]);

  const trimmedHex = customHexInput.trim();
  const normalizedHex = normalizeHexColor(trimmedHex);
  const isInvalidHex = trimmedHex.length > 0 && !normalizedHex;
  const pickerValue = normalizedHex ?? '#6366f1';

  return (
    <div className="space-y-2 pt-1.5 border-t border-chrome">
      <label className="block space-y-1">
        <span className="text-[10px] font-medium text-chrome-muted">
          {t('workspace.themeOverride')}
        </span>
        <select
          aria-label={t('workspace.themeOverride')}
          value={themeOverride}
          onChange={(e) => onThemeOverrideChange(e.target.value as ThemeMode | '')}
          className="w-full px-2 py-1 rounded-lg bg-chrome-surface border border-chrome text-[11px]"
        >
          <option value="">{t('workspace.useGlobalTheme')}</option>
          {THEME_DEFINITIONS.map((th) => (
            <option key={th.id} value={th.id}>
              {t(th.labelKey)}
            </option>
          ))}
        </select>
      </label>

      <div className="space-y-1.5">
        <span className="block text-[10px] font-medium text-chrome-muted">
          {t('workspace.accentOverride')}
        </span>
        <div className="flex items-center gap-1.5 flex-wrap">
          <button
            type="button"
            aria-pressed={accentOverride === ''}
            onClick={() => {
              setCustomHexInput('');
              onAccentOverrideChange('');
            }}
            className={`px-2 py-0.5 rounded-md border text-[10px] font-medium ${
              accentOverride === ''
                ? 'border-accent bg-accent-soft text-accent'
                : 'border-chrome bg-chrome-surface text-chrome-muted hover:text-chrome'
            }`}
          >
            {t('workspace.useGlobalAccent')}
          </button>
          {ACCENT_PRESETS.map((p) => {
            const selected = accentOverride === p.id;
            return (
              <button
                key={p.id}
                type="button"
                aria-label={p.label}
                aria-pressed={selected}
                title={p.label}
                onClick={() => {
                  setCustomHexInput('');
                  onAccentOverrideChange(p.id);
                }}
                className={`w-4 h-4 rounded-full flex items-center justify-center ${
                  selected ? 'ring-2 ring-[var(--aether-text)] scale-110' : 'opacity-85 hover:opacity-100'
                }`}
                style={{ backgroundColor: p.hex, color: getContrastTextColor(p.hex) }}
              >
                {selected && <Check className="w-2.5 h-2.5 stroke-[3]" />}
              </button>
            );
          })}
        </div>

        <div className="pt-1 space-y-1">
          <div className="flex items-center gap-1.5">
            <label
              className="relative flex items-center justify-center w-6 h-6 rounded-md border border-chrome overflow-hidden cursor-pointer shrink-0"
              title={t('workspace.customAccent')}
            >
              <input
                type="color"
                aria-label={t('workspace.customAccent')}
                value={pickerValue}
                onChange={(e) => {
                  const norm = normalizeHexColor(e.target.value);
                  if (norm) {
                    setCustomHexInput(norm);
                    onAccentOverrideChange(norm);
                  }
                }}
                className="absolute inset-0 w-10 h-10 -translate-x-2 -translate-y-2 cursor-pointer border-0 p-0"
              />
            </label>
            <input
              type="text"
              aria-label={t('workspace.customAccent')}
              value={customHexInput}
              onChange={(e) => {
                const raw = e.target.value;
                setCustomHexInput(raw);
                const norm = normalizeHexColor(raw);
                if (norm && /^#?[0-9a-f]{6}$/i.test(raw.trim())) {
                  onAccentOverrideChange(norm);
                } else if (!raw.trim()) {
                  onAccentOverrideChange('');
                }
              }}
              onBlur={() => {
                const norm = normalizeHexColor(customHexInput);
                if (norm) {
                  setCustomHexInput(norm);
                  onAccentOverrideChange(norm);
                }
              }}
              placeholder={t('workspace.customAccentPlaceholder')}
              maxLength={7}
              className="flex-1 min-w-0 px-2 py-1 rounded-lg bg-chrome-surface border border-chrome text-[11px] font-mono text-chrome outline-none focus:border-accent"
            />
            {normalizedHex && (
              <span
                className="px-1.5 py-0.5 rounded-md text-[10px] font-mono font-semibold shrink-0"
                style={{
                  backgroundColor: normalizedHex,
                  color: getContrastTextColor(normalizedHex),
                }}
              >
                {normalizedHex}
              </span>
            )}
          </div>
          {isInvalidHex && (
            <p className="text-[10px] text-[var(--aether-danger-fg)]">
              {t('workspace.invalidHex')}
            </p>
          )}
        </div>
      </div>
    </div>
  );
};

export const WorkspacePopover: React.FC = () => {
  const { api } = useSettings();
  const { workspaces, activeWorkspaceId, workspaceTabs, tabs } = useTabsCore();
  const { activePopover, setActivePopover } = useOverlay();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [creating, setCreating] = useState(false);
  const [name, setName] = useState('');
  const [color, setColor] = useState<TabGroupColor>('cyan');
  const [icon, setIcon] = useState<string>('layers');
  const [isPrivate, setIsPrivate] = useState(false);
  const [strictIsolation, setStrictIsolation] = useState(false);
  const [themeOverride, setThemeOverride] = useState<ThemeMode | ''>('');
  const [accentOverride, setAccentOverride] = useState('');

  const [editingId, setEditingId] = useState<string | null>(null);
  const [editName, setEditName] = useState('');
  const [editColor, setEditColor] = useState<TabGroupColor>('indigo');
  const [editIcon, setEditIcon] = useState<string>('globe');
  const [editIsPrivate, setEditIsPrivate] = useState(false);
  const [editStrictIsolation, setEditStrictIsolation] = useState(false);
  const [editThemeOverride, setEditThemeOverride] = useState<ThemeMode | ''>('');
  const [editAccentOverride, setEditAccentOverride] = useState('');

  const [sessions, setSessions] = useState<SessionSnapshot[]>([]);
  const [sessionName, setSessionName] = useState('');
  const [confirmDeleteWsId, setConfirmDeleteWsId] = useState<string | null>(null);
  const dialogRef = useRef<HTMLDivElement>(null);

  useFocusTrap(activePopover === 'workspace', dialogRef, {
    onEscape: () => setActivePopover('none'),
  });

  useEffect(() => {
    if (activePopover !== 'workspace') {
      setConfirmDeleteWsId(null);
      return;
    }
    aetherExtras
      .listSessions()
      .then(setSessions)
      .catch(() => showToast(t('common.actionFailed'), 'error'));
  }, [activePopover, showToast, t]);

  if (activePopover !== 'workspace') return null;

  const startEdit = (ws: Workspace) => {
    setCreating(false);
    setEditingId(ws.id);
    setEditName(ws.name);
    setEditColor(ws.color);
    setEditIcon(ws.icon);
    setEditIsPrivate(ws.isPrivate);
    setEditStrictIsolation(Boolean(ws.strictIsolation));
    setEditThemeOverride(ws.themeOverride ?? '');
    setEditAccentOverride(ws.accentOverride ?? '');
  };

  const handleSaveEdit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!editingId) return;
    const trimmed = editName.trim();
    if (!trimmed) return;
    await api.workspaces.update(editingId, {
      name: trimmed,
      color: editColor,
      icon: editIcon,
      ...(editIsPrivate ? {} : { strictIsolation: editStrictIsolation }),
      themeOverride: editThemeOverride,
      accentOverride: editAccentOverride,
    });
    setEditingId(null);
    showToast(`${t('common.save')}: ${trimmed}`, 'success');
  };

  const handleCreate = async (e: React.FormEvent) => {
    e.preventDefault();
    const label = name.trim() || (isPrivate ? t('containers.private') : 'Workspace');
    const created = await api.workspaces.create(
      label,
      isPrivate ? 'shield' : icon,
      color,
      isPrivate,
      isPrivate ? false : strictIsolation,
      themeOverride || undefined,
      accentOverride || undefined
    );
    await api.workspaces.switch(created.id);
    setName('');
    setCreating(false);
    setIsPrivate(false);
    setStrictIsolation(false);
    setThemeOverride('');
    setAccentOverride('');
    setActivePopover('none');
  };

  const handleSaveSession = async (e: React.FormEvent) => {
    e.preventDefault();
    const label =
      sessionName.trim() ||
      `Session ${new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}`;
    const fallbackTabs = workspaceTabs.map((tab) => ({ url: tab.url, title: tab.title }));
    await aetherExtras.saveSession(label, fallbackTabs);
    const updated = await aetherExtras.listSessions();
    setSessions(updated);
    setSessionName('');
    showToast(`${t('sessions.savedToast')}: ${label}`, 'success');
  };

  const renderIcon = (ic: string, size = 'w-4 h-4') => {
    if (ic === 'briefcase') return <Briefcase className={size} />;
    if (ic === 'shield') return <Shield className={size} />;
    if (ic === 'book-open') return <BookOpen className={size} />;
    if (ic === 'layers') return <Layers className={size} />;
    return <Globe className={size} />;
  };

  return (
    <div className="fixed inset-0 z-50" onClick={() => setActivePopover('none')}>
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('workspace.title')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover fixed top-[calc(var(--aether-tab-h)+8px)] left-2 w-[336px] max-w-[calc(100vw-16px)] max-h-[82vh] overflow-y-auto rounded-2xl bg-chrome-surface border border-chrome p-3.5 space-y-3"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between px-1">
          <span className="text-[11px] font-semibold uppercase tracking-wider text-chrome-muted">
            {t('containers.title')}
          </span>
          <button
            type="button"
            aria-label={t('common.close')}
            onClick={() => setActivePopover('none')}
            className="btn-ghost w-7 h-7"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>

        <div className="space-y-1.5">
          {workspaces.map((ws) => {
            const count = tabs.filter((tab) => tab.workspaceId === ws.id).length;
            const active = ws.id === activeWorkspaceId;
            const isEditing = editingId === ws.id;

            if (isEditing) {
              return (
                <form
                  key={ws.id}
                  onSubmit={handleSaveEdit}
                  className="p-2.5 rounded-xl bg-chrome-bg border border-accent space-y-2"
                >
                  <div className="text-[10px] font-semibold uppercase text-accent">
                    {t('containers.edit')}
                  </div>
                  <input
                    autoFocus
                    value={editName}
                    onChange={(e) => setEditName(e.target.value)}
                    placeholder={t('workspace.namePlaceholder')}
                    className="w-full px-2.5 py-1.5 rounded-lg bg-chrome-surface border border-chrome text-[12px] outline-none focus:border-accent"
                  />
                  <div className="flex items-center gap-1.5">
                    {(Object.keys(TAB_GROUP_COLORS) as TabGroupColor[]).map((c) => (
                      <button
                        key={c}
                        type="button"
                        aria-label={TAB_GROUP_COLORS[c].label}
                        aria-pressed={editColor === c}
                        title={TAB_GROUP_COLORS[c].label}
                        onClick={() => setEditColor(c)}
                        className={`w-4 h-4 rounded-full ${editColor === c ? 'ring-2 ring-[var(--aether-text)] scale-110' : ''}`}
                        style={{ backgroundColor: TAB_GROUP_COLORS[c].hex }}
                      />
                    ))}
                  </div>
                  <div className="flex items-center gap-1">
                    {WORKSPACE_ICONS.map((ic) => (
                      <button
                        key={ic}
                        type="button"
                        aria-label={ic}
                        aria-pressed={editIcon === ic}
                        onClick={() => setEditIcon(ic)}
                        className={`p-1.5 rounded-lg border ${
                          editIcon === ic
                            ? 'bg-accent text-[var(--aether-accent-fg)] border-accent'
                            : 'bg-chrome-surface border-chrome text-chrome-muted hover:text-chrome'
                        }`}
                      >
                        {renderIcon(ic, 'w-3.5 h-3.5')}
                      </button>
                    ))}
                  </div>
                  {!editIsPrivate && (
                    <label className="flex items-start gap-2 pt-1 text-[11px] text-chrome-muted cursor-pointer">
                      <input
                        type="checkbox"
                        checked={editStrictIsolation}
                        onChange={(e) => setEditStrictIsolation(e.target.checked)}
                        className="mt-0.5"
                      />
                      <span>
                        <span className="block text-chrome font-medium">
                          {t('containers.strictIsolationLabel')}
                        </span>
                        <span className="block text-[10px] text-chrome-muted">
                          {t('containers.strictIsolationHint')}
                        </span>
                      </span>
                    </label>
                  )}
                  <WorkspaceThemeOverrideFields
                    themeOverride={editThemeOverride}
                    onThemeOverrideChange={setEditThemeOverride}
                    accentOverride={editAccentOverride}
                    onAccentOverrideChange={setEditAccentOverride}
                  />
                  <div className="flex gap-1.5">
                    <button
                      type="submit"
                      className="flex-1 flex items-center justify-center gap-1 py-1.5 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[11px] font-semibold"
                    >
                      <Check className="w-3.5 h-3.5" />
                      {t('common.save')}
                    </button>
                    <button
                      type="button"
                      onClick={() => setEditingId(null)}
                      className="px-3 py-1.5 rounded-lg bg-chrome-elevated text-[11px]"
                    >
                      {t('common.cancel')}
                    </button>
                  </div>
                </form>
              );
            }

            return (
              <div
                key={ws.id}
                role="button"
                tabIndex={0}
                className={`group flex items-center gap-2 px-2.5 py-2 rounded-xl cursor-pointer transition-colors ${
                  active ? 'bg-accent-soft text-chrome' : 'hover:bg-chrome-hover text-chrome'
                }`}
                onClick={async () => {
                  await api.workspaces.switch(ws.id);
                  setActivePopover('none');
                }}
                onKeyDown={async (e) => {
                  if (e.key === 'Enter' || e.key === ' ') {
                    e.preventDefault();
                    await api.workspaces.switch(ws.id);
                    setActivePopover('none');
                  }
                }}
              >
                <span
                  className="flex items-center justify-center w-7 h-7 rounded-lg shrink-0"
                  style={{
                    backgroundColor: TAB_GROUP_COLORS[ws.color].hex,
                    color: getContrastTextColor(TAB_GROUP_COLORS[ws.color].hex),
                  }}
                >
                  {renderIcon(ws.icon)}
                </span>
                <div className="flex-1 min-w-0">
                  <div className="text-[13px] font-medium truncate flex items-center gap-1.5">
                    <span className="truncate">{ws.name}</span>
                    {ws.isPrivate ? (
                      <span className="text-[9px] px-1.5 py-0.5 rounded bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)] shrink-0">
                        {t('containers.ephemeralBadge')}
                      </span>
                    ) : ws.strictIsolation ? (
                      <span className="text-[9px] px-1.5 py-0.5 rounded bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] border border-amber-500/30 shrink-0">
                        {t('containers.strictBadge')}
                      </span>
                    ) : (
                      <span className="text-[9px] px-1.5 py-0.5 rounded bg-chrome-bg border border-chrome text-chrome-muted shrink-0">
                        {t('containers.isolatedBadge')}
                      </span>
                    )}
                    {(Boolean(ws.themeOverride) || Boolean(ws.accentOverride)) && (
                      <span
                        className="inline-flex items-center gap-0.5 text-[9px] px-1.5 py-0.5 rounded bg-accent-soft text-accent shrink-0"
                        title={t('workspace.customThemeBadge')}
                      >
                        <Palette className="w-2.5 h-2.5" />
                        {t('workspace.customThemeBadge')}
                      </span>
                    )}
                  </div>
                  <div className="text-[10px] text-chrome-muted">
                    {t('workspace.tabsCount', { count })}
                  </div>
                </div>
                <button
                  type="button"
                  title={t('containers.rename')}
                  aria-label={`${t('containers.rename')} ${ws.name}`}
                  onClick={(e) => {
                    e.stopPropagation();
                    startEdit(ws);
                  }}
                  className="p-1 rounded opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 hover:bg-chrome-bg text-chrome-muted hover:text-chrome"
                >
                  <Pencil className="w-3.5 h-3.5" />
                </button>
                {workspaces.length > 1 && !active && (
                  confirmDeleteWsId === ws.id ? (
                    <div
                      className="flex items-center gap-1 shrink-0"
                      onClick={(e) => e.stopPropagation()}
                    >
                      <button
                        type="button"
                        onClick={() => {
                          api.workspaces.delete(ws.id);
                          setConfirmDeleteWsId(null);
                        }}
                        className="px-2 py-0.5 rounded bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-fg)] text-[var(--aether-danger-fg)] text-[10px] font-semibold hover:opacity-90"
                      >
                        {t('common.delete')}
                      </button>
                      <button
                        type="button"
                        onClick={() => setConfirmDeleteWsId(null)}
                        className="px-1.5 py-0.5 rounded bg-chrome-elevated text-[10px]"
                      >
                        {t('common.cancel')}
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      aria-label={`${t('common.delete')} ${ws.name}`}
                      onClick={(e) => {
                        e.stopPropagation();
                        setConfirmDeleteWsId(ws.id);
                      }}
                      className="p-1 rounded opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  )
                )}
              </div>
            );
          })}
        </div>

        {!creating ? (
          <button
            type="button"
            onClick={() => {
              setEditingId(null);
              setCreating(true);
            }}
            className="w-full flex items-center justify-center gap-1.5 py-1.5 rounded-xl bg-chrome-bg hover:bg-chrome-hover border border-chrome text-[12px] font-medium"
          >
            <Plus className="w-3.5 h-3.5" />
            {t('workspace.new')}
          </button>
        ) : (
          <form onSubmit={handleCreate} className="p-2.5 rounded-xl bg-chrome-bg border border-chrome space-y-2">
            <input
              autoFocus
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder={t('workspace.namePlaceholder')}
              className="w-full px-2.5 py-1.5 rounded-lg bg-chrome-surface border border-chrome text-[12px] outline-none focus:border-accent"
            />
            <div className="flex items-center gap-1.5">
              {(Object.keys(TAB_GROUP_COLORS) as TabGroupColor[]).map((c) => (
                <button
                  key={c}
                  type="button"
                  aria-label={TAB_GROUP_COLORS[c].label}
                  aria-pressed={color === c}
                  title={TAB_GROUP_COLORS[c].label}
                  onClick={() => setColor(c)}
                  className={`w-4 h-4 rounded-full ${color === c ? 'ring-2 ring-[var(--aether-text)] scale-110' : ''}`}
                  style={{ backgroundColor: TAB_GROUP_COLORS[c].hex }}
                />
              ))}
            </div>
            <div className="flex items-center gap-1">
              {WORKSPACE_ICONS.map((ic) => (
                <button
                  key={ic}
                  type="button"
                  aria-label={ic}
                  aria-pressed={icon === ic}
                  onClick={() => setIcon(ic)}
                  className={`p-1.5 rounded-lg border ${
                    icon === ic
                      ? 'bg-accent text-[var(--aether-accent-fg)] border-accent'
                      : 'bg-chrome-surface border-chrome text-chrome-muted hover:text-chrome'
                  }`}
                >
                  {renderIcon(ic, 'w-3.5 h-3.5')}
                </button>
              ))}
            </div>
            <label className="flex items-center gap-2 text-[11px] text-chrome-muted cursor-pointer">
              <input
                type="checkbox"
                checked={isPrivate}
                onChange={(e) => setIsPrivate(e.target.checked)}
              />
              {t('workspace.privateSession')}
            </label>
            {!isPrivate && (
              <label className="flex items-start gap-2 text-[11px] text-chrome-muted cursor-pointer">
                <input
                  type="checkbox"
                  checked={strictIsolation}
                  onChange={(e) => setStrictIsolation(e.target.checked)}
                  className="mt-0.5"
                />
                <span>
                  <span className="block text-chrome font-medium">
                    {t('containers.strictIsolationLabel')}
                  </span>
                  <span className="block text-[10px] text-chrome-muted">
                    {t('containers.strictIsolationHint')}
                  </span>
                </span>
              </label>
            )}
            <WorkspaceThemeOverrideFields
              themeOverride={themeOverride}
              onThemeOverrideChange={setThemeOverride}
              accentOverride={accentOverride}
              onAccentOverrideChange={setAccentOverride}
            />
            <div className="flex gap-1.5">
              <button
                type="submit"
                className="flex-1 py-1.5 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[12px] font-medium"
              >
                {t('workspace.create')}
              </button>
              <button
                type="button"
                onClick={() => setCreating(false)}
                className="px-3 py-1.5 rounded-lg bg-chrome-elevated text-[12px]"
              >
                {t('common.cancel')}
              </button>
            </div>
          </form>
        )}

        {/* Saved Session Snapshots */}
        <div className="pt-2.5 border-t border-chrome space-y-2">
          <div className="text-[11px] font-semibold uppercase tracking-wider text-chrome-muted px-1">
            {t('sessions.title')}
          </div>

          <form onSubmit={handleSaveSession} className="flex gap-1.5">
            <input
              value={sessionName}
              onChange={(e) => setSessionName(e.target.value)}
              placeholder={t('sessions.namePlaceholder')}
              className="flex-1 px-2.5 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
            />
            <button
              type="submit"
              aria-label={t('sessions.saveCurrent')}
              title={t('sessions.saveCurrent')}
              className="px-2.5 py-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-medium hover:opacity-90 shrink-0"
            >
              <Save className="w-3.5 h-3.5" />
            </button>
          </form>

          {sessions.length === 0 ? (
            <div className="text-[11px] text-chrome-muted px-1 py-1">
              {t('sessions.empty')}
            </div>
          ) : (
            <div className="space-y-1 max-h-36 overflow-y-auto">
              {sessions.map((s) => (
                <div
                  key={s.id}
                  className="group flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-[12px]"
                >
                  <div className="min-w-0 flex-1">
                    <div className="font-medium truncate">{s.name}</div>
                    <div className="text-[10px] text-chrome-muted">
                      {t('workspace.tabsCount', { count: s.tabs.length })}
                    </div>
                  </div>
                  <button
                    type="button"
                    aria-label={`${t('sessions.restore')}: ${s.name}`}
                    title={t('sessions.restore')}
                    onClick={async () => {
                      await aetherExtras.restoreSession(s.id);
                      showToast(`${t('sessions.restoredToast')}: ${s.name}`, 'success');
                      setActivePopover('none');
                    }}
                    className="p-1.5 rounded-lg hover:bg-chrome-hover text-accent"
                  >
                    <RotateCcw className="w-3.5 h-3.5" />
                  </button>
                  <button
                    type="button"
                    aria-label={`${t('common.delete')}: ${s.name}`}
                    title={t('common.delete')}
                    onClick={async () => {
                      await aetherExtras.deleteSession(s.id);
                      setSessions((prev) => prev.filter((x) => x.id !== s.id));
                    }}
                    className="p-1.5 rounded-lg hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
