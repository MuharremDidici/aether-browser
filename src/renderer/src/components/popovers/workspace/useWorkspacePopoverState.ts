import { useReducer } from 'react';
import type {
  SessionSnapshot,
  SpaceRouteBehavior,
  SpaceRouteMatchType,
  SpaceRouteTestResult,
  TabGroupColor,
  ThemeMode,
  Workspace,
  WorkspaceRouteMode,
  WorkspaceTunnelLane,
} from '@shared/types';

export interface WorkspaceCreateDraft {
  name: string;
  color: TabGroupColor;
  icon: string;
  isPrivate: boolean;
  strictIsolation: boolean;
  themeOverride: ThemeMode | '';
  accentOverride: string;
}

export interface WorkspaceEditDraft {
  id: string | null;
  name: string;
  color: TabGroupColor;
  icon: string;
  isPrivate: boolean;
  strictIsolation: boolean;
  themeOverride: ThemeMode | '';
  accentOverride: string;
  routeMode: WorkspaceRouteMode;
  biometricLockOnBlur: boolean;
  biometricAutoLockMinutes: number;
}

export interface WorkspaceRoutingDraft {
  expanded: boolean;
  targetWsId: string;
  matchType: SpaceRouteMatchType;
  pattern: string;
  behavior: SpaceRouteBehavior;
  testUrl: string;
  testResult: SpaceRouteTestResult | null;
}

export interface WorkspacePopoverState {
  tabMode: 'workspaces' | 'sessions';
  creating: boolean;
  advancedOpen: boolean;
  createDraft: WorkspaceCreateDraft;
  editDraft: WorkspaceEditDraft;
  routing: WorkspaceRoutingDraft;
  sessions: SessionSnapshot[];
  workspaceLanes: Record<string, WorkspaceTunnelLane>;
  sessionName: string;
  confirmDeleteWsId: string | null;
  confirmDeleteSessionId: string | null;
}

const INITIAL_CREATE_DRAFT: WorkspaceCreateDraft = {
  name: '',
  color: 'cyan',
  icon: 'layers',
  isPrivate: false,
  strictIsolation: false,
  themeOverride: '',
  accentOverride: '',
};

const INITIAL_EDIT_DRAFT: WorkspaceEditDraft = {
  id: null,
  name: '',
  color: 'indigo',
  icon: 'globe',
  isPrivate: false,
  strictIsolation: false,
  themeOverride: '',
  accentOverride: '',
  routeMode: 'direct',
  biometricLockOnBlur: false,
  biometricAutoLockMinutes: 0,
};

const INITIAL_ROUTING_DRAFT: WorkspaceRoutingDraft = {
  expanded: false,
  targetWsId: '',
  matchType: 'domain',
  pattern: '',
  behavior: 'switch-and-open',
  testUrl: '',
  testResult: null,
};

const INITIAL_WORKSPACE_POPOVER_STATE: WorkspacePopoverState = {
  tabMode: 'workspaces',
  creating: false,
  // Defaults open so workspace policy, routing, and biometric controls remain directly accessible (incl. existing tests) while still collapsible.
  advancedOpen: true,
  createDraft: INITIAL_CREATE_DRAFT,
  editDraft: INITIAL_EDIT_DRAFT,
  routing: INITIAL_ROUTING_DRAFT,
  sessions: [],
  workspaceLanes: {},
  sessionName: '',
  confirmDeleteWsId: null,
  confirmDeleteSessionId: null,
};

export type WorkspacePopoverAction =
  | { type: 'setTabMode'; value: 'workspaces' | 'sessions' }
  | { type: 'setCreating'; value: boolean }
  | { type: 'openCreate' }
  | { type: 'toggleAdvanced' }
  | { type: 'patchCreate'; patch: Partial<WorkspaceCreateDraft> }
  | { type: 'resetCreate' }
  | {
      type: 'startEdit';
      ws: Workspace;
      localizedName: string;
      routeMode: WorkspaceRouteMode;
    }
  | { type: 'patchEdit'; patch: Partial<WorkspaceEditDraft> }
  | { type: 'closeEdit' }
  | { type: 'patchRouting'; patch: Partial<WorkspaceRoutingDraft> }
  | { type: 'toggleRouterExpanded' }
  | { type: 'setSessions'; value: SessionSnapshot[] }
  | { type: 'removeSession'; id: string }
  | { type: 'setWorkspaceLanes'; value: Record<string, WorkspaceTunnelLane> }
  | { type: 'upsertWorkspaceLane'; lane: WorkspaceTunnelLane }
  | { type: 'deleteWorkspaceLane'; workspaceId: string }
  | { type: 'setSessionName'; value: string }
  | { type: 'setConfirmDeleteWsId'; value: string | null }
  | { type: 'setConfirmDeleteSessionId'; value: string | null }
  | { type: 'resetOnClose' };

function reducer(
  state: WorkspacePopoverState,
  action: WorkspacePopoverAction
): WorkspacePopoverState {
  switch (action.type) {
    case 'setTabMode':
      return { ...state, tabMode: action.value };
    case 'setCreating':
      return { ...state, creating: action.value };
    case 'openCreate':
      return {
        ...state,
        creating: true,
        editDraft: { ...state.editDraft, id: null },
      };
    case 'toggleAdvanced':
      return { ...state, advancedOpen: !state.advancedOpen };
    case 'patchCreate':
      return { ...state, createDraft: { ...state.createDraft, ...action.patch } };
    case 'resetCreate':
      return {
        ...state,
        creating: false,
        createDraft: INITIAL_CREATE_DRAFT,
      };
    case 'startEdit':
      return {
        ...state,
        creating: false,
        confirmDeleteWsId: null,
        editDraft: {
          id: action.ws.id,
          name: action.localizedName,
          color: action.ws.color,
          icon: action.ws.icon,
          isPrivate: action.ws.isPrivate,
          strictIsolation: Boolean(action.ws.strictIsolation),
          themeOverride: action.ws.themeOverride ?? '',
          accentOverride: action.ws.accentOverride ?? '',
          routeMode: action.routeMode,
          biometricLockOnBlur: Boolean(action.ws.biometricLockOnBlur),
          biometricAutoLockMinutes: action.ws.biometricAutoLockMinutes ?? 0,
        },
      };
    case 'patchEdit':
      return { ...state, editDraft: { ...state.editDraft, ...action.patch } };
    case 'closeEdit':
      return { ...state, editDraft: { ...state.editDraft, id: null } };
    case 'patchRouting':
      return { ...state, routing: { ...state.routing, ...action.patch } };
    case 'toggleRouterExpanded':
      return { ...state, routing: { ...state.routing, expanded: !state.routing.expanded } };
    case 'setSessions':
      return { ...state, sessions: action.value };
    case 'removeSession':
      return {
        ...state,
        sessions: state.sessions.filter((x) => x.id !== action.id),
        confirmDeleteSessionId: null,
      };
    case 'setWorkspaceLanes':
      return { ...state, workspaceLanes: action.value };
    case 'upsertWorkspaceLane':
      return {
        ...state,
        workspaceLanes: { ...state.workspaceLanes, [action.lane.workspaceId]: action.lane },
      };
    case 'deleteWorkspaceLane': {
      const next = { ...state.workspaceLanes };
      delete next[action.workspaceId];
      return { ...state, workspaceLanes: next };
    }
    case 'setSessionName':
      return { ...state, sessionName: action.value };
    case 'setConfirmDeleteWsId':
      return { ...state, confirmDeleteWsId: action.value };
    case 'setConfirmDeleteSessionId':
      return { ...state, confirmDeleteSessionId: action.value };
    case 'resetOnClose':
      return {
        ...state,
        creating: false,
        editDraft: { ...state.editDraft, id: null },
        confirmDeleteWsId: null,
        confirmDeleteSessionId: null,
      };
    default:
      return state;
  }
}

export function useWorkspacePopoverState() {
  return useReducer(reducer, INITIAL_WORKSPACE_POPOVER_STATE);
}
