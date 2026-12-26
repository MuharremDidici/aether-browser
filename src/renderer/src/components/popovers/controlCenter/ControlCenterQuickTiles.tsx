import React from 'react';
import { BookOpen, ChevronRight, Cpu, GlobeLock, Shield } from 'lucide-react';
import type { EcoMode } from '@shared/types';
import type { TunnelStatus } from '@shared/security-types';
import { tl } from '../../../i18n';
import { ToggleSwitch } from '../../ToggleSwitch';

interface ControlCenterQuickTilesProps {
  shieldEnabled: boolean;
  blockedCount: number;
  tunnelStatus: TunnelStatus;
  tunnelModeLabel: string;
  ecoMode: EcoMode;
  ecoModeLabel: string;
  totalMemoryMB?: number;
  isInternal: boolean;
  readerActive: boolean;
  shieldShortcut?: string;
  readerShortcut?: string;
  onToggleShield: () => void;
  onToggleTunnel: () => void;
  onCycleEco: () => void;
  onToggleReader: () => void;
  onOpenPopover: (popover: 'shield' | 'tunnel' | 'eco') => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export const ControlCenterQuickTiles: React.FC<ControlCenterQuickTilesProps> = ({
  shieldEnabled,
  blockedCount,
  tunnelStatus,
  tunnelModeLabel,
  ecoMode,
  ecoModeLabel,
  totalMemoryMB,
  isInternal,
  readerActive,
  shieldShortcut,
  readerShortcut,
  onToggleShield,
  onToggleTunnel,
  onCycleEco,
  onToggleReader,
  onOpenPopover,
  t,
}) => {
  const tunnelActive = tunnelStatus.mode !== 'off';
  const ecoActive = ecoMode === 'eco' || ecoMode === 'ultra-eco';

  return (
    <div className="grid grid-cols-2 gap-2">
      <div
        className={`relative rounded-ae-lg shadow-ae-rest p-2.5 space-y-1.5 transition-colors ${
          shieldEnabled
            ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
            : 'bg-tonal-tile hover:bg-tonal-surface'
        }`}
      >
        <div className="flex items-center justify-between gap-1.5">
          <Shield
            className={`w-4 h-4 shrink-0 ${
              shieldEnabled ? 'text-tonal-on-teal-soft' : 'text-chrome-muted'
            }`}
          />
          <div className="flex items-center gap-1 shrink-0">
            <ToggleSwitch
              size="sm"
              ariaLabel={t('shield.title')}
              checked={shieldEnabled}
              onChange={onToggleShield}
            />
            <button
              type="button"
              aria-label={`${t('shield.title')} - ${t('controlCenter.openDetails')}`}
              onClick={() => onOpenPopover('shield')}
              className={`btn-ghost w-6 h-6 min-w-6 min-h-6 rounded-ae-md ${
                shieldEnabled ? 'text-tonal-on-teal-soft' : ''
              }`}
            >
              <ChevronRight className="w-3.5 h-3.5 rtl:rotate-180" />
            </button>
          </div>
        </div>
        <div className="min-w-0">
          <div className="flex items-center justify-between gap-1.5">
            <div
              className={`text-caption font-semibold tracking-tight truncate ${
                shieldEnabled ? 'text-tonal-on-teal-soft' : 'text-chrome'
              }`}
            >
              {t('shield.title')}
            </div>
            {shieldShortcut && <kbd className="aether-kbd shrink-0">{shieldShortcut}</kbd>}
          </div>
          <div
            className={`text-caption truncate mt-0.5 font-mono tabular-nums ${
              shieldEnabled
                ? 'text-[color-mix(in_srgb,var(--aether-tonal-on-teal-soft)_85%,transparent)]'
                : 'text-chrome-muted'
            }`}
          >
            {shieldEnabled
              ? t('controlCenter.blockedShort', { count: blockedCount })
              : t('common.disabled')}
          </div>
        </div>
      </div>

      <div
        className={`relative rounded-ae-lg shadow-ae-rest p-2.5 space-y-1.5 transition-colors ${
          tunnelActive
            ? 'bg-tonal-indigo text-tonal-on-indigo'
            : 'bg-tonal-tile hover:bg-tonal-surface'
        }`}
      >
        <div className="flex items-center justify-between gap-1.5">
          <GlobeLock
            className={`w-4 h-4 shrink-0 ${
              tunnelActive ? 'text-tonal-on-indigo' : 'text-chrome-muted'
            }`}
          />
          <div className="flex items-center gap-1 shrink-0">
            <ToggleSwitch
              size="sm"
              ariaLabel={t('tunnel.title')}
              checked={tunnelActive}
              onChange={onToggleTunnel}
            />
            <button
              type="button"
              aria-label={`${t('tunnel.title')} - ${t('controlCenter.openDetails')}`}
              onClick={() => onOpenPopover('tunnel')}
              className={`btn-ghost w-6 h-6 min-w-6 min-h-6 rounded-ae-md ${
                tunnelActive ? 'text-tonal-on-indigo' : ''
              }`}
            >
              <ChevronRight className="w-3.5 h-3.5 rtl:rotate-180" />
            </button>
          </div>
        </div>
        <div className="min-w-0">
          <div
            className={`text-caption font-semibold tracking-tight truncate ${
              tunnelActive ? 'text-tonal-on-indigo' : 'text-chrome'
            }`}
          >
            {t('tunnel.title')}
          </div>
          <div
            className={`text-caption truncate mt-0.5 font-mono tabular-nums ${
              tunnelActive
                ? 'text-[color-mix(in_srgb,var(--aether-tonal-on-indigo)_85%,transparent)]'
                : 'text-chrome-muted'
            }`}
          >
            {tunnelModeLabel}
          </div>
        </div>
      </div>

      <div
        className={`relative rounded-ae-lg shadow-ae-rest transition-colors ${
          ecoActive
            ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
            : 'bg-tonal-tile hover:bg-tonal-surface'
        }`}
      >
        <button
          type="button"
          onClick={onCycleEco}
          className="w-full p-2.5 pe-8 rounded-ae-lg text-start transition-[transform] active:scale-[0.985]"
        >
          <Cpu
            className={`w-4 h-4 mb-1.5 ${
              ecoActive ? 'text-tonal-on-teal-soft' : 'text-tonal-teal'
            }`}
          />
          <div
            className={`text-caption font-semibold tracking-tight truncate ${
              ecoActive ? 'text-tonal-on-teal-soft' : 'text-chrome'
            }`}
          >
            {t('eco.title')}
          </div>
          <div
            className={`text-caption truncate mt-0.5 font-mono tabular-nums ${
              ecoActive
                ? 'text-[color-mix(in_srgb,var(--aether-tonal-on-teal-soft)_85%,transparent)]'
                : 'text-chrome-muted'
            }`}
          >
            {ecoModeLabel}
            {totalMemoryMB !== undefined ? ` · ${Math.round(totalMemoryMB)} MB` : ''}
          </div>
        </button>
        <button
          type="button"
          aria-label={`${t('eco.title')} - ${t('controlCenter.openDetails')}`}
          onClick={() => onOpenPopover('eco')}
          className={`absolute top-2 end-2 btn-ghost w-6 h-6 min-w-6 min-h-6 rounded-ae-md ${
            ecoActive ? 'text-tonal-on-teal-soft' : ''
          }`}
        >
          <ChevronRight className="w-3.5 h-3.5 rtl:rotate-180" />
        </button>
      </div>

      <div
        className={`relative rounded-ae-lg shadow-ae-rest transition-colors ${
          readerActive
            ? 'bg-tonal-indigo text-tonal-on-indigo'
            : 'bg-tonal-tile hover:bg-tonal-surface'
        }`}
      >
        <button
          type="button"
          disabled={isInternal}
          aria-pressed={readerActive}
          onClick={onToggleReader}
          className="w-full p-2.5 rounded-ae-lg text-start transition-[transform] active:scale-[0.985] disabled:opacity-45 disabled:cursor-not-allowed"
        >
          <BookOpen
            className={`w-4 h-4 mb-1.5 ${
              readerActive ? 'text-tonal-on-indigo' : 'text-chrome-muted'
            }`}
          />
          <div className="flex items-center justify-between gap-1.5">
            <div
              className={`text-caption font-semibold tracking-tight truncate ${
                readerActive ? 'text-tonal-on-indigo' : 'text-chrome'
              }`}
            >
              {t('reader.title')}
            </div>
            {readerShortcut && <kbd className="aether-kbd shrink-0">{readerShortcut}</kbd>}
          </div>
          <div
            className={`text-caption truncate mt-0.5 ${
              readerActive
                ? 'text-[color-mix(in_srgb,var(--aether-tonal-on-indigo)_85%,transparent)]'
                : 'text-chrome-muted'
            }`}
          >
            {isInternal
              ? tl(t, 'controlCenter.readerUnavailable', 'Web pages only')
              : readerActive
                ? t('common.active')
                : t('common.disabled')}
          </div>
        </button>
      </div>
    </div>
  );
};
