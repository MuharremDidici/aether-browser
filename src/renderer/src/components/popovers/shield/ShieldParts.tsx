import React from 'react';
import {
  ChevronDown,
  ChevronRight,
  Code2,
  GlobeLock,
  RotateCcw,
} from 'lucide-react';
import type { BlockedRequestEvent, SiteShieldOverride } from '@shared/security-types';
import { tl } from '../../../i18n';
import { formatNumber } from '../../../utils/format';
import { Checkbox } from '../../Checkbox';
import { ToggleSwitch } from '../../ToggleSwitch';

export function getShieldCategoryLabel(
  category: BlockedRequestEvent['category'],
  t: (key: string) => string
): string {
  switch (category) {
    case 'ad':
      return t('shield.adsBlocked');
    case 'tracker':
      return t('shield.trackers');
    case 'cryptominer':
      return t('shield.cryptominers');
    case 'malware':
      return t('shield.safeBrowsing');
    case 'custom':
    default:
      return t('shield.customRule');
  }
}

export const StatTile: React.FC<{
  icon: React.ReactNode;
  label: string;
  value: string | number;
}> = ({ icon, label, value }) => (
  <div className="px-3 py-2.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest flex items-center gap-2.5 min-w-0">
    <span className="w-7 h-7 rounded-ae-md bg-tonal-surface flex items-center justify-center shrink-0">
      {icon}
    </span>
    <div className="min-w-0 flex-1">
      <div className="text-subhead font-mono font-bold leading-tight tabular-nums text-chrome">
        {value}
      </div>
      <div className="text-caption text-chrome-muted truncate mt-0.5">{label}</div>
    </div>
  </div>
);

export const ShieldToggleRow: React.FC<{
  icon: React.ReactNode;
  label: string;
  checked: boolean;
  disabled: boolean;
  onChange: (checked: boolean) => void;
}> = ({ icon, label, checked, disabled, onChange }) => (
  <div className="flex items-center justify-between gap-2 text-caption">
    <span className="flex items-center gap-2 min-w-0 text-chrome-secondary">
      <span className="shrink-0">{icon}</span>
      <span className="truncate">{label}</span>
    </span>
    <ToggleSwitch
      size="sm"
      ariaLabel={label}
      checked={checked}
      disabled={disabled}
      onChange={onChange}
    />
  </div>
);

interface ShieldSiteSectionProps {
  host: string;
  shieldEnabled: boolean;
  siteActive: boolean;
  siteOverride: SiteShieldOverride | undefined;
  effectiveSite: SiteShieldOverride;
  blockedOnSite: number;
  aggressiveShieldDefault: boolean;
  dohEnabled: boolean;
  dohProvider: string;
  showSiteControls: boolean;
  lang: string;
  onToggleSiteControls: () => void;
  onToggleWhitelist: () => void;
  onUpdateSiteOverride: (patch: Partial<SiteShieldOverride>) => void;
  onResetSiteOverride: () => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export const ShieldSiteSection: React.FC<ShieldSiteSectionProps> = ({
  host,
  shieldEnabled,
  siteActive,
  siteOverride,
  effectiveSite,
  blockedOnSite,
  aggressiveShieldDefault,
  dohEnabled,
  dohProvider,
  showSiteControls,
  lang,
  onToggleSiteControls,
  onToggleWhitelist,
  onUpdateSiteOverride,
  onResetSiteOverride,
  t,
}) => (
  <div
    className={`rounded-ae-lg bg-tonal-tile shadow-ae-rest overflow-hidden transition-opacity ${
      siteActive ? '' : 'opacity-80'
    } ${!shieldEnabled ? 'opacity-50' : ''}`}
  >
    <div className="px-3.5 py-3 flex items-center justify-between gap-3">
      <div className="min-w-0 flex-1 space-y-0.5">
        <div className="flex items-center gap-1.5 min-w-0">
          <span
            className={`w-2 h-2 rounded-full shrink-0 ${
              siteActive ? 'bg-tonal-teal' : 'bg-[var(--aether-danger-fg)]'
            }`}
          />
          <span className="text-caption font-semibold text-chrome truncate font-mono">{host}</span>
        </div>
        <div className="flex items-center gap-2 flex-wrap">
          <span className="text-caption text-chrome-secondary">
            {siteActive ? t('shield.siteActive') : t('shield.sitePaused')}
          </span>
          {siteOverride && (
            <span className="aether-badge bg-tonal-teal-soft text-tonal-on-teal-soft">
              {t('shield.siteOverrideCustom')}
            </span>
          )}
          {aggressiveShieldDefault && (
            <span className="aether-badge bg-tonal-surface text-chrome-muted">
              {tl(t, 'shield.aggressiveBadge', 'Aggressive')}
            </span>
          )}
        </div>
      </div>
      <ToggleSwitch
        ariaLabel={`${t('shield.title')}: ${host}`}
        checked={siteActive}
        disabled={!shieldEnabled}
        onChange={onToggleWhitelist}
      />
    </div>

    <div className="px-3.5 py-2.5 bg-[color-mix(in_srgb,var(--aether-tonal-surface)_55%,transparent)] flex items-center justify-between gap-2">
      <div className="flex items-baseline gap-2 min-w-0">
        <span className="text-title font-mono font-bold leading-none tabular-nums text-tonal-indigo">
          {formatNumber(blockedOnSite, lang)}
        </span>
        <span className="text-caption text-chrome-muted truncate">
          {t('shield.blockedThisSite')}
        </span>
      </div>
      <div className="flex items-center gap-1.5 shrink-0">
        {effectiveSite.blockScripts && (
          <span
            title={t('shield.blockScripts')}
            className="aether-badge bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] shrink-0"
          >
            <Code2 className="w-3 h-3" />
            {t('shield.scriptsBlocked')}
          </span>
        )}
        {dohEnabled && (
          <span
            title={`${t('doh.title')}: ${dohProvider}`}
            className="aether-badge bg-tonal-teal-soft text-tonal-on-teal-soft shrink-0"
          >
            <GlobeLock className="w-3 h-3" />
            DoH
          </span>
        )}
      </div>
    </div>

    <div className="border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)]">
      <button
        type="button"
        disabled={!siteActive}
        aria-expanded={showSiteControls}
        onClick={onToggleSiteControls}
        className="w-full flex items-center justify-between px-3.5 py-2 text-caption font-medium text-chrome-secondary hover:text-chrome hover:bg-tonal-surface disabled:opacity-45 transition-colors"
      >
        <span>{t('shield.siteOverrideTitle')}</span>
        {showSiteControls ? (
          <ChevronDown className="w-3.5 h-3.5 text-chrome-muted" />
        ) : (
          <ChevronRight className="w-3.5 h-3.5 text-chrome-muted rtl:rotate-180" />
        )}
      </button>

      {showSiteControls && (
        <div
          className={`px-3.5 pb-3 pt-2 space-y-2 border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)] bg-[color-mix(in_srgb,var(--aether-tonal-surface)_40%,transparent)] ${
            !siteActive ? 'opacity-50 pointer-events-none' : ''
          }`}
        >
          <Checkbox
            checked={effectiveSite.blockAds}
            disabled={!siteActive}
            onChange={(v) => onUpdateSiteOverride({ blockAds: v })}
            label={t('settings.blockAds')}
          />
          <Checkbox
            checked={effectiveSite.blockTrackers}
            disabled={!siteActive}
            onChange={(v) => onUpdateSiteOverride({ blockTrackers: v })}
            label={t('settings.blockTrackers')}
          />
          <Checkbox
            checked={effectiveSite.blockScripts}
            disabled={!siteActive}
            onChange={(v) => onUpdateSiteOverride({ blockScripts: v })}
            label={
              <span className="inline-flex items-center gap-1.5">
                <Code2 className="w-3 h-3 text-[var(--aether-warning-fg)]" />
                {t('shield.blockScripts')}
              </span>
            }
          />
          <Checkbox
            checked={effectiveSite.antiFingerprint}
            disabled={!siteActive}
            onChange={(v) => onUpdateSiteOverride({ antiFingerprint: v })}
            label={t('shield.antiFingerprint')}
          />
          <Checkbox
            checked={effectiveSite.blockThirdPartyCookies}
            disabled={!siteActive}
            onChange={(v) => onUpdateSiteOverride({ blockThirdPartyCookies: v })}
            label={t('shield.block3pCookies')}
          />
          <Checkbox
            checked={effectiveSite.httpsOnly}
            disabled={!siteActive}
            onChange={(v) => onUpdateSiteOverride({ httpsOnly: v })}
            label={t('shield.httpsOnly')}
          />
          {siteOverride && (
            <button
              type="button"
              disabled={!siteActive}
              onClick={onResetSiteOverride}
              className="aether-btn-secondary w-full py-1.5 text-caption disabled:opacity-50"
            >
              <RotateCcw className="w-3 h-3" />
              {t('shield.siteOverrideReset')}
            </button>
          )}
        </div>
      )}
    </div>
  </div>
);
