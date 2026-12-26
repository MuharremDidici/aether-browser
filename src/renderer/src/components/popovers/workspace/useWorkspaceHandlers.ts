import type React from 'react';
import { useEffect, useRef } from 'react';
import { createDefaultSpaceRoutingRule, normalizeWorkspaceRouteMode } from '@shared/constants';
import type { AetherAPI } from '@shared/ipc';
import type {
  BrowserSettings,
  ExternalAgentPolicy,
  SessionSnapshot,
  Tab,
  Workspace,
  WorkspaceRouteMode,
} from '@shared/types';
import { tl } from '../../../i18n';
import { formatTime } from '../../../utils/format';
import { fireAndForgetIpc } from '../../../utils/ipcHelpers';
import { getLocalizedWorkspaceName } from '../../../utils/workspace';
import type { WorkspacePopoverAction, WorkspacePopoverState } from './useWorkspacePopoverState';

interface UseWorkspaceHandlersParams {
  api: AetherAPI;
  settings: BrowserSettings;
  workspaces: Workspace[];
  activeWorkspace: Workspace | undefined;
  activeWorkspaceId: string;
  workspaceTabs: Tab[];
  effectiveRuleWsId: string;
  state: WorkspacePopoverState;
  dispatch: React.Dispatch<WorkspacePopoverAction>;
  setActivePopover: (popover: 'none' | 'workspace') => void;
  showToast: (message: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, params?: Record<string, string | number>) => string;
  lang: string;
}

export function useWorkspaceHandlers({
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
}: UseWorkspaceHandlersParams) {
  const { createDraft, editDraft, routing, workspaceLanes, sessionName } = state;

  const inFlightOpsRef = useRef<Set<string>>(new Set());
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const hasConfiguredCustomProxy = () => {
    const raw = settings.tunnel?.customProxyUrl?.trim();
    return Boolean(raw && raw !== '***');
  };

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

  const showWireGuardUnavailableToast = () => {
    showToast(
      tl(t, 'spaces.routeWireGuardUnavailable', 'WireGuard routing is not available yet.'),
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
    if (routeMode === 'wire-guard') {
      throw new Error('WireGuard workspace routing is not supported.');
    }
    if (routeMode === 'direct') {
      await api.tunnel.removeWorkspaceLane?.(workspaceId);
      if (mountedRef.current) {
        dispatch({ type: 'deleteWorkspaceLane', workspaceId });
      }
    } else {
      const rawProxy =
        routeMode === 'custom-proxy' ? settings.tunnel?.customProxyUrl?.trim() : undefined;
      const customProxyUrl = rawProxy && !rawProxy.includes('***') ? rawProxy : undefined;
      const saved = await api.tunnel.setWorkspaceLane?.({
        workspaceId,
        mode: routeMode,
        ...(customProxyUrl ? { customProxyUrl } : {}),
      });
      if (saved?.workspaceId && mountedRef.current) {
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
    if (!editDraft.id || inFlightOpsRef.current.has('save-edit')) return;
    const trimmed = editDraft.name.trim();
    if (!trimmed) return;
    if (editDraft.routeMode === 'wire-guard') {
      showWireGuardUnavailableToast();
      return;
    }
    const nextRouteMode: WorkspaceRouteMode = editDraft.routeMode;
    if (nextRouteMode === 'custom-proxy' && !hasConfiguredCustomProxy()) {
      showCustomProxyMissingToast();
      return;
    }
    const existingWs = workspaces.find((w) => w.id === editDraft.id);
    const prevRouteMode = existingWs ? resolveEffectiveRouteMode(existingWs) : 'direct';
    const prevPatch = existingWs
      ? {
          name: existingWs.name,
          color: existingWs.color,
          icon: existingWs.icon,
          ...(existingWs.isPrivate ? {} : { strictIsolation: Boolean(existingWs.strictIsolation) }),
          themeOverride: existingWs.themeOverride ?? '',
          accentOverride: existingWs.accentOverride ?? '',
          biometricLockOnBlur: Boolean(existingWs.biometricLockOnBlur),
          biometricAutoLockMinutes: existingWs.biometricAutoLockMinutes ?? 0,
          routeMode: prevRouteMode,
        }
      : { routeMode: prevRouteMode };
    const targetId = editDraft.id;
    inFlightOpsRef.current.add('save-edit');
    let updatedWorkspace = false;
    try {
      await api.workspaces.update(targetId, {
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
      updatedWorkspace = true;
      await syncWorkspaceLane(targetId, nextRouteMode);
      if (!mountedRef.current) return;
      dispatch({ type: 'closeEdit' });
      showToast(t('workspace.savedToast', { name: trimmed }), 'success');
    } catch {
      if (updatedWorkspace) {
        fireAndForgetIpc(api.workspaces.update(targetId, prevPatch), {
          label: 'WorkspacePopover.rollbackEdit',
        });
      }
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      inFlightOpsRef.current.delete('save-edit');
    }
  };

  const handleCreate = async (e: React.FormEvent) => {
    e.preventDefault();
    if (inFlightOpsRef.current.has('create')) return;
    const label =
      createDraft.name.trim() ||
      (createDraft.isPrivate ? t('containers.private') : t('workspace.new'));
    inFlightOpsRef.current.add('create');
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
      if (!mountedRef.current) return;
      dispatch({ type: 'resetCreate' });
      setActivePopover('none');
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      inFlightOpsRef.current.delete('create');
    }
  };

  const handleSwitchWorkspace = async (workspaceId: string) => {
    if (inFlightOpsRef.current.has('switch')) return;
    inFlightOpsRef.current.add('switch');
    try {
      await api.workspaces.switch(workspaceId);
      if (mountedRef.current) setActivePopover('none');
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      inFlightOpsRef.current.delete('switch');
    }
  };

  const handleDeleteWorkspace = async (workspaceId: string) => {
    const key = `delete-ws:${workspaceId}`;
    if (inFlightOpsRef.current.has(key)) return;
    inFlightOpsRef.current.add(key);
    try {
      await api.workspaces.delete(workspaceId);
      if (mountedRef.current) dispatch({ type: 'setConfirmDeleteWsId', value: null });
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      inFlightOpsRef.current.delete(key);
    }
  };

  const handleToggleBiometricLock = async (ws: Workspace) => {
    const key = `lock:${ws.id}`;
    if (inFlightOpsRef.current.has(key)) return;
    inFlightOpsRef.current.add(key);
    try {
      if (ws.lockedByBiometric) await api.workspaces.unlock?.(ws.id);
      else await api.workspaces.lock?.(ws.id);
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      inFlightOpsRef.current.delete(key);
    }
  };

  const handleChangeRouteMode = (nextMode: WorkspaceRouteMode) => {
    if (!activeWorkspace) return;
    if (nextMode === 'wire-guard') {
      showWireGuardUnavailableToast();
      return;
    }
    const opKey = `route:${activeWorkspace.id}`;
    if (inFlightOpsRef.current.has(opKey)) return;
    if (nextMode === 'custom-proxy' && !hasConfiguredCustomProxy()) {
      showCustomProxyMissingToast();
      return;
    }
    const prevMode = resolveEffectiveRouteMode(activeWorkspace);
    const wsId = activeWorkspace.id;
    inFlightOpsRef.current.add(opKey);
    void (async () => {
      let updated = false;
      try {
        await api.workspaces.update(wsId, { routeMode: nextMode });
        updated = true;
        await syncWorkspaceLane(wsId, nextMode);
      } catch {
        if (updated && prevMode !== nextMode) {
          fireAndForgetIpc(api.workspaces.update(wsId, { routeMode: prevMode }), {
            label: 'WorkspacePopover.rollbackRouteMode',
          });
        }
        if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
      } finally {
        inFlightOpsRef.current.delete(opKey);
      }
    })();
  };

  const handleChangeAgentPolicy = (policy: ExternalAgentPolicy) => {
    if (!activeWorkspace) return;
    fireAndForgetIpc(api.workspaces.update(activeWorkspace.id, { externalAgentPolicy: policy }), {
      label: 'WorkspacePopover.setAgentPolicy',
      notify: showToast,
      errorMessage: t('common.actionFailed'),
    });
  };

  const handleChangeLockOnBlur = (checked: boolean) => {
    if (!activeWorkspace) return;
    fireAndForgetIpc(api.workspaces.update(activeWorkspace.id, { biometricLockOnBlur: checked }), {
      label: 'WorkspacePopover.setLockOnBlur',
      notify: showToast,
      errorMessage: t('common.actionFailed'),
    });
  };

  const handleChangeAutoLockMinutes = (mins: number) => {
    if (!activeWorkspace) return;
    fireAndForgetIpc(
      api.workspaces.update(activeWorkspace.id, { biometricAutoLockMinutes: mins }),
      {
        label: 'WorkspacePopover.setAutoLockMinutes',
        notify: showToast,
        errorMessage: t('common.actionFailed'),
      }
    );
  };

  const handleAddRoutingRule = async (e: React.FormEvent) => {
    e.preventDefault();
    if (inFlightOpsRef.current.has('add-rule')) return;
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
    inFlightOpsRef.current.add('add-rule');
    try {
      if (api.workspaces.setRoutingRules) {
        await api.workspaces.setRoutingRules(targetWs.id, nextRules);
      } else {
        await api.workspaces.update(targetWs.id, { routingRules: nextRules });
      }
      if (mountedRef.current) dispatch({ type: 'patchRouting', patch: { pattern: '' } });
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      inFlightOpsRef.current.delete('add-rule');
    }
  };

  const handleRemoveRoutingRule = async (ws: Workspace, ruleId: string) => {
    const key = `remove-rule:${ruleId}`;
    if (inFlightOpsRef.current.has(key)) return;
    const nextRules = (ws.routingRules ?? []).filter((r) => r.id !== ruleId);
    inFlightOpsRef.current.add(key);
    try {
      if (api.workspaces.setRoutingRules) {
        await api.workspaces.setRoutingRules(ws.id, nextRules);
      } else {
        await api.workspaces.update(ws.id, { routingRules: nextRules });
      }
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      inFlightOpsRef.current.delete(key);
    }
  };

  const handleTestRoute = async (e: React.FormEvent) => {
    e.preventDefault();
    if (inFlightOpsRef.current.has('test-route')) return;
    const url = routing.testUrl.trim();
    if (!url) return;
    inFlightOpsRef.current.add('test-route');
    try {
      const normalized = /^https?:\/\//i.test(url) ? url : `https://${url}`;
      const res = await api.workspaces.testRoute?.(normalized, activeWorkspaceId);
      if (!mountedRef.current) return;
      dispatch({ type: 'patchRouting', patch: { testResult: res ?? { action: 'no-match' } } });
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      inFlightOpsRef.current.delete('test-route');
    }
  };

  const handleSaveSession = async (e: React.FormEvent) => {
    e.preventDefault();
    if (inFlightOpsRef.current.has('save-session')) return;
    if (activeWorkspace?.isPrivate) {
      showToast(t('common.actionFailed'), 'error');
      return;
    }
    const label =
      sessionName.trim() || `${t('sessions.title')} ${formatTime(Date.now(), lang)}`;
    const fallbackTabs = workspaceTabs
      .filter((tab) => !tab.isPrivate)
      .map((tab) => ({ url: tab.url, title: tab.title }));
    inFlightOpsRef.current.add('save-session');
    try {
      await api.sessions.save(label, fallbackTabs);
      if (!mountedRef.current) return;
      dispatch({ type: 'setSessionName', value: '' });
      showToast(`${t('sessions.savedToast')}: ${label}`, 'success');
      try {
        const list = await api.sessions.list();
        if (mountedRef.current) dispatch({ type: 'setSessions', value: list });
      } catch {
        if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
      }
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      inFlightOpsRef.current.delete('save-session');
    }
  };

  const handleRestoreSession = async (session: SessionSnapshot) => {
    const key = `restore-session:${session.id}`;
    if (inFlightOpsRef.current.has(key)) return;
    inFlightOpsRef.current.add(key);
    try {
      await api.sessions.restore(session.id);
      if (!mountedRef.current) return;
      showToast(`${t('sessions.restoredToast')}: ${session.name}`, 'success');
      setActivePopover('none');
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      inFlightOpsRef.current.delete(key);
    }
  };

  const handleDeleteSession = async (sessionId: string) => {
    const key = `delete-session:${sessionId}`;
    if (inFlightOpsRef.current.has(key)) return;
    inFlightOpsRef.current.add(key);
    try {
      await api.sessions.delete(sessionId);
      if (mountedRef.current) dispatch({ type: 'removeSession', id: sessionId });
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      inFlightOpsRef.current.delete(key);
    }
  };

  return {
    resolveEffectiveRouteMode,
    startEdit,
    handleSaveEdit,
    handleCreate,
    handleSwitchWorkspace,
    handleDeleteWorkspace,
    handleToggleBiometricLock,
    handleChangeRouteMode,
    handleChangeAgentPolicy,
    handleChangeLockOnBlur,
    handleChangeAutoLockMinutes,
    handleAddRoutingRule,
    handleRemoveRoutingRule,
    handleTestRoute,
    handleSaveSession,
    handleRestoreSession,
    handleDeleteSession,
  };
}
