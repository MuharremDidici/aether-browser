import React, { useMemo, useState } from 'react';
import { CheckCircle2, Edit2, RefreshCw, ShieldAlert, ShieldCheck } from 'lucide-react';
import type {
  VaultBreachReport,
  VaultEntrySummary,
  VaultHealthReport,
} from '@shared/security-types';
import { useSettings } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';

export interface VaultHealthPanelProps {
  entries: VaultEntrySummary[];
  health: VaultHealthReport | null;
  scoreColor: string;
  onEditEntry: (entryId: string) => void;
}

export const VaultHealthPanel: React.FC<VaultHealthPanelProps> = ({
  entries,
  health,
  scoreColor,
  onEditEntry,
}) => {
  const { api } = useSettings();
  const { t } = useI18n();

  const [checkingBreaches, setCheckingBreaches] = useState(false);
  const [breachReport, setBreachReport] = useState<VaultBreachReport | null>(null);
  const [breachError, setBreachError] = useState(false);

  const handleCheckBreaches = async () => {
    if (checkingBreaches) return;
    setCheckingBreaches(true);
    setBreachError(false);
    try {
      const report = await api.vault.checkBreaches();
      setBreachReport(report);
      if (report.error) {
        setBreachError(true);
      }
    } catch {
      setBreachError(true);
    } finally {
      setCheckingBreaches(false);
    }
  };

  const breachCountMap = useMemo(() => {
    const map = new Map<string, number>();
    for (const item of breachReport?.breachedEntries ?? []) {
      map.set(item.id, item.count);
    }
    return map;
  }, [breachReport]);

  const healthIssueItems = useMemo(() => {
    if (!health) return [];
    const weakSet = new Set(health.weakIds ?? []);
    const reusedSet = new Set(health.reusedIds ?? []);
    const oldSet = new Set(health.oldIds ?? []);
    return entries
      .map((entry) => {
        const tags: Array<{ label: string; tone: 'rose' | 'amber' | 'orange' | 'cyan' }> = [];
        const breachCount = breachCountMap.get(entry.id);
        if (breachCount && breachCount > 0) {
          tags.push({
            label: t('vault.breachEntryCount', { count: breachCount }),
            tone: 'rose',
          });
        }
        if (weakSet.has(entry.id)) tags.push({ label: t('vault.healthWeak'), tone: 'rose' });
        if (reusedSet.has(entry.id)) tags.push({ label: t('vault.healthReused'), tone: 'amber' });
        if (oldSet.has(entry.id)) tags.push({ label: t('vault.healthOld'), tone: 'orange' });
        if (!entry.hasTotp) tags.push({ label: t('vault.healthMissingTotp'), tone: 'cyan' });
        return { entry, tags };
      })
      .filter((item) => item.tags.length > 0);
  }, [entries, health, breachCountMap, t]);

  return (
    <div className="flex-1 overflow-y-auto space-y-4">
      <div className="surface-specular rounded-2xl bg-chrome-surface border border-chrome p-5 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div>
            <div className="text-[11px] uppercase tracking-wider text-chrome-muted">
              {t('vault.healthScore')}
            </div>
            <div className={`text-4xl font-bold tabular-nums ${scoreColor}`}>
              {health ? `${health.score}/100` : '—'}
            </div>
          </div>
          <div className="flex-1 min-w-[200px] max-w-md space-y-1.5">
            <div className="h-2.5 rounded-full bg-chrome-bg overflow-hidden border border-chrome">
              <div
                className={`h-full transition-[width] duration-150 ${
                  (health?.score ?? 100) >= 85
                    ? 'bg-emerald-400'
                    : (health?.score ?? 100) >= 60
                      ? 'bg-amber-400'
                      : 'bg-rose-500'
                }`}
                style={{ width: `${health?.score ?? 0}%` }}
              />
            </div>
            <div className="text-[11px] text-chrome-muted">
              {health && health.score >= 95 && healthIssueItems.length === 0
                ? t('vault.healthClean')
                : `${entries.length} ${t('vault.entriesUnit')} · ${health?.totpEnabledCount ?? entries.filter((e) => e.hasTotp).length} ${t('vault.totpBadge')}`}
            </div>
          </div>
        </div>

        <div className="grid grid-cols-2 sm:grid-cols-5 gap-2.5">
          <HealthStat label={t('vault.healthWeak')} count={health?.weakCount ?? 0} tone="rose" />
          <HealthStat label={t('vault.healthShort')} count={health?.shortCount ?? 0} tone="amber" />
          <HealthStat
            label={t('vault.healthReused')}
            count={health?.reusedCount ?? 0}
            tone="orange"
          />
          <HealthStat label={t('vault.healthOld')} count={health?.oldCount ?? 0} tone="amber" />
          <HealthStat
            label={t('vault.healthMissingTotp')}
            count={health?.missingTotpCount ?? 0}
            tone="cyan"
          />
        </div>
      </div>

      {/* Opt-In K-Anonymity Breach Check */}
      <div className="surface-specular rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="space-y-0.5 min-w-0 flex-1">
            <div className="text-[13px] font-semibold flex items-center gap-1.5">
              <ShieldAlert className="w-4 h-4 text-accent shrink-0" />
              <span>{t('vault.breachCheck')}</span>
            </div>
            <p className="text-[11px] text-chrome-muted">{t('vault.breachPrivacyNote')}</p>
          </div>
          <button
            type="button"
            disabled={checkingBreaches || entries.length === 0}
            onClick={() => void handleCheckBreaches()}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90 disabled:opacity-50 shrink-0"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${checkingBreaches ? 'animate-spin' : ''}`} />
            {checkingBreaches ? t('vault.breachChecking') : t('vault.breachCheck')}
          </button>
        </div>

        {breachError ? (
          <div className="flex items-center gap-2 px-3 py-2 rounded-xl bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[12px]">
            <ShieldAlert className="w-4 h-4 shrink-0" />
            <span>{t('vault.breachError')}</span>
          </div>
        ) : (
          breachReport && (
            <div
              className={`flex items-center gap-2 px-3 py-2 rounded-xl text-[12px] font-medium ${
                breachReport.breachedEntries.length > 0
                  ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
                  : 'bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)]'
              }`}
            >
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
          )
        )}
      </div>

      {healthIssueItems.length === 0 ? (
        <div className="surface-specular rounded-2xl bg-[var(--aether-success-bg)] border border-emerald-500/30 p-6 flex items-center gap-3 text-[var(--aether-success-fg)]">
          <CheckCircle2 className="w-6 h-6 text-[var(--aether-success-fg)] shrink-0" />
          <div className="text-[13px] font-medium">{t('vault.healthClean')}</div>
        </div>
      ) : (
        <div className="space-y-2">
          {healthIssueItems.map(({ entry, tags }) => (
            <div
              key={entry.id}
              className="p-3.5 rounded-xl bg-chrome-surface border border-chrome flex flex-wrap items-center justify-between gap-3"
            >
              <div className="min-w-0 flex-1">
                <div className="text-[13px] font-semibold truncate">{entry.title}</div>
                <div className="text-[11px] text-chrome-muted truncate">
                  {entry.username} • {entry.origin}
                </div>
                <div className="flex flex-wrap gap-1.5 mt-1.5">
                  {tags.map((tag, idx) => (
                    <span
                      key={`${tag.label}-${idx}`}
                      className={`px-2 py-0.5 rounded-md text-[10px] font-semibold ${
                        tag.tone === 'rose'
                          ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
                          : tag.tone === 'cyan'
                            ? 'bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)]'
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
                className="inline-flex items-center gap-1 px-3 py-1.5 rounded-lg bg-accent-soft text-accent hover:opacity-90 text-[12px] font-medium shrink-0"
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
}> = ({ label, count, tone }) => {
  const toneClass =
    count === 0
      ? 'text-[var(--aether-success-fg)]'
      : tone === 'rose'
        ? 'text-[var(--aether-danger-fg)]'
        : tone === 'cyan'
          ? 'text-[var(--aether-info-fg)]'
          : 'text-[var(--aether-warning-fg)]';

  return (
    <div className="p-3 rounded-xl bg-chrome-bg border border-chrome space-y-1">
      <div className={`text-lg font-bold tabular-nums ${toneClass}`}>{count}</div>
      <div className="text-[11px] text-chrome-muted leading-tight">{label}</div>
    </div>
  );
};
