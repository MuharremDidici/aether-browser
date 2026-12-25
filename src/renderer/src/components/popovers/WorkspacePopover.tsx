import React, { useEffect } from 'react';
import { Layers, Plus } from 'lucide-react';
import { createDefaultSpaceRoutingRule, normalizeWorkspaceRouteMode } from '@shared/constants';
import type {
  ExternalAgentPolicy,
  SessionSnapshot,
  TabGroupColor,
  Workspace,
  WorkspaceRouteMode,
  WorkspaceTunnelLane,
} from '@shared/types';
import {
  useApi,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { tl, useI18n } from '../../i18n';
import { formatTime } from '../../utils/format';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { GROUP_COLOR_I18N_KEYS, getLocalizedWorkspaceName } from '../../utils/workspace';
import { AnchoredPopover } from '../AnchoredPopover';
import {
  ariaLabelButtonSelector,
  popoverTriggerSelector,
  usePopoverAnchorRect,
} from './usePopoverAnchor';
import { WorkspaceAdvancedSection } from './workspace/WorkspaceAdvancedSection';
import { WorkspaceCardRow } from './workspace/WorkspaceCardRow';
import { WorkspaceForm } from './workspace/WorkspaceForm';
import { WorkspaceSessionsSection } from './workspace/WorkspaceSessionsSection';
import { useWorkspacePopoverState } from './workspace/useWorkspacePopoverState';

export const WorkspacePopover: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { workspaces, activeWorkspaceId, workspaceTabs, tabs, tabStripScope } = useTabsCore();
  const { activePopover, setActivePopover } = useOverlayCore();
  const { showToast } = useToast();
  const { t, lang } = useI18n();

  const [state, dispatch] = useWorkspacePopoverState();
  const {
    tabMode,
    creating,
    advancedOpen,
    createDraft,
    editDraft,
    routing,
    sessions,
    workspaceLanes,
    sessionName,
    confirmDeleteWsId,
    confirmDeleteSessionId,
  } = state;

  const isOpen = activePopover === 'workspace';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    popoverTriggerSelector('workspace'),
    ariaLabelButtonSelector(t('workspace.title')),
  ]);

  useEffect(() => {
    if (!isOpen) {
      dispatch({ type: 'resetOnClose' });
      return;
    }
    let active = true;
    api.sessions
      .list()
      .then((list) => {
        if (active) dispatch({ type: 'setSessions', value: list });
      })
      .catch((err) => {
        logIgnoredError('WorkspacePopover.listSessions', err);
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
          dispatch({ type: 'setWorkspaceLanes', value: map });
        })
        .catch((err) => {
          logIgnoredError('WorkspacePopover.getWorkspaceLanes', err);
        });
    }
    return () => {
      active = false;
    };
  }, [isOpen, api, showToast, t, dispatch]);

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
      dispatch({ type: 'deleteWorkspaceLane', workspaceId });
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
        dispatch({ type: 'upsertWorkspaceLane', lane: saved });
      }
    }
  };

  const startEdit = (ws: Workspace) => {
    dispatch({
      type: 'startEdit',
      ws,
      localizedName: getLocalizedWorkspaceName(ws, t),
      routeMode: resolveEffectiveRouteMode(ws),
    });
  };

  const handleSaveEdit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!editDraft.id) return;
    const trimmed = editDraft.name.trim();
    if (!trimmed) return;
    const nextRouteMode: WorkspaceRouteMode =
      editDraft.routeMode === 'wire-guard' ? 'direct' : editDraft.routeMode;
    if (nextRouteMode === 'custom-proxy' && !hasConfiguredCustomProxy()) {
      showCustomProxyMissingToast();
      return;
    }
    try {
      await api.workspaces.update(editDraft.id, {
        name: trimmed,
        color: editDraft.color,
        icon: editDraft.icon,
        ...(editDraft.isPrivate ? {} : { strictIsolation: editDraft.strictIsolation }),
        themeOverride: editDraft.themeOverride,
        accentOverride: editDraft.accentOverride,
        routeMode: nextRouteMode,
        biometricLockOnBlur: editDraft.biometricLockOnBlur,
        biometricAutoLockMinutes: editDraft.biometricAutoLockMinutes,
      });
      await syncWorkspaceLane(editDraft.id, nextRouteMode);
      dispatch({ type: 'closeEdit' });
      showToast(t('workspace.savedToast', { name: trimmed }), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleCreate = async (e: React.FormEvent) => {
    e.preventDefault();
    const label =
      createDraft.name.trim() ||
      (createDraft.isPrivate ? t('containers.private') : t('workspace.new'));
    try {
      const created = await api.workspaces.create(
        label,
        createDraft.isPrivate ? 'shield' : createDraft.icon,
        createDraft.color,
        createDraft.isPrivate,
        createDraft.isPrivate ? false : createDraft.strictIsolation,
        createDraft.themeOverride || undefined,
        createDraft.accentOverride || undefined
      );
      await api.workspaces.switch(created.id);
      dispatch({ type: 'resetCreate' });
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
      dispatch({ type: 'setConfirmDeleteWsId', value: null });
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
    routing.targetWsId && workspaces.some((w) => w.id === routing.targetWsId)
      ? routing.targetWsId
      : activeWorkspaceId;
  const allRoutingRules = workspaces.flatMap((w) =>
    (w.routingRules ?? []).map((rule) => ({ workspace: w, rule }))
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
    const pattern = routing.pattern.trim();
    if (!pattern) return;
    const targetWs = workspaces.find((w) => w.id === effectiveRuleWsId);
    if (!targetWs) return;
    const newRule = createDefaultSpaceRoutingRule(
      targetWs.id,
      pattern,
      routing.matchType,
      routing.behavior
    );
    const nextRules = [...(targetWs.routingRules ?? []), newRule];
    try {
      if (api.workspaces.setRoutingRules) {
        await api.workspaces.setRoutingRules(targetWs.id, nextRules);
      } else {
        await api.workspaces.update(targetWs.id, { routingRules: nextRules });
      }
      dispatch({ type: 'patchRouting', patch: { pattern: '' } });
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
    const url = routing.testUrl.trim();
    if (!url) return;
    try {
      const normalized = /^https?:\/\//i.test(url) ? url : `https://${url}`;
      const res = await api.workspaces.testRoute?.(normalized, activeWorkspaceId);
      dispatch({ type: 'patchRouting', patch: { testResult: res ?? { action: 'no-match' } } });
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
      dispatch({ type: 'setSessionName', value: '' });
      showToast(`${t('sessions.savedToast')}: ${label}`, 'success');
      try {
        dispatch({ type: 'setSessions', value: await api.sessions.list() });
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
      dispatch({ type: 'removeSession', id: sessionId });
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
        tabMode === 'workspaces' && !creating && !editDraft.id ? (
          <button
            type="button"
            onClick={() => dispatch({ type: 'openCreate' })}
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
            dispatch({ type: 'setTabMode', value: nextMode });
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
            onClick={() => dispatch({ type: 'setTabMode', value: 'workspaces' })}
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
            onClick={() => dispatch({ type: 'setTabMode', value: 'sessions' })}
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

                if (editDraft.id === ws.id) {
                  return (
                    <WorkspaceForm
                      key={ws.id}
                      mode="edit"
                      heading={t('containers.edit')}
                      name={editDraft.name}
                      color={editDraft.color}
                      icon={editDraft.icon}
                      isPrivate={editDraft.isPrivate}
                      strictIsolation={editDraft.strictIsolation}
                      themeOverride={editDraft.themeOverride}
                      accentOverride={editDraft.accentOverride}
                      routeMode={editDraft.routeMode}
                      biometricLockOnBlur={editDraft.biometricLockOnBlur}
                      biometricAutoLockMinutes={editDraft.biometricAutoLockMinutes}
                      submitLabel={t('common.save')}
                      getColorLabel={getColorLabel}
                      onNameChange={(value) => dispatch({ type: 'patchEdit', patch: { name: value } })}
                      onColorChange={(value) => dispatch({ type: 'patchEdit', patch: { color: value } })}
                      onIconChange={(value) => dispatch({ type: 'patchEdit', patch: { icon: value } })}
                      onStrictIsolationChange={(value) =>
                        dispatch({ type: 'patchEdit', patch: { strictIsolation: value } })
                      }
                      onThemeOverrideChange={(value) =>
                        dispatch({ type: 'patchEdit', patch: { themeOverride: value } })
                      }
                      onAccentOverrideChange={(value) =>
                        dispatch({ type: 'patchEdit', patch: { accentOverride: value } })
                      }
                      onRouteModeChange={(value) =>
                        dispatch({ type: 'patchEdit', patch: { routeMode: value } })
                      }
                      onBiometricLockOnBlurChange={(value) =>
                        dispatch({ type: 'patchEdit', patch: { biometricLockOnBlur: value } })
                      }
                      onBiometricAutoLockMinutesChange={(value) =>
                        dispatch({ type: 'patchEdit', patch: { biometricAutoLockMinutes: value } })
                      }
                      onSubmit={(e) => void handleSaveEdit(e)}
                      onCancel={() => dispatch({ type: 'closeEdit' })}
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
                    onRequestDelete={() =>
                      dispatch({ type: 'setConfirmDeleteWsId', value: ws.id })
                    }
                    onConfirmDelete={() => void handleDeleteWorkspace(ws.id)}
                    onCancelDelete={() => dispatch({ type: 'setConfirmDeleteWsId', value: null })}
                    t={t}
                  />
                );
              })}
            </div>

            {creating && (
              <WorkspaceForm
                mode="create"
                heading={t('workspace.new')}
                name={createDraft.name}
                color={createDraft.color}
                icon={createDraft.icon}
                isPrivate={createDraft.isPrivate}
                strictIsolation={createDraft.strictIsolation}
                themeOverride={createDraft.themeOverride}
                accentOverride={createDraft.accentOverride}
                submitLabel={t('workspace.create')}
                getColorLabel={getColorLabel}
                onNameChange={(value) => dispatch({ type: 'patchCreate', patch: { name: value } })}
                onColorChange={(value) => dispatch({ type: 'patchCreate', patch: { color: value } })}
                onIconChange={(value) => dispatch({ type: 'patchCreate', patch: { icon: value } })}
                onIsPrivateChange={(value) =>
                  dispatch({ type: 'patchCreate', patch: { isPrivate: value } })
                }
                onStrictIsolationChange={(value) =>
                  dispatch({ type: 'patchCreate', patch: { strictIsolation: value } })
                }
                onThemeOverrideChange={(value) =>
                  dispatch({ type: 'patchCreate', patch: { themeOverride: value } })
                }
                onAccentOverrideChange={(value) =>
                  dispatch({ type: 'patchCreate', patch: { accentOverride: value } })
                }
                onSubmit={(e) => void handleCreate(e)}
                onCancel={() => dispatch({ type: 'setCreating', value: false })}
                t={t}
              />
            )}

            <div className="p-2.5 rounded-ae-lg bg-[color-mix(in_srgb,var(--aether-tonal-surface)_75%,transparent)] space-y-1.5">
              <div className="flex items-center justify-between gap-2">
                <span className="text-micro font-semibold text-chrome">
                  {t('spaces.stripScopeLabel')}
                </span>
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
              <p className="text-micro text-chrome-muted leading-snug">
                {t('spaces.unifiedPrivacyNote')}
              </p>
            </div>

            <WorkspaceAdvancedSection
              expanded={advancedOpen}
              onToggleExpanded={() => dispatch({ type: 'toggleAdvanced' })}
              activeWorkspace={activeWorkspace}
              workspaces={workspaces}
              agentPolicies={agentPolicies}
              effectiveRouteMode={activeWorkspace ? resolveEffectiveRouteMode(activeWorkspace) : 'direct'}
              allRoutingRules={allRoutingRules}
              routerExpanded={routing.expanded}
              effectiveRuleWsId={effectiveRuleWsId}
              ruleMatchType={routing.matchType}
              rulePattern={routing.pattern}
              ruleBehavior={routing.behavior}
              testRouteUrl={routing.testUrl}
              testRouteResult={routing.testResult}
              onChangeRouteMode={(nextMode) => {
                if (!activeWorkspace || nextMode === 'wire-guard') return;
                if (nextMode === 'custom-proxy' && !hasConfiguredCustomProxy()) {
                  showCustomProxyMissingToast();
                  return;
                }
                void (async () => {
                  try {
                    await api.workspaces.update(activeWorkspace.id, { routeMode: nextMode });
                    await syncWorkspaceLane(activeWorkspace.id, nextMode);
                  } catch {
                    showToast(t('common.actionFailed'), 'error');
                  }
                })();
              }}
              onChangeAgentPolicy={(policy) => {
                if (!activeWorkspace) return;
                void api.workspaces
                  .update(activeWorkspace.id, { externalAgentPolicy: policy })
                  .catch(() => showToast(t('common.actionFailed'), 'error'));
              }}
              onToggleBiometricLock={(ws) => void handleToggleBiometricLock(ws)}
              onChangeLockOnBlur={(checked) => {
                if (!activeWorkspace) return;
                void api.workspaces
                  .update(activeWorkspace.id, { biometricLockOnBlur: checked })
                  .catch(() => showToast(t('common.actionFailed'), 'error'));
              }}
              onChangeAutoLockMinutes={(mins) => {
                if (!activeWorkspace) return;
                void api.workspaces
                  .update(activeWorkspace.id, { biometricAutoLockMinutes: mins })
                  .catch(() => showToast(t('common.actionFailed'), 'error'));
              }}
              onToggleRouterExpanded={() => dispatch({ type: 'toggleRouterExpanded' })}
              onRuleTargetWsChange={(id) =>
                dispatch({ type: 'patchRouting', patch: { targetWsId: id } })
              }
              onRuleMatchTypeChange={(matchType) =>
                dispatch({ type: 'patchRouting', patch: { matchType } })
              }
              onRulePatternChange={(pattern) =>
                dispatch({ type: 'patchRouting', patch: { pattern } })
              }
              onRuleBehaviorChange={(behavior) =>
                dispatch({ type: 'patchRouting', patch: { behavior } })
              }
              onTestRouteUrlChange={(testUrl) =>
                dispatch({ type: 'patchRouting', patch: { testUrl } })
              }
              onAddRoutingRule={(e) => void handleAddRoutingRule(e)}
              onRemoveRoutingRule={(ws, ruleId) => void handleRemoveRoutingRule(ws, ruleId)}
              onTestRoute={(e) => void handleTestRoute(e)}
              t={t}
            />
          </div>
        ) : (
          <WorkspaceSessionsSection
            sessions={sessions}
            sessionName={sessionName}
            isPrivateWorkspace={Boolean(activeWorkspace?.isPrivate)}
            confirmDeleteSessionId={confirmDeleteSessionId}
            lang={lang}
            onSessionNameChange={(value) => dispatch({ type: 'setSessionName', value })}
            onSaveSession={(e) => void handleSaveSession(e)}
            onRestoreSession={(s) => void handleRestoreSession(s)}
            onRequestDeleteSession={(value) =>
              dispatch({ type: 'setConfirmDeleteSessionId', value })
            }
            onConfirmDeleteSession={(id) => void handleDeleteSession(id)}
            t={t}
          />
        )}
      </div>
    </AnchoredPopover>
  );
};
