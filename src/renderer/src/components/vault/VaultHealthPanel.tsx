import React, { useMemo, useState } from 'react';
import { CheckCircle2, Edit2, KeyRound, RefreshCw, ShieldAlert, ShieldCheck } from 'lucide-react';
import type {
  VaultBreachReport,
  VaultEntrySummary,
  VaultHealthReport,
} from '@shared/security-types';
import { useI18n } from '../../i18n';

export type HealthFilterKind =
  | 'all'
  | 'breached'
  | 'weak'
  | 'short'
  | 'reused'
  | 'old'
  | 'missingTotp';

export interface VaultHealthPanelProps {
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
      <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-5 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div>
            <div className="font-mono text-[10.5px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
              {t('vault.healthScore')}
            </div>
            <div className={`text-4xl font-bold tabular-nums ${entries.length === 0 ? 'text-chrome-muted' : scoreColor}`}>
              {entries.length === 0 ? '—' : health ? `${health.score}/100` : '—'}
            </div>
          </div>
          <div className="flex-1 min-w-[200px] max-w-md space-y-1.5">
            <div className="h-2.5 rounded-full bg-[var(--aether-tonal-surface-high)] overflow-hidden">
              <div
                className={`h-full w-full origin-left transition-transform duration-150 ${
                  entries.length === 0
                    ? 'bg-[var(--aether-tonal-surface-highest)]'
                    : (health?.score ?? 100) >= 85
                      ? 'bg-[var(--aether-tonal-teal)]'
                      : (health?.score ?? 100) >= 60
                        ? 'bg-amber-400'
                        : 'bg-rose-500'
                }`}
                style={{
                  transform: `scaleX(${entries.length === 0 ? 0 : Math.max(0, Math.min(1, (health?.score ?? 0) / 100))})`,
                }}
              />
            </div>
            <div className="text-[11px] text-chrome-muted">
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
      <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="space-y-0.5 min-w-0 flex-1">
            <div className="text-[13px] font-semibold flex items-center gap-1.5 text-chrome">
              <ShieldAlert className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
              <span>{t('vault.breachCheck')}</span>
            </div>
            <p className="text-[11px] text-chrome-muted">{t('vault.breachPrivacyNote')}</p>
          </div>
          <button
            type="button"
            disabled={checkingBreaches || entries.length === 0 || !onCheckBreaches}
            onClick={onCheckBreaches}
            className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-50 shrink-0"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${checkingBreaches ? 'animate-spin' : ''}`} />
            {checkingBreaches ? t('vault.breachChecking') : t('vault.breachCheck')}
          </button>
        </div>

        {breachError ? (
          <div className="flex items-center gap-2 px-3 py-2 rounded-[12px] bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[12px]">
            <ShieldAlert className="w-4 h-4 shrink-0" />
            <span>{t('vault.breachError')}</span>
          </div>
        ) : (
          breachReport && (
            <div
              className={`flex items-center justify-between gap-2 px-3 py-2 rounded-[12px] text-[12px] font-medium ${
                breachReport.breachedEntries.length > 0
                  ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
                  : 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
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
                  className={`px-2.5 py-1 rounded-[10px] text-[11px] font-semibold shrink-0 transition-colors ${
                    activeFilter === 'breached'
                      ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                      : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome shadow-[var(--aether-shadow-rest)]'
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
        <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-6 flex items-center gap-3 text-chrome-muted">
          <KeyRound className="w-5 h-5 shrink-0 opacity-70" />
          <div className="text-[13px] font-medium">{t('vault.empty')}</div>
        </div>
      ) : filteredIssues.length === 0 ? (
        <div className="rounded-[18px] bg-[var(--aether-tonal-teal-soft)] p-6 flex items-center justify-between gap-3 text-[var(--aether-tonal-on-teal-soft)]">
          <div className="flex items-center gap-3">
            <CheckCircle2 className="w-6 h-6 shrink-0" />
            <div className="text-[13px] font-medium">
              {activeFilter === 'all' ? t('vault.healthClean') : t('vault.noSearchMatches')}
            </div>
          </div>
          {activeFilter !== 'all' && (
            <button
              type="button"
              onClick={() => setActiveFilter('all')}
              className="px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome text-[11px] font-medium shadow-[var(--aether-shadow-rest)]"
            >
              {t('common.all')}
            </button>
          )}
        </div>
      ) : (
        <div className="space-y-2 rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-3.5">
          {activeFilter !== 'all' && (
            <div className="flex items-center justify-between px-1 text-[11px] text-chrome-muted">
              <span>{filteredIssues.length} {t('vault.entriesUnit')}</span>
              <button
                type="button"
                onClick={() => setActiveFilter('all')}
                className="text-[var(--aether-tonal-teal)] font-medium hover:underline"
              >
                {t('common.all')}
              </button>
            </div>
          )}
          {filteredIssues.map(({ entry, tags }) => (
            <div
              key={entry.id}
              className="p-3.5 rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] flex flex-wrap items-center justify-between gap-3"
            >
              <div className="min-w-0 flex-1">
                <div className="text-[13px] font-semibold text-chrome truncate">{entry.title}</div>
                <div className="text-[11px] text-chrome-muted truncate">
                  {entry.username}
                  {entry.origin ? ` • ${entry.origin}` : ''}
                </div>
                <div className="flex flex-wrap gap-1.5 mt-1.5">
                  {tags.map((tag, idx) => (
                    <span
                      key={`${tag.label}-${idx}`}
                      className={`px-2 py-0.5 rounded-[6px] text-[11px] font-semibold ${
                        tag.tone === 'rose'
                          ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
                          : tag.tone === 'cyan'
                            ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                            : 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)]'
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
                className="inline-flex items-center gap-1 px-3 py-1.5 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-[12px] font-medium shrink-0"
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
      ? 'text-[var(--aether-tonal-teal)]'
      : tone === 'rose'
        ? 'text-[var(--aether-danger-fg)]'
        : tone === 'cyan'
          ? 'text-[var(--aether-tonal-teal)]'
          : 'text-[var(--aether-warning-fg)]';

  return (
    <button
      type="button"
      aria-pressed={active}
      onClick={onClick}
      className={`p-3 rounded-[14px] text-left transition-colors space-y-1 shadow-[var(--aether-shadow-rest)] ${
        active
          ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] ring-2 ring-[var(--aether-tonal-indigo)]'
          : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)]'
      }`}
    >
      <div className={`text-lg font-bold tabular-nums ${toneClass}`}>{count}</div>
      <div className="text-[11px] text-chrome-muted leading-tight">{label}</div>
    </button>
  );
};
