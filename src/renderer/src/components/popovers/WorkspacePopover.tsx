import React, { useEffect, useState } from 'react';
import { Bot, Fingerprint, Layers, Network, Plus } from 'lucide-react';
import { createDefaultSpaceRoutingRule, normalizeWorkspaceRouteMode } from '@shared/constants';
import type {
  ExternalAgentPolicy,
  SessionSnapshot,
  SpaceRouteBehavior,
  SpaceRouteMatchType,
  SpaceRouteTestResult,
  SpaceRoutingRule,
  TabGroupColor,
  ThemeMode,
  Workspace,
  WorkspaceRouteMode,
  WorkspaceTunnelLane,
} from '@shared/types';
import {
  CapabilityGate,
  useApi,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { tl, useI18n } from '../../i18n';
import { formatTime } from '../../utils/format';
import { GROUP_COLOR_I18N_KEYS, getLocalizedWorkspaceName } from '../../utils/workspace';
import { AnchoredPopover } from '../AnchoredPopover';
import { Checkbox } from '../Checkbox';
import {
  ariaLabelButtonSelector,
  popoverTriggerSelector,
  usePopoverAnchorRect,
} from './usePopoverAnchor';
import { WorkspaceCardRow } from './workspace/WorkspaceCardRow';
import {
  BIOMETRIC_AUTO_LOCK_OPTIONS,
  ROUTE_MODES,
  WorkspaceForm,
  formatBiometricAutoLockOption,
  formatRouteModeLabel,
} from './workspace/WorkspaceForm';
import { WorkspaceRoutingSection } from './workspace/WorkspaceRoutingSection';
import { WorkspaceSessionsSection } from './workspace/WorkspaceSessionsSection';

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
  const [editBiometricAutoLockMinutes, setEditBiometricAutoLockMinutes] = useState(0);

  const [routerExpanded, setRouterExpanded] = useState(false);
  const [ruleTargetWsId, setRuleTargetWsId] = useState<string>('');
  const [ruleMatchType, setRuleMatchType] = useState<SpaceRouteMatchType>('domain');
  const [rulePattern, setRulePattern] = useState('');
  const [ruleBehavior, setRuleBehavior] = useState<SpaceRouteBehavior>('switch-and-open');
  const [testRouteUrl, setTestRouteUrl] = useState('');
  const [testRouteResult, setTestRouteResult] = useState<SpaceRouteTestResult | null>(null);

  const [sessions, setSessions] = useState<SessionSnapshot[]>([]);
  const [workspaceLanes, setWorkspaceLanes] = useState<Record<string, WorkspaceTunnelLane>>({});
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
    if (typeof api.tunnel.getWorkspaceLanes === 'function') {
      api.tunnel
        .getWorkspaceLanes()
        .then((lanes) => {
          if (!active || !Array.isArray(lanes)) return;
          const map: Record<string, WorkspaceTunnelLane> = {};
          for (const lane of lanes) {
            if (lane?.workspaceId) {
              map[lane.workspaceId] = lane;
            }
          }
          setWorkspaceLanes(map);
        })
        .catch(() => {});
    }
    return () => {
      active = false;
    };
  }, [isOpen, api, showToast, t]);

  if (!isOpen) return null;

  const getColorLabel = (c: TabGroupColor) => t(GROUP_COLOR_I18N_KEYS[c]);
  const agentPolicies: ReadonlyArray<{ id: ExternalAgentPolicy; label: string }> = [
    { id: 'blocked', label: tl(t, 'pilot.policyBlocked', 'Blocked') },
    { id: 'read-only', label: tl(t, 'pilot.policyReadOnly', 'Read-Only') },
    {
      id: 'interactive-with-checkpoints',
      label: tl(t, 'pilot.policyCheckpoints', 'Interactive + Checkpoints'),
    },
    {
      id: 'autonomous-localhost',
      label: tl(t, 'pilot.policyAutonomous', 'Autonomous (Localhost)'),
    },
  ];

  const hasConfiguredCustomProxy = () => Boolean(settings.tunnel?.customProxyUrl?.trim());

  const showCustomProxyMissingToast = () => {
    showToast(
      tl(
        t,
        'workspaces.customProxyMissingHint',
        'Configure a custom proxy URL in Tunnel settings first.'
      ),
      'error'
    );
  };

  const resolveEffectiveRouteMode = (ws: Workspace): WorkspaceRouteMode => {
    const lane = workspaceLanes[ws.id];
    if (lane?.mode) {
      return normalizeWorkspaceRouteMode(lane.mode);
    }
    return normalizeWorkspaceRouteMode(ws.routeMode);
  };

  const syncWorkspaceLane = async (workspaceId: string, routeMode: WorkspaceRouteMode) => {
    if (routeMode === 'wire-guard') return;
    if (routeMode === 'direct') {
      await api.tunnel.removeWorkspaceLane?.(workspaceId);
      setWorkspaceLanes((prev) => {
        const next = { ...prev };
        delete next[workspaceId];
        return next;
      });
    } else {
      const rawProxy =
        routeMode === 'custom-proxy' ? settings.tunnel?.customProxyUrl?.trim() : undefined;
      const customProxyUrl = rawProxy && !rawProxy.includes('***') ? rawProxy : undefined;
      const saved = await api.tunnel.setWorkspaceLane?.({
        workspaceId,
        mode: routeMode,
        ...(customProxyUrl ? { customProxyUrl } : {}),
      });
      if (saved?.workspaceId) {
        setWorkspaceLanes((prev) => ({ ...prev, [saved.workspaceId]: saved }));
      }
    }
  };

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
    setEditRouteMode(resolveEffectiveRouteMode(ws));
    setEditBiometricLockOnBlur(Boolean(ws.biometricLockOnBlur));
    setEditBiometricAutoLockMinutes(ws.biometricAutoLockMinutes ?? 0);
  };

  const handleSaveEdit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!editingId) return;
    const trimmed = editName.trim();
    if (!trimmed) return;
    const nextRouteMode: WorkspaceRouteMode =
      editRouteMode === 'wire-guard' ? 'direct' : editRouteMode;
    if (nextRouteMode === 'custom-proxy' && !hasConfiguredCustomProxy()) {
      showCustomProxyMissingToast();
      return;
    }
    try {
      await api.workspaces.update(editingId, {
        name: trimmed,
        color: editColor,
        icon: editIcon,
        ...(editIsPrivate ? {} : { strictIsolation: editStrictIsolation }),
        themeOverride: editThemeOverride,
        accentOverride: editAccentOverride,
        routeMode: nextRouteMode,
        biometricLockOnBlur: editBiometricLockOnBlur,
        biometricAutoLockMinutes: editBiometricAutoLockMinutes,
      });
      await syncWorkspaceLane(editingId, nextRouteMode);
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
      if (ws.lockedByBiometric) await api.workspaces.unlock?.(ws.id);
      else await api.workspaces.lock?.(ws.id);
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
      if (api.workspaces.setRoutingRules) await api.workspaces.setRoutingRules(targetWs.id, nextRules);
      else await api.workspaces.update(targetWs.id, { routingRules: nextRules });
      setRulePattern('');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleRemoveRoutingRule = async (ws: Workspace, ruleId: string) => {
    const nextRules = (ws.routingRules ?? []).filter((r) => r.id !== ruleId);
    try {
      if (api.workspaces.setRoutingRules) await api.workspaces.setRoutingRules(ws.id, nextRules);
      else await api.workspaces.update(ws.id, { routingRules: nextRules });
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
      setSessionName('');
      showToast(`${t('sessions.savedToast')}: ${label}`, 'success');
      try {
        setSessions(await api.sessions.list());
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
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
      size="lg"
      closeLabel={t('common.close')}
      icon={
        <div className="w-7 h-7 rounded-ae-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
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
            className="aether-btn-secondary w-full py-1.5 text-caption"
          >
            <Plus className="w-3.5 h-3.5 text-accent" />
            {t('workspace.new')}
          </button>
        ) : undefined
      }
    >
      <div className="p-3.5 space-y-3">
        <div
          role="tablist"
          aria-label={t('workspace.title')}
          onKeyDown={(e) => {
            if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight' && e.key !== 'Home' && e.key !== 'End') {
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
            e.currentTarget.querySelector<HTMLButtonElement>(`#aether-ws-tab-${nextMode}`)?.focus();
          }}
          className="flex items-stretch gap-1 p-1 rounded-ae-lg bg-[var(--aether-tonal-surface-high)]"
        >
          <button
            id="aether-ws-tab-workspaces"
            type="button"
            role="tab"
            tabIndex={tabMode === 'workspaces' ? 0 : -1}
            aria-selected={tabMode === 'workspaces'}
            aria-controls="aether-ws-tabpanel-workspaces"
            onClick={() => setTabMode('workspaces')}
            className={`flex-auto min-w-0 inline-flex items-center justify-center gap-1 py-1.5 px-2 rounded-ae-md text-micro font-semibold leading-tight text-center transition-colors ${
              tabMode === 'workspaces'
                ? 'bg-tonal-tile text-chrome shadow-ae-rest'
                : 'text-chrome-muted hover:text-chrome'
            }`}
          >
            <span className="min-w-0 break-words">{t('containers.title')}</span>
            <span className="shrink-0 font-mono text-micro font-medium tabular-nums text-chrome-muted">
              ({workspaces.length})
            </span>
          </button>
          <button
            id="aether-ws-tab-sessions"
            type="button"
            role="tab"
            tabIndex={tabMode === 'sessions' ? 0 : -1}
            aria-selected={tabMode === 'sessions'}
            aria-controls="aether-ws-tabpanel-sessions"
            onClick={() => setTabMode('sessions')}
            className={`flex-auto min-w-0 inline-flex items-center justify-center gap-1 py-1.5 px-2 rounded-ae-md text-micro font-semibold leading-tight text-center transition-colors ${
              tabMode === 'sessions'
                ? 'bg-tonal-tile text-chrome shadow-ae-rest'
                : 'text-chrome-muted hover:text-chrome'
            }`}
          >
            <span className="min-w-0 break-words">{t('sessions.title')}</span>
            <span className="shrink-0 font-mono text-micro font-medium tabular-nums text-chrome-muted">
              ({sessions.length})
            </span>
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

                if (editingId === ws.id) {
                  return (
                    <WorkspaceForm
                      key={ws.id}
                      mode="edit"
                      heading={t('containers.edit')}
                      name={editName}
                      color={editColor}
                      icon={editIcon}
                      isPrivate={editIsPrivate}
                      strictIsolation={editStrictIsolation}
                      themeOverride={editThemeOverride}
                      accentOverride={editAccentOverride}
                      routeMode={editRouteMode}
                      biometricLockOnBlur={editBiometricLockOnBlur}
                      biometricAutoLockMinutes={editBiometricAutoLockMinutes}
                      submitLabel={t('common.save')}
                      getColorLabel={getColorLabel}
                      onNameChange={setEditName}
                      onColorChange={setEditColor}
                      onIconChange={setEditIcon}
                      onStrictIsolationChange={setEditStrictIsolation}
                      onThemeOverrideChange={setEditThemeOverride}
                      onAccentOverrideChange={setEditAccentOverride}
                      onRouteModeChange={setEditRouteMode}
                      onBiometricLockOnBlurChange={setEditBiometricLockOnBlur}
                      onBiometricAutoLockMinutesChange={setEditBiometricAutoLockMinutes}
                      onSubmit={(e) => void handleSaveEdit(e)}
                      onCancel={() => setEditingId(null)}
                      t={t}
                    />
                  );
                }

                return (
                  <WorkspaceCardRow
                    key={ws.id}
                    ws={ws}
                    tabCount={count}
                    active={active}
                    canDelete={workspaces.length > 1 && !active}
                    confirmDelete={confirmDeleteWsId === ws.id}
                    onSwitch={() => void handleSwitchWorkspace(ws.id)}
                    onToggleBiometricLock={() => void handleToggleBiometricLock(ws)}
                    onStartEdit={() => startEdit(ws)}
                    onRequestDelete={() => setConfirmDeleteWsId(ws.id)}
                    onConfirmDelete={() => void handleDeleteWorkspace(ws.id)}
                    onCancelDelete={() => setConfirmDeleteWsId(null)}
                    t={t}
                  />
                );
              })}
            </div>

            {creating && (
              <WorkspaceForm
                mode="create"
                heading={t('workspace.new')}
                name={name}
                color={color}
                icon={icon}
                isPrivate={isPrivate}
                strictIsolation={strictIsolation}
                themeOverride={themeOverride}
                accentOverride={accentOverride}
                submitLabel={t('workspace.create')}
                getColorLabel={getColorLabel}
                onNameChange={setName}
                onColorChange={setColor}
                onIconChange={setIcon}
                onIsPrivateChange={setIsPrivate}
                onStrictIsolationChange={setStrictIsolation}
                onThemeOverrideChange={setThemeOverride}
                onAccentOverrideChange={setAccentOverride}
                onSubmit={(e) => void handleCreate(e)}
                onCancel={() => setCreating(false)}
                t={t}
              />
            )}

            <div className="p-2.5 rounded-ae-lg bg-[color-mix(in_srgb,var(--aether-tonal-surface)_75%,transparent)] space-y-1.5">
              <div className="flex items-center justify-between gap-2">
                <span className="text-micro font-semibold text-chrome">{t('spaces.stripScopeLabel')}</span>
                <div
                  role="group"
                  aria-label={t('spaces.stripScopeLabel')}
                  className="inline-flex items-center rounded-ae-md bg-[var(--aether-tonal-surface-lowest)] border border-chrome p-0.5"
                >
                  <button
                    type="button"
                    aria-pressed={currentStripScope === 'workspace'}
                    onClick={() => void api.settings.update({ tabStripScope: 'workspace' })}
                    className={`px-2 py-0.5 rounded-ae-sm text-micro font-medium transition-colors ${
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
                    className={`px-2 py-0.5 rounded-ae-sm text-micro font-medium transition-colors ${
                      currentStripScope === 'unified'
                        ? 'bg-accent-soft text-accent font-semibold'
                        : 'text-chrome-muted hover:text-chrome'
                    }`}
                  >
                    {t('spaces.scopeUnified')}
                  </button>
                </div>
              </div>
              <p className="text-micro text-chrome-muted leading-snug">{t('spaces.unifiedPrivacyNote')}</p>
            </div>

            {activeWorkspace && (
              <div className="p-2.5 rounded-ae-lg bg-[color-mix(in_srgb,var(--aether-tonal-surface)_75%,transparent)] space-y-2">
                <div className="flex items-center justify-between gap-2">
                  <span className="inline-flex items-center gap-1.5 text-micro font-semibold text-chrome">
                    <Network className="w-3.5 h-3.5 text-accent shrink-0" />
                    <span>{t('spaces.routeModeLabel')}</span>
                  </span>
                  <select
                    aria-label={t('spaces.routeModeLabel')}
                    value={resolveEffectiveRouteMode(activeWorkspace)}
                    onChange={(e) => {
                      const nextMode = e.target.value as WorkspaceRouteMode;
                      if (nextMode === 'wire-guard') return;
                      if (nextMode === 'custom-proxy' && !hasConfiguredCustomProxy()) {
                        showCustomProxyMissingToast();
                        return;
                      }
                      void (async () => {
                        try {
                          await api.workspaces.update(activeWorkspace.id, {
                            routeMode: nextMode,
                          });
                          await syncWorkspaceLane(activeWorkspace.id, nextMode);
                        } catch {
                          showToast(t('common.actionFailed'), 'error');
                        }
                      })();
                    }}
                    className="aether-input px-2 py-1 text-micro"
                  >
                    {ROUTE_MODES.map((rm) => (
                      <option key={rm.id} value={rm.id} disabled={rm.disabled}>
                        {formatRouteModeLabel(rm, t)}
                      </option>
                    ))}
                  </select>
                </div>
                <div className="flex items-center justify-between gap-2 pt-1 border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)]">
                  <span className="inline-flex items-center gap-1.5 text-micro font-semibold text-chrome min-w-0">
                    <Bot className="w-3.5 h-3.5 text-accent shrink-0" />
                    <span className="truncate">
                      {tl(t, 'pilot.externalAgentPolicy', 'External Agent Access')}
                    </span>
                  </span>
                  <select
                    aria-label={tl(t, 'pilot.externalAgentPolicy', 'External Agent Access')}
                    disabled={activeWorkspace.isPrivate}
                    value={
                      activeWorkspace.isPrivate
                        ? 'blocked'
                        : (activeWorkspace.externalAgentPolicy ?? 'read-only')
                    }
                    onChange={(e) =>
                      void api.workspaces
                        .update(activeWorkspace.id, {
                          externalAgentPolicy: e.target.value as ExternalAgentPolicy,
                        })
                        .catch(() => showToast(t('common.actionFailed'), 'error'))
                    }
                    className="aether-input px-2 py-1 text-micro disabled:opacity-60 disabled:cursor-not-allowed max-w-[175px]"
                  >
                    {agentPolicies.map((pol) => (
                      <option key={pol.id} value={pol.id}>
                        {pol.label}
                      </option>
                    ))}
                  </select>
                </div>
                <div className="flex items-center justify-between gap-2 pt-1 border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)]">
                  <button
                    type="button"
                    aria-pressed={Boolean(activeWorkspace.lockedByBiometric)}
                    onClick={() => void handleToggleBiometricLock(activeWorkspace)}
                    className="inline-flex items-center gap-1.5 text-micro font-medium text-chrome hover:text-accent"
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
                    void api.workspaces
                      .update(activeWorkspace.id, {
                        biometricLockOnBlur: checked,
                      })
                      .catch(() => showToast(t('common.actionFailed'), 'error'))
                  }
                  label={t('spaces.lockOnBlur')}
                />
                <div className="flex items-center justify-between gap-2 pt-1 border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)]">
                  <span className="text-micro font-medium text-chrome-muted min-w-0 truncate">
                    {tl(
                      t,
                      'workspaces.biometricAutoLockMinutes',
                      'Auto-lock after inactivity (minutes)'
                    )}
                  </span>
                  <select
                    aria-label={tl(
                      t,
                      'workspaces.biometricAutoLockMinutes',
                      'Auto-lock after inactivity (minutes)'
                    )}
                    value={activeWorkspace.biometricAutoLockMinutes ?? 0}
                    onChange={(e) =>
                      void api.workspaces
                        .update(activeWorkspace.id, {
                          biometricAutoLockMinutes: Number(e.target.value),
                        })
                        .catch(() => showToast(t('common.actionFailed'), 'error'))
                    }
                    className="aether-input px-2 py-1 text-micro shrink-0"
                  >
                    {Array.from(
                      new Set<number>([
                        ...BIOMETRIC_AUTO_LOCK_OPTIONS,
                        Math.max(0, activeWorkspace.biometricAutoLockMinutes ?? 0),
                      ])
                    )
                      .sort((a, b) => a - b)
                      .map((mins) => (
                        <option key={mins} value={mins}>
                          {formatBiometricAutoLockOption(mins, t)}
                        </option>
                      ))}
                  </select>
                </div>
              </div>
            )}

            <CapabilityGate feature="spaceRouterEnabled">
              <WorkspaceRoutingSection
                workspaces={workspaces}
                allRoutingRules={allRoutingRules}
                routerExpanded={routerExpanded}
                effectiveRuleWsId={effectiveRuleWsId}
                ruleMatchType={ruleMatchType}
                rulePattern={rulePattern}
                ruleBehavior={ruleBehavior}
                testRouteUrl={testRouteUrl}
                testRouteResult={testRouteResult}
                onToggleExpanded={() => setRouterExpanded((v) => !v)}
                onRuleTargetWsChange={setRuleTargetWsId}
                onRuleMatchTypeChange={setRuleMatchType}
                onRulePatternChange={setRulePattern}
                onRuleBehaviorChange={setRuleBehavior}
                onTestRouteUrlChange={setTestRouteUrl}
                onAddRoutingRule={(e) => void handleAddRoutingRule(e)}
                onRemoveRoutingRule={(ws, ruleId) => void handleRemoveRoutingRule(ws, ruleId)}
                onTestRoute={(e) => void handleTestRoute(e)}
                t={t}
              />
            </CapabilityGate>
          </div>
        ) : (
          <WorkspaceSessionsSection
            sessions={sessions}
            sessionName={sessionName}
            isPrivateWorkspace={Boolean(activeWorkspace?.isPrivate)}
            confirmDeleteSessionId={confirmDeleteSessionId}
            lang={lang}
            onSessionNameChange={setSessionName}
            onSaveSession={(e) => void handleSaveSession(e)}
            onRestoreSession={(s) => void handleRestoreSession(s)}
            onRequestDeleteSession={setConfirmDeleteSessionId}
            onConfirmDeleteSession={(id) => void handleDeleteSession(id)}
            t={t}
          />
        )}
      </div>
    </AnchoredPopover>
  );
};
