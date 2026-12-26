import React from 'react';
import { Bot, ChevronDown, ChevronRight, Fingerprint, Network } from 'lucide-react';
import type {
  ExternalAgentPolicy,
  SpaceRouteBehavior,
  SpaceRouteMatchType,
  SpaceRouteTestResult,
  SpaceRoutingRule,
  Workspace,
  WorkspaceRouteMode,
} from '@shared/types';
import { CapabilityGate } from '../../../store/useBrowserStore';
import { tl } from '../../../i18n';
import { Checkbox } from '../../Checkbox';
import {
  BIOMETRIC_AUTO_LOCK_OPTIONS,
  ROUTE_MODES,
  formatBiometricAutoLockOption,
  formatRouteModeLabel,
} from './WorkspaceForm';
import { WorkspaceRoutingSection } from './WorkspaceRoutingSection';

interface WorkspaceAdvancedSectionProps {
  expanded: boolean;
  onToggleExpanded: () => void;
  activeWorkspace: Workspace | undefined;
  workspaces: Workspace[];
  agentPolicies: ReadonlyArray<{ id: ExternalAgentPolicy; label: string }>;
  effectiveRouteMode: WorkspaceRouteMode;
  allRoutingRules: Array<{ workspace: Workspace; rule: SpaceRoutingRule }>;
  routerExpanded: boolean;
  effectiveRuleWsId: string;
  ruleMatchType: SpaceRouteMatchType;
  rulePattern: string;
  ruleBehavior: SpaceRouteBehavior;
  testRouteUrl: string;
  testRouteResult: SpaceRouteTestResult | null;
  onChangeRouteMode: (mode: WorkspaceRouteMode) => void;
  onChangeAgentPolicy: (policy: ExternalAgentPolicy) => void;
  onToggleBiometricLock: (ws: Workspace) => void;
  onChangeLockOnBlur: (checked: boolean) => void;
  onChangeAutoLockMinutes: (mins: number) => void;
  onToggleRouterExpanded: () => void;
  onRuleTargetWsChange: (id: string) => void;
  onRuleMatchTypeChange: (type: SpaceRouteMatchType) => void;
  onRulePatternChange: (pattern: string) => void;
  onRuleBehaviorChange: (behavior: SpaceRouteBehavior) => void;
  onTestRouteUrlChange: (url: string) => void;
  onAddRoutingRule: (e: React.FormEvent) => void;
  onRemoveRoutingRule: (ws: Workspace, ruleId: string) => void;
  onTestRoute: (e: React.FormEvent) => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const WorkspaceAdvancedSection: React.FC<WorkspaceAdvancedSectionProps> = ({
  expanded,
  onToggleExpanded,
  activeWorkspace,
  workspaces,
  agentPolicies,
  effectiveRouteMode,
  allRoutingRules,
  routerExpanded,
  effectiveRuleWsId,
  ruleMatchType,
  rulePattern,
  ruleBehavior,
  testRouteUrl,
  testRouteResult,
  onChangeRouteMode,
  onChangeAgentPolicy,
  onToggleBiometricLock,
  onChangeLockOnBlur,
  onChangeAutoLockMinutes,
  onToggleRouterExpanded,
  onRuleTargetWsChange,
  onRuleMatchTypeChange,
  onRulePatternChange,
  onRuleBehaviorChange,
  onTestRouteUrlChange,
  onAddRoutingRule,
  onRemoveRoutingRule,
  onTestRoute,
  t,
}) => (
  <div className="rounded-ae-lg bg-[color-mix(in_srgb,var(--aether-tonal-surface)_55%,transparent)] overflow-hidden">
    <button
      type="button"
      aria-expanded={expanded}
      onClick={onToggleExpanded}
      className="w-full flex items-center justify-between gap-2 px-2.5 py-2 text-caption font-semibold text-chrome-secondary hover:text-chrome hover:bg-tonal-surface transition-colors"
    >
      <span>{t('workspace.advancedSection')}</span>
      {expanded ? (
        <ChevronDown className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
      ) : (
        <ChevronRight className="w-3.5 h-3.5 text-chrome-muted shrink-0 rtl:rotate-180" />
      )}
    </button>

    {expanded && (
      <div className="p-2 pt-0 space-y-2 border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)]">
        {activeWorkspace && (
          <div className="p-2.5 mt-2 rounded-ae-lg bg-[color-mix(in_srgb,var(--aether-tonal-surface)_75%,transparent)] space-y-2">
            <div className="flex items-center justify-between gap-2">
              <span className="inline-flex items-center gap-1.5 text-caption font-semibold text-chrome">
                <Network className="w-3.5 h-3.5 text-accent shrink-0" />
                <span>{t('spaces.routeModeLabel')}</span>
              </span>
              <select
                aria-label={t('spaces.routeModeLabel')}
                value={effectiveRouteMode}
                onChange={(e) => onChangeRouteMode(e.target.value as WorkspaceRouteMode)}
                className="aether-input px-2 py-1 text-caption"
              >
                {ROUTE_MODES.map((rm) => (
                  <option key={rm.id} value={rm.id} disabled={rm.disabled}>
                    {formatRouteModeLabel(rm, t)}
                  </option>
                ))}
              </select>
            </div>
            <div className="space-y-1 pt-1 border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)]">
              <div className="flex items-center justify-between gap-2">
                <span className="inline-flex items-center gap-1.5 text-caption font-semibold text-chrome min-w-0">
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
                  onChange={(e) => onChangeAgentPolicy(e.target.value as ExternalAgentPolicy)}
                  className="aether-input px-2 py-1 text-caption disabled:opacity-60 disabled:cursor-not-allowed max-w-[175px]"
                >
                  {agentPolicies.map((pol) => (
                    <option key={pol.id} value={pol.id}>
                      {pol.label}
                    </option>
                  ))}
                </select>
              </div>
              {activeWorkspace.isPrivate && (
                <p className="text-caption text-chrome-muted leading-snug">
                  {t('workspace.privateAgentBlockedReason')}
                </p>
              )}
            </div>
            <div className="flex items-center justify-between gap-2 pt-1 border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)]">
              <button
                type="button"
                aria-pressed={Boolean(activeWorkspace.lockedByBiometric)}
                onClick={() => onToggleBiometricLock(activeWorkspace)}
                className="inline-flex items-center gap-1.5 text-caption font-medium text-chrome hover:text-accent"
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
              onChange={onChangeLockOnBlur}
              label={t('spaces.lockOnBlur')}
            />
            <div className="flex items-center justify-between gap-2 pt-1 border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)]">
              <span className="text-caption font-medium text-chrome-muted min-w-0 truncate">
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
                onChange={(e) => onChangeAutoLockMinutes(Number(e.target.value))}
                className="aether-input px-2 py-1 text-caption shrink-0"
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
            onToggleExpanded={onToggleRouterExpanded}
            onRuleTargetWsChange={onRuleTargetWsChange}
            onRuleMatchTypeChange={onRuleMatchTypeChange}
            onRulePatternChange={onRulePatternChange}
            onRuleBehaviorChange={onRuleBehaviorChange}
            onTestRouteUrlChange={onTestRouteUrlChange}
            onAddRoutingRule={onAddRoutingRule}
            onRemoveRoutingRule={onRemoveRoutingRule}
            onTestRoute={onTestRoute}
            t={t}
          />
        </CapabilityGate>
      </div>
    )}
  </div>
);
