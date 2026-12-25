import React, { useMemo, useState } from 'react';
import { CheckCircle2, Edit2, KeyRound, RefreshCw, ShieldAlert, ShieldCheck } from 'lucide-react';
import type {
  VaultBreachReport,
  VaultEntrySummary,
  VaultHealthReport,
} from '@shared/security-types';
import { useI18n } from '../../i18n';

type HealthFilterKind =
  | 'all'
  | 'breached'
  | 'weak'
  | 'short'
  | 'reused'
  | 'old'
  | 'missingTotp';

interface VaultHealthPanelProps {
  compact?: boolean;
  entries: VaultEntrySummary[];
  health: VaultHealthReport | null;
  scoreColor: string;
  breachReport?: VaultBreachReport | null;
  checkingBreaches?: boolean;
  breachError?: boolean;
  onCheckBreaches?: () => void;
  onEditEntry: (entryId: string) => void;
}

export const VaultHealthPanel: React.FC<VaultHealthPanelProps> = ({
  compact = false,
  entries,
  health,
  scoreColor,
  breachReport = null,
  checkingBreaches = false,
  breachError = false,
  onCheckBreaches,
  onEditEntry,
}) => {
  const { t } = useI18n();
  const [activeFilter, setActiveFilter] = useState<HealthFilterKind>('all');

  const breachCountMap = useMemo(() => {
    const map = new Map<string, number>();
    for (const item of breachReport?.breachedEntries ?? []) {
      map.set(item.id, item.count);
    }
    return map;
  }, [breachReport]);

  const shortIdSet = useMemo(() => {
    const rawShortIds = (health as (VaultHealthReport & { shortIds?: string[] }) | null)?.shortIds;
    if (Array.isArray(rawShortIds)) {
      return new Set<string>(rawShortIds);
    }
    const set = new Set<string>();
    for (const issue of health?.issues ?? []) {
      if (
        (issue.issue as string) === 'short' ||
        (issue.issue === 'weak' && issue.detail?.toLowerCase().includes('short'))
      ) {
        set.add(issue.entryId);
      }
    }
    return set;
  }, [health]);

  const healthIssueItems = useMemo(() => {
    if (!health) return [];
    const weakSet = new Set(health.weakIds ?? []);
    const reusedSet = new Set(health.reusedIds ?? []);
    const oldSet = new Set(health.oldIds ?? []);
    return entries
      .map((entry) => {
        const tags: Array<{
          kind: Exclude<HealthFilterKind, 'all'> | 'breached';
          label: string;
          tone: 'rose' | 'amber' | 'orange' | 'cyan';
        }> = [];
        const breachCount = breachCountMap.get(entry.id);
        if (breachCount && breachCount > 0) {
          tags.push({
            kind: 'breached',
            label: t('vault.breachEntryCount', { count: breachCount }),
            tone: 'rose',
          });
        }
        if (weakSet.has(entry.id)) {
          tags.push({ kind: 'weak', label: t('vault.healthWeak'), tone: 'rose' });
        }
        if (shortIdSet.has(entry.id)) {
          tags.push({ kind: 'short', label: t('vault.healthShort'), tone: 'amber' });
        }
        if (reusedSet.has(entry.id)) {
          tags.push({ kind: 'reused', label: t('vault.healthReused'), tone: 'amber' });
        }
        if (oldSet.has(entry.id)) {
          tags.push({ kind: 'old', label: t('vault.healthOld'), tone: 'orange' });
        }
        if (!entry.hasTotp) {
          tags.push({ kind: 'missingTotp', label: t('vault.healthMissingTotp'), tone: 'cyan' });
        }
        return { entry, tags };
      })
      .filter((item) => item.tags.length > 0);
  }, [entries, health, breachCountMap, shortIdSet, t]);

  const filteredIssues = useMemo(() => {
    if (activeFilter === 'all') return healthIssueItems;
    if (activeFilter === 'short') {
      return healthIssueItems.filter((item) => shortIdSet.has(item.entry.id));
    }
    return healthIssueItems.filter((item) => item.tags.some((tag) => tag.kind === activeFilter));
  }, [healthIssueItems, activeFilter, shortIdSet]);

  const toggleFilter = (kind: Exclude<HealthFilterKind, 'all'>) => {
    setActiveFilter((prev) => (prev === kind ? 'all' : kind));
  };

  return (
    <div className="flex-1 overflow-y-auto space-y-4">
      <div className="rounded-ae-2xl bg-tonal-surface-low p-5 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div>
            <div className="text-micro font-medium text-tonal-teal">
              {t('vault.healthScore')}
            </div>
            <div className={`font-display text-display font-bold tabular-nums ${entries.length === 0 ? 'text-chrome-muted' : scoreColor}`}>
              {entries.length === 0 ? '—' : health ? `${health.score}/100` : '—'}
            </div>
          </div>
          <div className="flex-1 min-w-[200px] max-w-md space-y-1.5">
            <div className="h-2.5 rounded-full bg-tonal-surface-high overflow-hidden">
              <div
                className={`h-full w-full origin-left rtl:origin-right transition-transform duration-ae-micro ${
                  entries.length === 0
                    ? 'bg-tonal-surface-highest'
                    : (health?.score ?? 100) >= 85
                      ? 'bg-tonal-teal'
                      : (health?.score ?? 100) >= 60
                        ? 'bg-status-warning-fg'
                        : 'bg-status-danger-fg'
                }`}
                style={{
                  transform: `scaleX(${entries.length === 0 ? 0 : Math.max(0, Math.min(1, (health?.score ?? 0) / 100))})`,
                }}
              />
            </div>
            <div className="text-micro text-chrome-muted">
              {entries.length === 0
                ? t('vault.empty')
                : health && health.score >= 95 && healthIssueItems.length === 0
                  ? t('vault.healthClean')
                  : `${entries.length} ${t('vault.entriesUnit')} · ${health?.totpEnabledCount ?? entries.filter((e) => e.hasTotp).length} ${t('vault.totpBadge')}`}
            </div>
          </div>
        </div>

        <div className={`grid gap-2.5 ${compact ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-5'}`}>
          <HealthStat
            label={t('vault.healthWeak')}
            count={health?.weakCount ?? 0}
            tone="rose"
            active={activeFilter === 'weak'}
            onClick={() => toggleFilter('weak')}
          />
          <HealthStat
            label={t('vault.healthShort')}
            count={health?.shortCount ?? 0}
            tone="amber"
            active={activeFilter === 'short'}
            onClick={() => toggleFilter('short')}
          />
          <HealthStat
            label={t('vault.healthReused')}
            count={health?.reusedCount ?? 0}
            tone="orange"
            active={activeFilter === 'reused'}
            onClick={() => toggleFilter('reused')}
          />
          <HealthStat
            label={t('vault.healthOld')}
            count={health?.oldCount ?? 0}
            tone="amber"
            active={activeFilter === 'old'}
            onClick={() => toggleFilter('old')}
          />
          <HealthStat
            label={t('vault.healthMissingTotp')}
            count={health?.missingTotpCount ?? 0}
            tone="cyan"
            active={activeFilter === 'missingTotp'}
            onClick={() => toggleFilter('missingTotp')}
          />
        </div>
      </div>

      {/* Opt-In K-Anonymity Breach Check */}
      <div className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="space-y-0.5 min-w-0 flex-1">
            <div className="text-body font-semibold flex items-center gap-1.5 text-chrome">
              <ShieldAlert className="w-4 h-4 text-tonal-teal shrink-0" />
              <span>{t('vault.breachCheck')}</span>
            </div>
            <p className="text-micro text-chrome-muted">{t('vault.breachPrivacyNote')}</p>
          </div>
          <button
            type="button"
            disabled={checkingBreaches || entries.length === 0 || !onCheckBreaches}
            onClick={onCheckBreaches}
            className="aether-btn-primary px-3.5 py-2 shrink-0"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${checkingBreaches ? 'animate-spin motion-reduce:animate-none' : ''}`} />
            {checkingBreaches ? t('vault.breachChecking') : t('vault.breachCheck')}
          </button>
        </div>

        {breachError ? (
          <div className="flex items-center gap-2 px-3 py-2 rounded-ae-lg bg-status-danger-bg text-status-danger-fg text-caption">
            <ShieldAlert className="w-4 h-4 shrink-0" />
            <span>{t('vault.breachError')}</span>
          </div>
        ) : (
          breachReport && (
            <div
              className={`flex items-center justify-between gap-2 px-3 py-2 rounded-ae-lg text-caption font-medium ${
                breachReport.breachedEntries.length > 0
                  ? 'bg-status-danger-bg text-status-danger-fg'
                  : 'bg-tonal-teal-soft text-tonal-on-teal-soft'
              }`}
            >
              <div className="flex items-center gap-2 min-w-0">
                {breachReport.breachedEntries.length > 0 ? (
                  <>
                    <ShieldAlert className="w-4 h-4 shrink-0" />
                    <span>
                      {t('vault.breachFound', { count: breachReport.breachedEntries.length })}
                    </span>
                  </>
                ) : (
                  <>
                    <ShieldCheck className="w-4 h-4 shrink-0" />
                    <span>{t('vault.breachSafe')}</span>
                  </>
                )}
              </div>
              {breachReport.breachedEntries.length > 0 && (
                <button
                  type="button"
                  aria-pressed={activeFilter === 'breached'}
                  onClick={() => toggleFilter('breached')}
                  className={`px-2.5 py-1 rounded-ae-md text-micro font-semibold shrink-0 transition-colors ${
                    activeFilter === 'breached'
                      ? 'bg-tonal-indigo text-tonal-on-indigo'
                      : 'bg-tonal-tile text-chrome shadow-ae-rest'
                  }`}
                >
                  {activeFilter === 'breached' ? t('common.all') : t('vault.healthBreached')}
                </button>
              )}
            </div>
          )
        )}
      </div>

      {entries.length === 0 ? (
        <div className="rounded-ae-2xl bg-tonal-surface-low p-6 flex items-center gap-3 text-chrome-muted">
          <KeyRound className="w-5 h-5 shrink-0 opacity-70" />
          <div className="text-body font-medium">{t('vault.empty')}</div>
        </div>
      ) : filteredIssues.length === 0 ? (
        <div className="rounded-ae-2xl bg-tonal-teal-soft p-6 flex items-center justify-between gap-3 text-tonal-on-teal-soft">
          <div className="flex items-center gap-3">
            <CheckCircle2 className="w-6 h-6 shrink-0" />
            <div className="text-body font-medium">
              {activeFilter === 'all' ? t('vault.healthClean') : t('vault.noSearchMatches')}
            </div>
          </div>
          {activeFilter !== 'all' && (
            <button
              type="button"
              onClick={() => setActiveFilter('all')}
              className="aether-btn-secondary px-2.5 py-1 rounded-ae-md text-micro"
            >
              {t('common.all')}
            </button>
          )}
        </div>
      ) : (
        <div className="space-y-2 rounded-ae-2xl bg-tonal-surface-low p-3.5">
          {activeFilter !== 'all' && (
            <div className="flex items-center justify-between px-1 text-micro text-chrome-muted">
              <span>{filteredIssues.length} {t('vault.entriesUnit')}</span>
              <button
                type="button"
                onClick={() => setActiveFilter('all')}
                className="text-tonal-teal font-medium hover:underline"
              >
                {t('common.all')}
              </button>
            </div>
          )}
          {filteredIssues.map(({ entry, tags }) => (
            <div
              key={entry.id}
              className="p-3.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest flex flex-wrap items-center justify-between gap-3"
            >
              <div className="min-w-0 flex-1">
                <div className="text-body font-semibold text-chrome truncate">{entry.title}</div>
                <div className="text-micro text-chrome-muted truncate">
                  {entry.username}
                  {entry.origin ? ` • ${entry.origin}` : ''}
                </div>
                <div className="flex flex-wrap gap-1.5 mt-1.5">
                  {tags.map((tag, idx) => (
                    <span
                      key={`${tag.label}-${idx}`}
                      className={`px-2 py-0.5 rounded-ae-sm text-micro font-semibold ${
                        tag.tone === 'rose'
                          ? 'bg-status-danger-bg text-status-danger-fg'
                          : tag.tone === 'cyan'
                            ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
                            : 'bg-status-warning-bg text-status-warning-fg'
                      }`}
                    >
                      {tag.label}
                    </span>
                  ))}
                </div>
              </div>
              <button
                type="button"
                onClick={() => onEditEntry(entry.id)}
                className="aether-btn-primary px-3 py-1.5 rounded-ae-md shrink-0"
              >
                <Edit2 className="w-3.5 h-3.5" />
                {t('common.edit')}
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
};

const HealthStat: React.FC<{
  label: string;
  count: number;
  tone: 'rose' | 'amber' | 'orange' | 'cyan';
  active: boolean;
  onClick: () => void;
}> = ({ label, count, tone, active, onClick }) => {
  const toneClass =
    count === 0
      ? 'text-tonal-teal'
      : tone === 'rose'
        ? 'text-status-danger-fg'
        : tone === 'cyan'
          ? 'text-tonal-teal'
          : 'text-status-warning-fg';

  return (
    <button
      type="button"
      aria-pressed={active}
      onClick={onClick}
      className={`p-3 rounded-ae-lg text-start transition-colors space-y-1 shadow-ae-rest ${
        active
          ? 'bg-tonal-tile ring-2 ring-[var(--aether-tonal-indigo)]'
          : 'bg-tonal-tile hover:bg-tonal-surface'
      }`}
    >
      <div className={`text-subhead font-bold tabular-nums ${toneClass}`}>{count}</div>
      <div className="text-micro text-chrome-muted leading-tight">{label}</div>
    </button>
  );
};
