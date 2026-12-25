import React from 'react';
import { ChevronDown, ChevronRight, Plus, Route, Trash2 } from 'lucide-react';
import type {
  SpaceRouteBehavior,
  SpaceRouteMatchType,
  SpaceRouteTestResult,
  SpaceRoutingRule,
  Workspace,
} from '@shared/types';
import { getLocalizedWorkspaceName } from '../../../utils/workspace';

interface WorkspaceRoutingSectionProps {
  workspaces: Workspace[];
  allRoutingRules: Array<{ workspace: Workspace; rule: SpaceRoutingRule }>;
  routerExpanded: boolean;
  effectiveRuleWsId: string;
  ruleMatchType: SpaceRouteMatchType;
  rulePattern: string;
  ruleBehavior: SpaceRouteBehavior;
  testRouteUrl: string;
  testRouteResult: SpaceRouteTestResult | null;
  onToggleExpanded: () => void;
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

export const WorkspaceRoutingSection: React.FC<WorkspaceRoutingSectionProps> = ({
  workspaces,
  allRoutingRules,
  routerExpanded,
  effectiveRuleWsId,
  ruleMatchType,
  rulePattern,
  ruleBehavior,
  testRouteUrl,
  testRouteResult,
  onToggleExpanded,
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
  <div className="rounded-ae-lg bg-[color-mix(in_srgb,var(--aether-tonal-surface)_75%,transparent)] overflow-hidden">
    <button
      type="button"
      aria-expanded={routerExpanded}
      onClick={onToggleExpanded}
      className="w-full flex items-center justify-between gap-2 px-2.5 py-2 text-caption font-medium text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors"
    >
      <span className="inline-flex items-center gap-1.5 min-w-0">
        <Route className="w-3.5 h-3.5 text-accent shrink-0" />
        <span className="truncate">{t('router.title')}</span>
        {allRoutingRules.length > 0 && (
          <span className="px-1.5 py-0.5 rounded-full bg-accent-soft text-accent text-micro font-mono tabular-nums">
            {allRoutingRules.length}
          </span>
        )}
      </span>
      {routerExpanded ? (
        <ChevronDown className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
      ) : (
        <ChevronRight className="w-3.5 h-3.5 text-chrome-muted shrink-0 rtl:rotate-180" />
      )}
    </button>

    {routerExpanded && (
      <div className="px-2.5 pb-2.5 pt-2 border-t border-chrome space-y-2.5">
        <p className="text-caption text-chrome-muted leading-snug">{t('router.desc')}</p>
        <p className="text-caption text-[var(--aether-tonal-teal)] leading-snug">
          {t('router.oauthGuardNote')}
        </p>

        {allRoutingRules.length > 0 && (
          <div className="space-y-1">
            {allRoutingRules.map(({ workspace: ruleWs, rule }) => (
              <div
                key={rule.id}
                className="flex items-center justify-between gap-1.5 px-2 py-1 rounded-ae-md bg-[var(--aether-tonal-surface-lowest)] border border-chrome text-caption"
              >
                <div className="min-w-0 flex-1">
                  <div className="font-mono truncate text-chrome">{rule.pattern}</div>
                  <div className="text-micro text-chrome-muted truncate">
                    {getLocalizedWorkspaceName(ruleWs, t)} · {rule.matchType} · {rule.behavior}
                  </div>
                </div>
                <button
                  type="button"
                  aria-label={`${t('common.delete')} ${rule.pattern}`}
                  onClick={() => onRemoveRoutingRule(ruleWs, rule.id)}
                  className="btn-ghost w-6 h-6 hover:bg-[var(--aether-danger-bg)] hover:text-[var(--aether-danger-fg)] shrink-0"
                >
                  <Trash2 className="w-3 h-3" />
                </button>
              </div>
            ))}
          </div>
        )}

        <form onSubmit={onAddRoutingRule} className="space-y-1.5">
          <div className="grid grid-cols-2 gap-1.5">
            <select
              aria-label={t('workspace.title')}
              value={effectiveRuleWsId}
              onChange={(e) => onRuleTargetWsChange(e.target.value)}
              className="aether-input px-2 py-1 text-caption"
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
              onChange={(e) => onRuleMatchTypeChange(e.target.value as SpaceRouteMatchType)}
              className="aether-input px-2 py-1 text-caption"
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
              onChange={(e) => onRulePatternChange(e.target.value)}
              placeholder={t('router.patternPlaceholder')}
              className="aether-input flex-1 min-w-0 px-2 py-1 text-caption font-mono"
            />
            <select
              aria-label={t('router.behaviorSwitch')}
              value={ruleBehavior}
              onChange={(e) => onRuleBehaviorChange(e.target.value as SpaceRouteBehavior)}
              className="aether-input px-2 py-1 text-caption"
            >
              <option value="switch-and-open">{t('router.behaviorSwitch')}</option>
              <option value="open-in-background">{t('router.behaviorBackground')}</option>
              <option value="ask">{t('router.behaviorAsk')}</option>
            </select>
          </div>
          <button
            type="submit"
            className="aether-btn-secondary w-full py-1 text-caption font-semibold"
          >
            <Plus className="w-3 h-3 text-accent" />
            {t('router.addRule')}
          </button>
        </form>

        <form onSubmit={onTestRoute} className="pt-1.5 border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)] space-y-1.5">
          <div className="flex gap-1.5">
            <input
              aria-label={t('router.testUrl')}
              value={testRouteUrl}
              onChange={(e) => onTestRouteUrlChange(e.target.value)}
              placeholder="https://example.com"
              className="aether-input flex-1 min-w-0 px-2 py-1 text-caption font-mono"
            />
            <button
              type="submit"
              className="px-2.5 py-1 rounded-ae-md bg-accent-soft text-accent text-caption font-semibold shrink-0 hover:opacity-90"
            >
              {t('router.testUrl')}
            </button>
          </div>
          {testRouteResult && (
            <div
              data-route-test-result="true"
              className="px-2 py-1 rounded-ae-md bg-[var(--aether-tonal-surface-lowest)] border border-chrome text-caption text-chrome-secondary"
            >
              {testRouteResult.action === 'no-match'
                ? t('router.testNoMatch')
                : testRouteResult.action === 'bypassed-oauth'
                  ? t('router.oauthGuardNote')
                  : `${testRouteResult.action}: ${getLocalizedWorkspaceName(
                      workspaces.find((w) => w.id === testRouteResult.targetWorkspaceId),
                      t
                    )}`}
            </div>
          )}
        </form>
      </div>
    )}
  </div>
);
