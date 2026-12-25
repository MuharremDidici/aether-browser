import React from 'react';
import {
  Ban,
  ChevronDown,
  ChevronRight,
  EyeOff,
  Fingerprint,
  Link2Off,
  Lock,
  RefreshCw,
  Shield,
  ShieldAlert,
} from 'lucide-react';
import type { BounceTrackerStatus, FilterListsStatus } from '@shared/types';
import type { BlockedRequestEvent, ShieldConfig } from '@shared/security-types';
import { tl } from '../../../i18n';
import { formatNumber, getHostname } from '../../../utils/format';
import { ShieldToggleRow, getShieldCategoryLabel } from './ShieldParts';

interface ShieldAdvancedSectionProps {
  shield: ShieldConfig;
  showAdvanced: boolean;
  tabBlocked: BlockedRequestEvent[];
  bounceStatus: BounceTrackerStatus | null;
  canPurgeBounce: boolean;
  purgingBounce: boolean;
  filterStatus: FilterListsStatus | null;
  updatingLists: boolean;
  lang: string;
  onToggleAdvanced: () => void;
  onUpdateShield: (patch: Partial<ShieldConfig>) => void;
  onPurgeBounce: () => void;
  onUpdateLists: () => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export const ShieldAdvancedSection: React.FC<ShieldAdvancedSectionProps> = ({
  shield,
  showAdvanced,
  tabBlocked,
  bounceStatus,
  canPurgeBounce,
  purgingBounce,
  filterStatus,
  updatingLists,
  lang,
  onToggleAdvanced,
  onUpdateShield,
  onPurgeBounce,
  onUpdateLists,
  t,
}) => (
  <div className="rounded-ae-lg bg-tonal-tile shadow-ae-rest overflow-hidden">
    <button
      type="button"
      onClick={onToggleAdvanced}
      aria-expanded={showAdvanced}
      className="w-full flex items-center justify-between px-3.5 py-2.5 text-caption font-semibold text-chrome hover:bg-tonal-surface transition-colors"
    >
      <span>{t('shield.globalProtections')}</span>
      {showAdvanced ? (
        <ChevronDown className="w-4 h-4 text-chrome-muted" />
      ) : (
        <ChevronRight className="w-4 h-4 text-chrome-muted rtl:rotate-180" />
      )}
    </button>

    {showAdvanced && (
      <div className="px-3.5 pb-3 pt-2.5 border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)] space-y-3 bg-[color-mix(in_srgb,var(--aether-tonal-surface)_35%,transparent)]">
        <div
          className={`space-y-2 transition-opacity ${
            !shield.enabled ? 'opacity-45 pointer-events-none' : ''
          }`}
        >
          <ShieldToggleRow
            icon={<Ban className="w-3.5 h-3.5 text-tonal-teal" />}
            label={t('settings.blockAds')}
            checked={shield.blockAds}
            disabled={!shield.enabled}
            onChange={(v) => onUpdateShield({ blockAds: v })}
          />
          <ShieldToggleRow
            icon={<EyeOff className="w-3.5 h-3.5 text-tonal-indigo" />}
            label={t('settings.blockTrackers')}
            checked={shield.blockTrackers}
            disabled={!shield.enabled}
            onChange={(v) => onUpdateShield({ blockTrackers: v })}
          />
          <ShieldToggleRow
            icon={<Lock className="w-3.5 h-3.5 text-tonal-teal" />}
            label={t('shield.httpsOnly')}
            checked={shield.httpsOnly}
            disabled={!shield.enabled}
            onChange={(v) => onUpdateShield({ httpsOnly: v })}
          />
          <ShieldToggleRow
            icon={<Fingerprint className="w-3.5 h-3.5 text-tonal-indigo" />}
            label={t('shield.antiFingerprint')}
            checked={shield.antiFingerprint}
            disabled={!shield.enabled}
            onChange={(v) => onUpdateShield({ antiFingerprint: v })}
          />
          <ShieldToggleRow
            icon={<Shield className="w-3.5 h-3.5 text-accent" />}
            label={t('shield.block3pCookies')}
            checked={shield.blockThirdPartyCookies}
            disabled={!shield.enabled}
            onChange={(v) => onUpdateShield({ blockThirdPartyCookies: v })}
          />
          <ShieldToggleRow
            icon={<ShieldAlert className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />}
            label={t('shield.blockCookieBanners')}
            checked={shield.blockCookieBanners}
            disabled={!shield.enabled}
            onChange={(v) => onUpdateShield({ blockCookieBanners: v })}
          />
          <ShieldToggleRow
            icon={<Link2Off className="w-3.5 h-3.5 text-chrome-muted" />}
            label={t('shield.stripTracking')}
            checked={shield.stripTrackingParams}
            disabled={!shield.enabled}
            onChange={(v) => onUpdateShield({ stripTrackingParams: v })}
          />
        </div>

        <div className="pt-2.5 border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)] space-y-1.5">
          <div className="flex items-center justify-between">
            <span className="aether-section-label">{t('shield.recentlyBlocked')}</span>
            {tabBlocked.length > 0 && (
              <span className="aether-badge bg-tonal-teal-soft text-tonal-on-teal-soft font-mono tabular-nums">
                {formatNumber(tabBlocked.length, lang)}
              </span>
            )}
          </div>
          {tabBlocked.length === 0 ? (
            <div className="text-caption text-chrome-muted py-1">
              {t('shield.noneBlockedYet')}
            </div>
          ) : (
            <div className="max-h-28 overflow-y-auto space-y-1 pe-0.5">
              {tabBlocked.slice(0, 12).map((ev, i) => (
                <div
                  key={`${ev.timestamp}-${i}`}
                  title={ev.url}
                  className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-ae-md bg-tonal-tile shadow-ae-rest text-caption"
                >
                  <span className="truncate text-chrome font-mono">{getHostname(ev.url)}</span>
                  <span
                    className={`aether-badge shrink-0 ${
                      ev.category === 'ad'
                        ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
                        : ev.category === 'tracker'
                          ? 'bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)]'
                          : 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)]'
                    }`}
                  >
                    {getShieldCategoryLabel(ev.category, t)}
                  </span>
                </div>
              ))}
            </div>
          )}
        </div>

        {bounceStatus && canPurgeBounce && (
          <div className="flex items-center justify-between gap-2 px-2.5 py-2 rounded-ae-md bg-tonal-tile shadow-ae-rest text-caption">
            <span className="text-chrome-secondary truncate font-mono tabular-nums">
              {tl(
                t,
                'privacy.bounceSummary',
                `Bounce: ${bounceStatus.pendingCount} pending · ${bounceStatus.totalPurged} purged`,
                {
                  pending: bounceStatus.pendingCount,
                  purged: bounceStatus.totalPurged,
                }
              )}
            </span>
            <button
              type="button"
              disabled={purgingBounce}
              onClick={onPurgeBounce}
              className="inline-flex items-center gap-1 text-tonal-indigo hover:opacity-85 font-semibold disabled:opacity-50 shrink-0"
            >
              {tl(t, 'privacy.bouncePurgeBtn', 'Purge Trackers')}
            </button>
          </div>
        )}

        <div className="flex items-center justify-between gap-2 px-2.5 py-2 rounded-ae-md bg-tonal-tile shadow-ae-rest text-caption">
          <span className="text-chrome-secondary truncate font-mono tabular-nums">
            {filterStatus
              ? t('filters.rulesActive', { count: formatNumber(filterStatus.totalRules, lang) })
              : t('filters.title')}
          </span>
          <button
            type="button"
            disabled={updatingLists}
            onClick={onUpdateLists}
            className="inline-flex items-center gap-1 text-tonal-indigo hover:opacity-85 font-semibold disabled:opacity-50 shrink-0"
          >
            <RefreshCw className={`w-3 h-3 ${updatingLists ? 'animate-spin motion-reduce:animate-none' : ''}`} />
            {updatingLists ? t('filters.updating') : t('filters.updateBtn')}
          </button>
        </div>
      </div>
    )}
  </div>
);
