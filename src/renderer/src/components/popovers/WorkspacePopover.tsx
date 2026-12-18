import React, { useEffect, useState } from 'react';
import {
  Check,
  ChevronDown,
  ChevronRight,
  Fingerprint,
  Layers,
  Lock,
  Network,
  Palette,
  Pencil,
  Plus,
  RotateCcw,
  Route,
  Save,
  Trash2,
  Unlock,
} from 'lucide-react';
import {
  TAB_GROUP_COLORS,
  createDefaultSpaceRoutingRule,
  normalizeWorkspaceRouteMode,
} from '@shared/constants';
import type {
  SessionSnapshot,
  SpaceRouteBehavior,
  SpaceRouteMatchType,
  SpaceRouteTestResult,
  SpaceRoutingRule,
  TabGroupColor,
  ThemeMode,
  Workspace,
  WorkspaceRouteMode,
} from '@shared/types';
import {
  useApi,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { formatDate, formatTime } from '../../utils/format';
import {
  ACCENT_PRESETS,
  THEME_DEFINITIONS,
  getContrastTextColor,
  getGroupColorHex,
  normalizeHexColor,
} from '../../utils/theme';
import { GROUP_COLOR_I18N_KEYS, getLocalizedWorkspaceName } from '../../utils/workspace';
import { AnchoredPopover } from '../AnchoredPopover';
import { Checkbox } from '../Checkbox';
import { renderWorkspaceIcon } from '../chrome/ToolbarPrimitives';
import {
  ariaLabelButtonSelector,
  popoverTriggerSelector,
  usePopoverAnchorRect,
} from './usePopoverAnchor';

const ROUTE_MODES: ReadonlyArray<{ id: WorkspaceRouteMode; label: string }> = [
  { id: 'direct', label: 'Direct' },
  { id: 'doh3-only', label: 'DoH3Only' },
  { id: 'dpi-ech-bypass', label: 'DpiEchBypass' },
  { id: 'tor', label: 'Tor' },
  { id: 'wire-guard', label: 'WireGuard' },
  { id: 'custom-proxy', label: 'CustomProxy' },
];

const WORKSPACE_ICONS = [
  'globe',
  'briefcase',
  'book-open',
  'layers',
  'shield',
  'code',
  'home',
  'sparkles',
  'music',
  'gamepad',
] as const;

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
  const [expanded, setExpanded] = useState(
    () => Boolean(themeOverride) || Boolean(accentOverride)
  );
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
  const hasOverride = Boolean(themeOverride) || Boolean(accentOverride);

  return (
    <div className="rounded-[12px] bg-[var(--aether-tonal-surface)]/75 overflow-hidden">
      <button
        type="button"
        aria-expanded={expanded}
        onClick={() => setExpanded((v) => !v)}
        className="w-full flex items-center justify-between gap-2 px-2.5 py-2 text-[11px] font-medium text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors"
      >
        <span className="inline-flex items-center gap-1.5 min-w-0">
          <Palette className="w-3.5 h-3.5 text-accent shrink-0" />
          <span className="truncate">{t('workspace.appearanceSection')}</span>
          {hasOverride && (
            <span className="w-1.5 h-1.5 rounded-full bg-accent shrink-0" />
          )}
        </span>
        {expanded ? (
          <ChevronDown className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
        ) : (
          <ChevronRight className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
        )}
      </button>

      {expanded && (
        <div className="px-2.5 pb-2.5 pt-2 border-t border-chrome space-y-2.5">
          <label className="block space-y-1">
            <span className="text-[11px] font-medium text-chrome-muted">
              {t('workspace.themeOverride')}
            </span>
            <select
              aria-label={t('workspace.themeOverride')}
              value={themeOverride}
              onChange={(e) => onThemeOverrideChange(e.target.value as ThemeMode | '')}
              className="aether-input w-full px-2.5 py-1.5 text-[11.5px]"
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
            <span className="block text-[11px] font-medium text-chrome-muted">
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
                className={`px-2 py-0.5 rounded-md border text-[11px] font-medium transition-colors ${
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
                    className={`w-4 h-4 rounded-full flex items-center justify-center transition-transform ${
                      selected
                        ? 'ring-2 ring-[var(--aether-text)] scale-110'
                        : 'opacity-85 hover:opacity-100'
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
                  className="relative flex items-center justify-center w-7 h-7 rounded-lg border border-chrome overflow-hidden cursor-pointer shrink-0"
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
                  className="aether-input flex-1 min-w-0 px-2.5 py-1 text-[11px] font-mono"
                />
                {normalizedHex && (
                  <span
                    className="px-1.5 py-0.5 rounded-md text-[10.5px] font-mono font-semibold shrink-0"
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
                <p className="text-[11px] text-[var(--aether-danger-fg)]">
                  {t('workspace.invalidHex')}
                </p>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
};

export const WorkspacePopover: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { workspaces, activeWorkspaceId, workspaceTabs, tabs, tabStripScope } = useTabsCore();
  const { activePopover, setActivePopover } = useOverlayCore();
  const { showToast } = useToast();
  const { t, lang } = useI18n();

  const [tabMode, setTabMode] = useState<'workspaces' | 'sessions'>('workspaces');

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
  const [editRouteMode, setEditRouteMode] = useState<WorkspaceRouteMode>('direct');
  const [editBiometricLockOnBlur, setEditBiometricLockOnBlur] = useState(false);

  const [routerExpanded, setRouterExpanded] = useState(false);
  const [ruleTargetWsId, setRuleTargetWsId] = useState<string>('');
  const [ruleMatchType, setRuleMatchType] = useState<SpaceRouteMatchType>('domain');
  const [rulePattern, setRulePattern] = useState('');
  const [ruleBehavior, setRuleBehavior] = useState<SpaceRouteBehavior>('switch-and-open');
  const [testRouteUrl, setTestRouteUrl] = useState('');
  const [testRouteResult, setTestRouteResult] = useState<SpaceRouteTestResult | null>(null);

  const [sessions, setSessions] = useState<SessionSnapshot[]>([]);
  const [sessionName, setSessionName] = useState('');
  const [confirmDeleteWsId, setConfirmDeleteWsId] = useState<string | null>(null);
  const [confirmDeleteSessionId, setConfirmDeleteSessionId] = useState<string | null>(null);

  const isOpen = activePopover === 'workspace';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    popoverTriggerSelector('workspace'),
    ariaLabelButtonSelector(t('workspace.title')),
  ]);

  useEffect(() => {
    if (!isOpen) {
      setConfirmDeleteWsId(null);
      setConfirmDeleteSessionId(null);
      setCreating(false);
      setEditingId(null);
      return;
    }
    let active = true;
    api.sessions
      .list()
      .then((list) => {
        if (active) setSessions(list);
      })
      .catch(() => {
        if (active) showToast(t('common.actionFailed'), 'error');
      });
    return () => {
      active = false;
    };
  }, [isOpen, api, showToast, t]);

  if (!isOpen) return null;

  const startEdit = (ws: Workspace) => {
    setCreating(false);
    setConfirmDeleteWsId(null);
    setEditingId(ws.id);
    setEditName(getLocalizedWorkspaceName(ws, t));
    setEditColor(ws.color);
    setEditIcon(ws.icon);
    setEditIsPrivate(ws.isPrivate);
    setEditStrictIsolation(Boolean(ws.strictIsolation));
    setEditThemeOverride(ws.themeOverride ?? '');
    setEditAccentOverride(ws.accentOverride ?? '');
    setEditRouteMode(normalizeWorkspaceRouteMode(ws.routeMode));
    setEditBiometricLockOnBlur(Boolean(ws.biometricLockOnBlur));
  };

  const handleSaveEdit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!editingId) return;
    const trimmed = editName.trim();
    if (!trimmed) return;
    try {
      await api.workspaces.update(editingId, {
        name: trimmed,
        color: editColor,
        icon: editIcon,
        ...(editIsPrivate ? {} : { strictIsolation: editStrictIsolation }),
        themeOverride: editThemeOverride,
        accentOverride: editAccentOverride,
        routeMode: editRouteMode,
        biometricLockOnBlur: editBiometricLockOnBlur,
      });
      setEditingId(null);
      showToast(`${t('common.save')}: ${trimmed}`, 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleCreate = async (e: React.FormEvent) => {
    e.preventDefault();
    const label = name.trim() || (isPrivate ? t('containers.private') : t('workspace.new'));
    try {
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
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleSwitchWorkspace = async (workspaceId: string) => {
    try {
      await api.workspaces.switch(workspaceId);
      setActivePopover('none');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleDeleteWorkspace = async (workspaceId: string) => {
    try {
      await api.workspaces.delete(workspaceId);
      setConfirmDeleteWsId(null);
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const activeWorkspace = workspaces.find((w) => w.id === activeWorkspaceId);
  const currentStripScope =
    settings.tabStripScope === 'unified' || tabStripScope === 'unified'
      ? 'unified'
      : 'workspace';
  const effectiveRuleWsId =
    ruleTargetWsId && workspaces.some((w) => w.id === ruleTargetWsId)
      ? ruleTargetWsId
      : activeWorkspaceId;
  const allRoutingRules: Array<{ workspace: Workspace; rule: SpaceRoutingRule }> = workspaces.flatMap(
    (w) => (w.routingRules ?? []).map((rule) => ({ workspace: w, rule }))
  );

  const handleToggleBiometricLock = async (ws: Workspace) => {
    try {
      if (ws.lockedByBiometric) {
        await api.workspaces.unlock?.(ws.id);
      } else {
        await api.workspaces.lock?.(ws.id);
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleAddRoutingRule = async (e: React.FormEvent) => {
    e.preventDefault();
    const pattern = rulePattern.trim();
    if (!pattern) return;
    const targetWs = workspaces.find((w) => w.id === effectiveRuleWsId);
    if (!targetWs) return;
    const newRule = createDefaultSpaceRoutingRule(
      targetWs.id,
      pattern,
      ruleMatchType,
      ruleBehavior
    );
    const nextRules = [...(targetWs.routingRules ?? []), newRule];
    try {
      if (api.workspaces.setRoutingRules) {
        await api.workspaces.setRoutingRules(targetWs.id, nextRules);
      } else {
        await api.workspaces.update(targetWs.id, { routingRules: nextRules });
      }
      setRulePattern('');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleRemoveRoutingRule = async (ws: Workspace, ruleId: string) => {
    const nextRules = (ws.routingRules ?? []).filter((r) => r.id !== ruleId);
    try {
      if (api.workspaces.setRoutingRules) {
        await api.workspaces.setRoutingRules(ws.id, nextRules);
      } else {
        await api.workspaces.update(ws.id, { routingRules: nextRules });
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleTestRoute = async (e: React.FormEvent) => {
    e.preventDefault();
    const url = testRouteUrl.trim();
    if (!url) return;
    try {
      const normalized = /^https?:\/\//i.test(url) ? url : `https://${url}`;
      const res = await api.workspaces.testRoute?.(normalized, activeWorkspaceId);
      setTestRouteResult(res ?? { action: 'no-match' });
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleSaveSession = async (e: React.FormEvent) => {
    e.preventDefault();
    if (activeWorkspace?.isPrivate) {
      showToast(t('common.actionFailed'), 'error');
      return;
    }
    const label =
      sessionName.trim() || `${t('sessions.title')} ${formatTime(Date.now(), lang)}`;
    const fallbackTabs = workspaceTabs
      .filter((tab) => !tab.isPrivate)
      .map((tab) => ({ url: tab.url, title: tab.title }));
    try {
      await api.sessions.save(label, fallbackTabs);
      const updated = await api.sessions.list();
      setSessions(updated);
      setSessionName('');
      showToast(`${t('sessions.savedToast')}: ${label}`, 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleRestoreSession = async (session: SessionSnapshot) => {
    try {
      await api.sessions.restore(session.id);
      showToast(`${t('sessions.restoredToast')}: ${session.name}`, 'success');
      setActivePopover('none');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleDeleteSession = async (sessionId: string) => {
    try {
      await api.sessions.delete(sessionId);
      setSessions((prev) => prev.filter((x) => x.id !== sessionId));
      setConfirmDeleteSessionId(null);
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={() => setActivePopover('none')}
      ariaLabel={t('workspace.title')}
      anchorRect={anchorRect}
      align="start"
      widthClassName="w-[388px] max-w-[calc(100vw-16px)]"
      closeLabel={t('common.close')}
      icon={
        <div className="w-7 h-7 rounded-[10px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
          <Layers className="w-3.5 h-3.5" />
        </div>
      }
      title={t('workspace.title')}
      footer={
        tabMode === 'workspaces' && !creating && !editingId ? (
          <button
            type="button"
            onClick={() => {
              setEditingId(null);
              setCreating(true);
            }}
            className="aether-btn-secondary w-full py-1.5 text-[12px]"
          >
            <Plus className="w-3.5 h-3.5 text-accent" />
            {t('workspace.new')}
          </button>
        ) : undefined
      }
    >
      <div className="p-3.5 space-y-3">
        {/* Segmented Tab Switcher: Workspaces vs Sessions */}
        <div
          role="tablist"
          aria-label={t('workspace.title')}
          onKeyDown={(e) => {
            if (
              e.key !== 'ArrowLeft' &&
              e.key !== 'ArrowRight' &&
              e.key !== 'Home' &&
              e.key !== 'End'
            ) {
              return;
            }
            e.preventDefault();
            const nextMode: 'workspaces' | 'sessions' =
              e.key === 'Home'
                ? 'workspaces'
                : e.key === 'End'
                  ? 'sessions'
                  : tabMode === 'workspaces'
                    ? 'sessions'
                    : 'workspaces';
            setTabMode(nextMode);
            const targetBtn = e.currentTarget.querySelector<HTMLButtonElement>(
              `#aether-ws-tab-${nextMode}`
            );
            targetBtn?.focus();
          }}
          className="grid grid-cols-2 gap-1 p-1 rounded-[12px] bg-[var(--aether-tonal-surface-high)]"
        >
          <button
            id="aether-ws-tab-workspaces"
            type="button"
            role="tab"
            tabIndex={tabMode === 'workspaces' ? 0 : -1}
            aria-selected={tabMode === 'workspaces'}
            aria-controls="aether-ws-tabpanel-workspaces"
            onClick={() => setTabMode('workspaces')}
            className={`py-1.5 px-2.5 rounded-[9px] text-[11.5px] font-semibold transition-colors whitespace-nowrap font-mono tabular-nums ${
              tabMode === 'workspaces'
                ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome shadow-[var(--aether-shadow-rest)]'
                : 'text-chrome-muted hover:text-chrome'
            }`}
          >
            {t('containers.title')} ({workspaces.length})
          </button>
          <button
            id="aether-ws-tab-sessions"
            type="button"
            role="tab"
            tabIndex={tabMode === 'sessions' ? 0 : -1}
            aria-selected={tabMode === 'sessions'}
            aria-controls="aether-ws-tabpanel-sessions"
            onClick={() => setTabMode('sessions')}
            className={`py-1.5 px-2.5 rounded-[9px] text-[11.5px] font-semibold transition-colors whitespace-nowrap font-mono tabular-nums ${
              tabMode === 'sessions'
                ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome shadow-[var(--aether-shadow-rest)]'
                : 'text-chrome-muted hover:text-chrome'
            }`}
          >
            {t('sessions.title')} ({sessions.length})
          </button>
        </div>

        {tabMode === 'workspaces' ? (
          <div
            id="aether-ws-tabpanel-workspaces"
            role="tabpanel"
            aria-labelledby="aether-ws-tab-workspaces"
            className="space-y-2"
          >
            <div className="space-y-1.5">
              {workspaces.map((ws) => {
                const count = tabs.filter((tab) => tab.workspaceId === ws.id).length;
                const active = ws.id === activeWorkspaceId;
                const isEditing = editingId === ws.id;
                const displayName = getLocalizedWorkspaceName(ws, t);
                const wsHex = normalizeHexColor(ws.accentOverride) ?? getGroupColorHex(ws.color);

                if (isEditing) {
                  return (
                    <form
                      key={ws.id}
                      onSubmit={(e) => void handleSaveEdit(e)}
                      className="p-3 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] ring-1 ring-[var(--aether-tonal-indigo)]/40 space-y-2.5"
                    >
                      <div className="aether-section-label text-[var(--aether-tonal-indigo)]">
                        {t('containers.edit')}
                      </div>
                      <input
                        autoFocus
                        aria-label={t('workspace.namePlaceholder')}
                        value={editName}
                        onChange={(e) => setEditName(e.target.value)}
                        placeholder={t('workspace.namePlaceholder')}
                        className="aether-input w-full px-2.5 py-1.5 text-[12px]"
                      />
                      <div className="flex items-center gap-1.5 flex-wrap">
                        {(Object.keys(TAB_GROUP_COLORS) as TabGroupColor[]).map((c) => {
                          const hex = getGroupColorHex(c);
                          const selected = editColor === c;
                          const colorLabel = t(GROUP_COLOR_I18N_KEYS[c]);
                          return (
                            <button
                              key={c}
                              type="button"
                              aria-label={colorLabel}
                              aria-pressed={selected}
                              title={colorLabel}
                              onClick={() => setEditColor(c)}
                              className={`w-5 h-5 rounded-full flex items-center justify-center transition-transform ${
                                selected ? 'ring-2 ring-[var(--aether-text)] scale-110' : 'opacity-85 hover:opacity-100'
                              }`}
                              style={{ backgroundColor: hex, color: getContrastTextColor(hex) }}
                            >
                              {selected && <Check className="w-3 h-3 stroke-[3]" />}
                            </button>
                          );
                        })}
                      </div>
                      <div className="grid grid-cols-5 gap-1">
                        {WORKSPACE_ICONS.map((ic) => (
                          <button
                            key={ic}
                            type="button"
                            aria-label={ic}
                            aria-pressed={editIcon === ic}
                            onClick={() => setEditIcon(ic)}
                            className={`h-8 rounded-[10px] flex items-center justify-center transition-colors ${
                              editIcon === ic
                                ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shadow-[var(--aether-shadow-rest)]'
                                : 'bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome'
                            }`}
                          >
                            {renderWorkspaceIcon(ic, 'w-3.5 h-3.5')}
                          </button>
                        ))}
                      </div>
                      {!editIsPrivate && (
                        <Checkbox
                          checked={editStrictIsolation}
                          onChange={setEditStrictIsolation}
                          label={t('containers.strictIsolationLabel')}
                          description={t('containers.strictIsolationHint')}
                        />
                      )}
                      <WorkspaceThemeOverrideFields
                        themeOverride={editThemeOverride}
                        onThemeOverrideChange={setEditThemeOverride}
                        accentOverride={editAccentOverride}
                        onAccentOverrideChange={setEditAccentOverride}
                      />
                      <label className="block space-y-1">
                        <span className="text-[11px] font-medium text-chrome-muted">
                          {t('spaces.routeModeLabel')}
                        </span>
                        <select
                          aria-label={t('spaces.routeModeLabel')}
                          value={editRouteMode}
                          onChange={(e) => setEditRouteMode(e.target.value as WorkspaceRouteMode)}
                          className="aether-input w-full px-2.5 py-1.5 text-[11.5px]"
                        >
                          {ROUTE_MODES.map((rm) => (
                            <option key={rm.id} value={rm.id}>
                              {rm.label}
                            </option>
                          ))}
                        </select>
                      </label>
                      <Checkbox
                        checked={editBiometricLockOnBlur}
                        onChange={setEditBiometricLockOnBlur}
                        label={t('spaces.lockOnBlur')}
                      />
                      <div className="flex gap-1.5 pt-0.5">
                        <button
                          type="submit"
                          className="inline-flex items-center justify-center gap-1.5 flex-1 py-1.5 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11.5px] font-semibold hover:opacity-95"
                        >
                          <Check className="w-3.5 h-3.5" />
                          {t('common.save')}
                        </button>
                        <button
                          type="button"
                          onClick={() => setEditingId(null)}
                          className="aether-btn-secondary px-3 py-1.5 text-[11.5px] rounded-[10px]"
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
                    className={`group relative flex items-center gap-2.5 px-3 py-2.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] transition-colors text-chrome ${
                      active
                        ? 'ring-1 ring-[var(--aether-tonal-indigo)]/55'
                        : 'hover:bg-[var(--aether-tonal-surface)]'
                    }`}
                  >
                    <button
                      type="button"
                      onClick={() => void handleSwitchWorkspace(ws.id)}
                      className="flex-1 min-w-0 flex items-center gap-2.5 text-left cursor-pointer rounded-lg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent-ring)]"
                    >
                      <span
                        className="flex items-center justify-center w-8 h-8 rounded-[10px] shrink-0 shadow-[var(--aether-shadow-rest)]"
                        style={{
                          backgroundColor: wsHex,
                          color: getContrastTextColor(wsHex),
                        }}
                      >
                        {renderWorkspaceIcon(ws.icon, 'w-4 h-4')}
                      </span>

                      <div className="flex-1 min-w-0">
                        <div className="flex items-center gap-1.5 min-w-0">
                          <span className="text-[12.5px] font-semibold truncate">{displayName}</span>
                          {(Boolean(ws.themeOverride) || Boolean(ws.accentOverride)) && (
                            <span
                              className="inline-flex items-center text-[var(--aether-tonal-teal)] shrink-0"
                              title={t('workspace.customThemeBadge')}
                            >
                              <Palette className="w-3 h-3" />
                            </span>
                          )}
                        </div>
                        <div className="flex items-center gap-1.5 mt-0.5 flex-wrap">
                          {ws.isPrivate ? (
                            <span className="aether-badge bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)]">
                              {t('containers.ephemeralBadge')}
                            </span>
                          ) : ws.strictIsolation ? (
                            <span className="aether-badge bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)]">
                              {t('containers.strictBadge')}
                            </span>
                          ) : (
                            <span className="text-[10.5px] text-chrome-muted">
                              {t('containers.isolatedBadge')}
                            </span>
                          )}
                        </div>
                      </div>

                      <span
                        className={`aether-badge font-mono tabular-nums shrink-0 ${
                          active
                            ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                            : 'bg-[var(--aether-tonal-surface)] text-chrome-secondary'
                        }`}
                      >
                        {t('workspace.tabsCount', { count })}
                      </span>
                    </button>

                    <div className="flex items-center gap-0.5 shrink-0">
                      <button
                        type="button"
                        title={
                          ws.lockedByBiometric
                            ? t('spaces.biometricUnlock')
                            : t('spaces.biometricLock')
                        }
                        aria-label={`${
                          ws.lockedByBiometric
                            ? t('spaces.biometricUnlock')
                            : t('spaces.biometricLock')
                        }: ${displayName}`}
                        onClick={() => void handleToggleBiometricLock(ws)}
                        className={`btn-ghost w-7 h-7 ${
                          ws.lockedByBiometric
                            ? 'text-accent opacity-100'
                            : 'opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100'
                        }`}
                      >
                        {ws.lockedByBiometric ? (
                          <Unlock className="w-3.5 h-3.5" />
                        ) : (
                          <Lock className="w-3.5 h-3.5" />
                        )}
                      </button>
                      <button
                        type="button"
                        title={t('containers.rename')}
                        aria-label={`${t('containers.rename')} ${displayName}`}
                        onClick={() => startEdit(ws)}
                        className="btn-ghost w-7 h-7 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100"
                      >
                        <Pencil className="w-3.5 h-3.5" />
                      </button>
                      {workspaces.length > 1 && !active && (
                        confirmDeleteWsId === ws.id ? (
                          <div className="flex items-center gap-1 shrink-0">
                            <button
                              type="button"
                              onClick={() => void handleDeleteWorkspace(ws.id)}
                              className="px-2 py-1 rounded-lg bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[11px] font-semibold hover:opacity-90"
                            >
                              {t('common.delete')}
                            </button>
                            <button
                              type="button"
                              onClick={() => setConfirmDeleteWsId(null)}
                              className="px-1.5 py-1 rounded-lg bg-[var(--aether-tonal-surface)] text-[11px]"
                            >
                              {t('common.cancel')}
                            </button>
                          </div>
                        ) : (
                          <button
                            type="button"
                            aria-label={`${t('common.delete')} ${displayName}`}
                            onClick={() => setConfirmDeleteWsId(ws.id)}
                            className="btn-ghost w-7 h-7 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 hover:bg-[var(--aether-danger-bg)] hover:text-[var(--aether-danger-fg)]"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        )
                      )}
                    </div>
                  </div>
                );
              })}
            </div>

            {creating && (
              <form
                onSubmit={(e) => void handleCreate(e)}
                className="p-3 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] ring-1 ring-[var(--aether-tonal-indigo)]/40 space-y-2.5"
              >
                <div className="aether-section-label text-[var(--aether-tonal-indigo)]">{t('workspace.new')}</div>
                <input
                  autoFocus
                  aria-label={t('workspace.namePlaceholder')}
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  placeholder={t('workspace.namePlaceholder')}
                  className="aether-input w-full px-2.5 py-1.5 text-[12px]"
                />
                <div className="flex items-center gap-1.5 flex-wrap">
                  {(Object.keys(TAB_GROUP_COLORS) as TabGroupColor[]).map((c) => {
                    const hex = getGroupColorHex(c);
                    const selected = color === c;
                    const colorLabel = t(GROUP_COLOR_I18N_KEYS[c]);
                    return (
                      <button
                        key={c}
                        type="button"
                        aria-label={colorLabel}
                        aria-pressed={selected}
                        title={colorLabel}
                        onClick={() => setColor(c)}
                        className={`w-5 h-5 rounded-full flex items-center justify-center transition-transform ${
                          selected ? 'ring-2 ring-[var(--aether-text)] scale-110' : 'opacity-85 hover:opacity-100'
                        }`}
                        style={{ backgroundColor: hex, color: getContrastTextColor(hex) }}
                      >
                        {selected && <Check className="w-3 h-3 stroke-[3]" />}
                      </button>
                    );
                  })}
                </div>
                <div className="grid grid-cols-5 gap-1">
                  {WORKSPACE_ICONS.map((ic) => (
                    <button
                      key={ic}
                      type="button"
                      aria-label={ic}
                      aria-pressed={icon === ic}
                      onClick={() => setIcon(ic)}
                      className={`h-8 rounded-[10px] flex items-center justify-center transition-colors ${
                        icon === ic
                          ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shadow-[var(--aether-shadow-rest)]'
                          : 'bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome'
                      }`}
                    >
                      {renderWorkspaceIcon(ic, 'w-3.5 h-3.5')}
                    </button>
                  ))}
                </div>
                <Checkbox
                  checked={isPrivate}
                  onChange={setIsPrivate}
                  label={t('workspace.privateSession')}
                />
                {!isPrivate && (
                  <Checkbox
                    checked={strictIsolation}
                    onChange={setStrictIsolation}
                    label={t('containers.strictIsolationLabel')}
                    description={t('containers.strictIsolationHint')}
                  />
                )}
                <WorkspaceThemeOverrideFields
                  themeOverride={themeOverride}
                  onThemeOverrideChange={setThemeOverride}
                  accentOverride={accentOverride}
                  onAccentOverrideChange={setAccentOverride}
                />
                <div className="flex gap-1.5 pt-0.5">
                  <button
                    type="submit"
                    className="inline-flex items-center justify-center gap-1.5 flex-1 py-1.5 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95"
                  >
                    {t('workspace.create')}
                  </button>
                  <button
                    type="button"
                    onClick={() => setCreating(false)}
                    className="aether-btn-secondary px-3 py-1.5 text-[12px] rounded-[10px]"
                  >
                    {t('common.cancel')}
                  </button>
                </div>
              </form>
            )}

            {/* Tab Strip Scope (Active Space Only vs Unified Container Strip) */}
            <div className="p-2.5 rounded-[12px] bg-[var(--aether-tonal-surface)]/75 space-y-1.5">
              <div className="flex items-center justify-between gap-2">
                <span className="text-[11px] font-semibold text-chrome">
                  {t('spaces.stripScopeLabel')}
                </span>
                <div
                  role="group"
                  aria-label={t('spaces.stripScopeLabel')}
                  className="inline-flex items-center rounded-lg bg-[var(--aether-tonal-surface-lowest)] border border-chrome p-0.5"
                >
                  <button
                    type="button"
                    aria-pressed={currentStripScope === 'workspace'}
                    onClick={() => void api.settings.update({ tabStripScope: 'workspace' })}
                    className={`px-2 py-0.5 rounded-md text-[10.5px] font-medium transition-colors ${
                      currentStripScope === 'workspace'
                        ? 'bg-accent-soft text-accent font-semibold'
                        : 'text-chrome-muted hover:text-chrome'
                    }`}
                  >
                    {t('spaces.scopeWorkspace')}
                  </button>
                  <button
                    type="button"
                    aria-pressed={currentStripScope === 'unified'}
                    onClick={() => void api.settings.update({ tabStripScope: 'unified' })}
                    className={`px-2 py-0.5 rounded-md text-[10.5px] font-medium transition-colors ${
                      currentStripScope === 'unified'
                        ? 'bg-accent-soft text-accent font-semibold'
                        : 'text-chrome-muted hover:text-chrome'
                    }`}
                  >
                    {t('spaces.scopeUnified')}
                  </button>
                </div>
              </div>
              <p className="text-[10.5px] text-chrome-muted leading-snug">
                {t('spaces.unifiedPrivacyNote')}
              </p>
            </div>

            {/* Active Space Network Lane & Biometric Lock Controls */}
            {activeWorkspace && (
              <div className="p-2.5 rounded-[12px] bg-[var(--aether-tonal-surface)]/75 space-y-2">
                <div className="flex items-center justify-between gap-2">
                  <span className="inline-flex items-center gap-1.5 text-[11px] font-semibold text-chrome">
                    <Network className="w-3.5 h-3.5 text-accent shrink-0" />
                    <span>{t('spaces.routeModeLabel')}</span>
                  </span>
                  <select
                    aria-label={t('spaces.routeModeLabel')}
                    value={normalizeWorkspaceRouteMode(activeWorkspace.routeMode)}
                    onChange={(e) =>
                      void api.workspaces.update(activeWorkspace.id, {
                        routeMode: e.target.value as WorkspaceRouteMode,
                      })
                    }
                    className="aether-input px-2 py-1 text-[11px]"
                  >
                    {ROUTE_MODES.map((rm) => (
                      <option key={rm.id} value={rm.id}>
                        {rm.label}
                      </option>
                    ))}
                  </select>
                </div>

                <div className="flex items-center justify-between gap-2 pt-1 border-t border-chrome/60">
                  <button
                    type="button"
                    aria-pressed={Boolean(activeWorkspace.lockedByBiometric)}
                    onClick={() => void handleToggleBiometricLock(activeWorkspace)}
                    className="inline-flex items-center gap-1.5 text-[11px] font-medium text-chrome hover:text-accent"
                  >
                    <Fingerprint className="w-3.5 h-3.5 text-accent shrink-0" />
                    <span>
                      {activeWorkspace.lockedByBiometric
                        ? t('spaces.biometricUnlock')
                        : t('spaces.biometricLock')}
                    </span>
                  </button>
                </div>

                <Checkbox
                  checked={Boolean(activeWorkspace.biometricLockOnBlur)}
                  onChange={(checked) =>
                    void api.workspaces.update(activeWorkspace.id, {
                      biometricLockOnBlur: checked,
                    })
                  }
                  label={t('spaces.lockOnBlur')}
                />
              </div>
            )}

            {/* Collapsible Space Auto-Router & Live URL Tester */}
            <div className="rounded-[12px] bg-[var(--aether-tonal-surface)]/75 overflow-hidden">
              <button
                type="button"
                aria-expanded={routerExpanded}
                onClick={() => setRouterExpanded((v) => !v)}
                className="w-full flex items-center justify-between gap-2 px-2.5 py-2 text-[11px] font-medium text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors"
              >
                <span className="inline-flex items-center gap-1.5 min-w-0">
                  <Route className="w-3.5 h-3.5 text-accent shrink-0" />
                  <span className="truncate">{t('router.title')}</span>
                  {allRoutingRules.length > 0 && (
                    <span className="px-1.5 py-0.5 rounded-full bg-accent-soft text-accent text-[10px] font-mono tabular-nums">
                      {allRoutingRules.length}
                    </span>
                  )}
                </span>
                {routerExpanded ? (
                  <ChevronDown className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
                ) : (
                  <ChevronRight className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
                )}
              </button>

              {routerExpanded && (
                <div className="px-2.5 pb-2.5 pt-2 border-t border-chrome space-y-2.5">
                  <p className="text-[10.5px] text-chrome-muted leading-snug">{t('router.desc')}</p>
                  <p className="text-[10px] text-[var(--aether-tonal-teal)] leading-snug">
                    {t('router.oauthGuardNote')}
                  </p>

                  {allRoutingRules.length > 0 && (
                    <div className="space-y-1">
                      {allRoutingRules.map(({ workspace: ruleWs, rule }) => (
                        <div
                          key={rule.id}
                          className="flex items-center justify-between gap-1.5 px-2 py-1 rounded-lg bg-[var(--aether-tonal-surface-lowest)] border border-chrome text-[11px]"
                        >
                          <div className="min-w-0 flex-1">
                            <div className="font-mono truncate text-chrome">{rule.pattern}</div>
                            <div className="text-[10px] text-chrome-muted truncate">
                              {getLocalizedWorkspaceName(ruleWs, t)} · {rule.matchType} · {rule.behavior}
                            </div>
                          </div>
                          <button
                            type="button"
                            aria-label={`${t('common.delete')} ${rule.pattern}`}
                            onClick={() => void handleRemoveRoutingRule(ruleWs, rule.id)}
                            className="btn-ghost w-6 h-6 hover:bg-[var(--aether-danger-bg)] hover:text-[var(--aether-danger-fg)] shrink-0"
                          >
                            <Trash2 className="w-3 h-3" />
                          </button>
                        </div>
                      ))}
                    </div>
                  )}

                  <form onSubmit={(e) => void handleAddRoutingRule(e)} className="space-y-1.5">
                    <div className="grid grid-cols-2 gap-1.5">
                      <select
                        aria-label={t('workspace.title')}
                        value={effectiveRuleWsId}
                        onChange={(e) => setRuleTargetWsId(e.target.value)}
                        className="aether-input px-2 py-1 text-[11px]"
                      >
                        {workspaces.map((w) => (
                          <option key={w.id} value={w.id}>
                            {getLocalizedWorkspaceName(w, t)}
                          </option>
                        ))}
                      </select>
                      <select
                        aria-label={t('router.matchDomain')}
                        value={ruleMatchType}
                        onChange={(e) => setRuleMatchType(e.target.value as SpaceRouteMatchType)}
                        className="aether-input px-2 py-1 text-[11px]"
                      >
                        <option value="domain">{t('router.matchDomain')}</option>
                        <option value="glob">{t('router.matchGlob')}</option>
                        <option value="regex">{t('router.matchRegex')}</option>
                      </select>
                    </div>
                    <div className="flex gap-1.5">
                      <input
                        aria-label={t('router.patternPlaceholder')}
                        value={rulePattern}
                        onChange={(e) => setRulePattern(e.target.value)}
                        placeholder={t('router.patternPlaceholder')}
                        className="aether-input flex-1 min-w-0 px-2 py-1 text-[11px] font-mono"
                      />
                      <select
                        aria-label={t('router.behaviorSwitch')}
                        value={ruleBehavior}
                        onChange={(e) => setRuleBehavior(e.target.value as SpaceRouteBehavior)}
                        className="aether-input px-2 py-1 text-[11px]"
                      >
                        <option value="switch-and-open">{t('router.behaviorSwitch')}</option>
                        <option value="open-in-background">{t('router.behaviorBackground')}</option>
                        <option value="ask">{t('router.behaviorAsk')}</option>
                      </select>
                    </div>
                    <button
                      type="submit"
                      className="aether-btn-secondary w-full py-1 text-[11px] font-semibold"
                    >
                      <Plus className="w-3 h-3 text-accent" />
                      {t('router.addRule')}
                    </button>
                  </form>

                  <form
                    onSubmit={(e) => void handleTestRoute(e)}
                    className="pt-1.5 border-t border-chrome/60 space-y-1.5"
                  >
                    <div className="flex gap-1.5">
                      <input
                        aria-label={t('router.testUrl')}
                        value={testRouteUrl}
                        onChange={(e) => setTestRouteUrl(e.target.value)}
                        placeholder="https://example.com"
                        className="aether-input flex-1 min-w-0 px-2 py-1 text-[11px] font-mono"
                      />
                      <button
                        type="submit"
                        className="px-2.5 py-1 rounded-lg bg-accent-soft text-accent text-[11px] font-semibold shrink-0 hover:opacity-90"
                      >
                        {t('router.testUrl')}
                      </button>
                    </div>
                    {testRouteResult && (
                      <div
                        data-route-test-result="true"
                        className="px-2 py-1 rounded-lg bg-[var(--aether-tonal-surface-lowest)] border border-chrome text-[10.5px] text-chrome-secondary"
                      >
                        {testRouteResult.action === 'no-match'
                          ? t('router.testNoMatch')
                          : testRouteResult.action === 'bypassed-oauth'
                            ? t('router.oauthGuardNote')
                            : `${testRouteResult.action}: ${
                                getLocalizedWorkspaceName(
                                  workspaces.find((w) => w.id === testRouteResult.targetWorkspaceId),
                                  t
                                )
                              }`}
                      </div>
                    )}
                  </form>
                </div>
              )}
            </div>
          </div>
        ) : (
          <div
            id="aether-ws-tabpanel-sessions"
            role="tabpanel"
            aria-labelledby="aether-ws-tab-sessions"
            className="space-y-2.5"
          >
            <form onSubmit={(e) => void handleSaveSession(e)} className="flex gap-1.5">
              <input
                aria-label={t('sessions.namePlaceholder')}
                value={sessionName}
                onChange={(e) => setSessionName(e.target.value)}
                disabled={Boolean(activeWorkspace?.isPrivate)}
                placeholder={t('sessions.namePlaceholder')}
                className="aether-input flex-1 min-w-0 px-2.5 py-1.5 text-[12px] disabled:opacity-50"
              />
              <button
                type="submit"
                disabled={Boolean(activeWorkspace?.isPrivate)}
                aria-label={t('sessions.saveCurrent')}
                title={t('sessions.saveCurrent')}
                className="inline-flex items-center justify-center px-3 py-1.5 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 disabled:opacity-45 shrink-0"
              >
                <Save className="w-3.5 h-3.5" />
              </button>
            </form>

            {sessions.length === 0 ? (
              <div className="text-[12px] text-chrome-muted px-2 py-8 text-center">
                {t('sessions.empty')}
              </div>
            ) : (
              <div className="space-y-1.5">
                {sessions.map((s) => (
                  <div
                    key={s.id}
                    className="group flex items-center justify-between gap-2 px-3 py-2.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] transition-colors"
                  >
                    <div className="min-w-0 flex-1">
                      <div className="font-semibold truncate text-chrome">{s.name}</div>
                      <div className="text-[11px] text-chrome-muted truncate font-mono tabular-nums">
                        {t('workspace.tabsCount', { count: s.tabs.length })} ·{' '}
                        {formatDate(s.createdAt, lang)}
                      </div>
                    </div>
                    <button
                      type="button"
                      aria-label={`${t('sessions.restore')}: ${s.name}`}
                      title={t('sessions.restore')}
                      onClick={() => void handleRestoreSession(s)}
                      className="btn-ghost w-7 h-7 text-[var(--aether-tonal-teal)] shrink-0"
                    >
                      <RotateCcw className="w-3.5 h-3.5" />
                    </button>
                    {confirmDeleteSessionId === s.id ? (
                      <div className="flex items-center gap-1 shrink-0">
                        <button
                          type="button"
                          onClick={() => void handleDeleteSession(s.id)}
                          className="px-2 py-1 rounded-lg bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[11px] font-semibold"
                        >
                          {t('common.delete')}
                        </button>
                        <button
                          type="button"
                          onClick={() => setConfirmDeleteSessionId(null)}
                          className="px-1.5 py-1 rounded-lg bg-[var(--aether-tonal-surface)] text-[11px]"
                        >
                          {t('common.cancel')}
                        </button>
                      </div>
                    ) : (
                      <button
                        type="button"
                        aria-label={`${t('common.delete')}: ${s.name}`}
                        title={t('common.delete')}
                        onClick={() => setConfirmDeleteSessionId(s.id)}
                        className="btn-ghost w-7 h-7 hover:bg-[var(--aether-danger-bg)] hover:text-[var(--aether-danger-fg)] shrink-0"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    )}
                  </div>
                ))}
              </div>
            )}
          </div>
        )}
      </div>
    </AnchoredPopover>
  );
};
