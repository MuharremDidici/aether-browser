import React, { useEffect } from 'react';
import { Layers, Plus } from 'lucide-react';
import type { ExternalAgentPolicy, TabGroupColor, WorkspaceTunnelLane } from '@shared/types';
import { useApi, usePopoverState, useSettingsCore, useTabsList, useToast } from '../../store/useBrowserStore';
import { tl, useI18n } from '../../i18n';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { GROUP_COLOR_I18N_KEYS } from '../../utils/workspace';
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
import { WorkspaceStripScopeBar } from './workspace/WorkspaceStripScopeBar';
import { useWorkspaceHandlers } from './workspace/useWorkspaceHandlers';
import { useWorkspacePopoverState } from './workspace/useWorkspacePopoverState';

export const WorkspacePopover: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { workspaces, activeWorkspaceId, workspaceTabs, tabs, tabStripScope } = useTabsList();
  const { activePopover, setActivePopover } = usePopoverState();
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

  const handlers = useWorkspaceHandlers({
    api,
    settings,
    workspaces,
    activeWorkspace,
    activeWorkspaceId,
    workspaceTabs,
    effectiveRuleWsId,
    state,
    dispatch,
    setActivePopover,
    showToast,
    t,
    lang,
  });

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
        <div className="w-7 h-7 rounded-ae-md bg-tonal-teal-soft text-tonal-on-teal-soft flex items-center justify-center">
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
          className="flex items-stretch gap-1 p-1 rounded-ae-lg bg-tonal-surface-high"
        >
          <button
            id="aether-ws-tab-workspaces"
            type="button"
            role="tab"
            tabIndex={tabMode === 'workspaces' ? 0 : -1}
            aria-selected={tabMode === 'workspaces'}
            aria-controls="aether-ws-tabpanel-workspaces"
            onClick={() => dispatch({ type: 'setTabMode', value: 'workspaces' })}
            className={`flex-auto min-w-0 inline-flex items-center justify-center gap-1 py-1.5 px-2 rounded-ae-md text-caption font-semibold leading-tight text-center transition-colors ${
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
            className={`flex-auto min-w-0 inline-flex items-center justify-center gap-1 py-1.5 px-2 rounded-ae-md text-caption font-semibold leading-tight text-center transition-colors ${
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
                      onSubmit={(e) => void handlers.handleSaveEdit(e)}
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
                    onSwitch={() => void handlers.handleSwitchWorkspace(ws.id)}
                    onToggleBiometricLock={() => void handlers.handleToggleBiometricLock(ws)}
                    onStartEdit={() => handlers.startEdit(ws)}
                    onRequestDelete={() =>
                      dispatch({ type: 'setConfirmDeleteWsId', value: ws.id })
                    }
                    onConfirmDelete={() => void handlers.handleDeleteWorkspace(ws.id)}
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
                onSubmit={(e) => void handlers.handleCreate(e)}
                onCancel={() => dispatch({ type: 'setCreating', value: false })}
                t={t}
              />
            )}

            <WorkspaceStripScopeBar
              api={api}
              currentStripScope={currentStripScope}
              showToast={showToast}
              t={t}
            />

            <WorkspaceAdvancedSection
              expanded={advancedOpen}
              onToggleExpanded={() => dispatch({ type: 'toggleAdvanced' })}
              activeWorkspace={activeWorkspace}
              workspaces={workspaces}
              agentPolicies={agentPolicies}
              effectiveRouteMode={
                activeWorkspace ? handlers.resolveEffectiveRouteMode(activeWorkspace) : 'direct'
              }
              allRoutingRules={allRoutingRules}
              routerExpanded={routing.expanded}
              effectiveRuleWsId={effectiveRuleWsId}
              ruleMatchType={routing.matchType}
              rulePattern={routing.pattern}
              ruleBehavior={routing.behavior}
              testRouteUrl={routing.testUrl}
              testRouteResult={routing.testResult}
              onChangeRouteMode={handlers.handleChangeRouteMode}
              onChangeAgentPolicy={handlers.handleChangeAgentPolicy}
              onToggleBiometricLock={(ws) => void handlers.handleToggleBiometricLock(ws)}
              onChangeLockOnBlur={handlers.handleChangeLockOnBlur}
              onChangeAutoLockMinutes={handlers.handleChangeAutoLockMinutes}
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
              onAddRoutingRule={(e) => void handlers.handleAddRoutingRule(e)}
              onRemoveRoutingRule={(ws, ruleId) => void handlers.handleRemoveRoutingRule(ws, ruleId)}
              onTestRoute={(e) => void handlers.handleTestRoute(e)}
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
            onSaveSession={(e) => void handlers.handleSaveSession(e)}
            onRestoreSession={(s) => void handlers.handleRestoreSession(s)}
            onRequestDeleteSession={(value) =>
              dispatch({ type: 'setConfirmDeleteSessionId', value })
            }
            onConfirmDeleteSession={(id) => void handlers.handleDeleteSession(id)}
            t={t}
          />
        )}
      </div>
    </AnchoredPopover>
  );
};
