import React from 'react';
import {
  ArrowDownToLine,
  CreditCard,
  FileText,
  Fingerprint,
  KeyRound,
  Layers,
  MapPin,
  Shield,
  ShieldCheck,
  Sliders,
  Zap,
  Star,
} from 'lucide-react';
import type { VaultHealthReport, VaultProtectionMode } from '@shared/security-types';
import { useI18n } from '../../../i18n';
import type { VaultView } from './vaultTypes';

export interface VaultSidebarProps {
  compact: boolean;
  view: VaultView;
  protectionMode: VaultProtectionMode | undefined;
  allCount: number;
  favoritesCount: number;
  loginsCount: number;
  notesCount: number;
  cardsCount: number;
  addressesCount: number;
  passkeysCount: number;
  health: VaultHealthReport | null;
  scoreColor: string;
  onSelectView: (view: VaultView) => void;
  onToggleGenerator: () => void;
  onOpenImportExport: () => void;
}

function getModeBadgeMeta(mode: VaultProtectionMode | undefined) {
  if (mode === 'device-seamless') {
    return {
      labelKey: 'vault.modeSeamlessBadge',
      icon: Zap,
      toneClass: 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]',
    };
  }
  if (mode === 'device-hello') {
    return {
      labelKey: 'vault.modeHelloBadge',
      icon: Fingerprint,
      toneClass: 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]',
    };
  }
  return {
    labelKey: 'vault.modeMasterBadge',
    icon: ShieldCheck,
    toneClass: 'bg-tonal-tile text-chrome-secondary shadow-[var(--aether-shadow-rest)]',
  };
}

export const VaultSidebar: React.FC<VaultSidebarProps> = ({
  compact,
  view,
  protectionMode,
  allCount,
  favoritesCount,
  loginsCount,
  notesCount,
  cardsCount,
  addressesCount,
  passkeysCount,
  health,
  scoreColor,
  onSelectView,
  onToggleGenerator,
  onOpenImportExport,
}) => {
  const { t } = useI18n();
  const modeMeta = getModeBadgeMeta(protectionMode);
  const ModeIcon = modeMeta.icon;

  const navItems: Array<{
    id: VaultView;
    label: string;
    icon: React.FC<{ className?: string }>;
    count?: number;
    badge?: React.ReactNode;
  }> = [
    { id: 'all', label: t('vault.navAll'), icon: Layers, count: allCount },
    { id: 'favorites', label: t('vault.navFavorites'), icon: Star, count: favoritesCount },
    { id: 'entries', label: t('vault.tabLogins'), icon: KeyRound, count: loginsCount },
    { id: 'notes', label: t('vault.navNotes'), icon: FileText, count: notesCount },
    { id: 'cards', label: t('vault.tabCards'), icon: CreditCard, count: cardsCount },
    { id: 'addresses', label: t('vault.tabAddresses'), icon: MapPin, count: addressesCount },
    { id: 'passkeys', label: t('vault.navPasskeys'), icon: Fingerprint, count: passkeysCount },
    {
      id: 'health',
      label: t('vault.healthTitle'),
      icon: Shield,
      badge:
        health && loginsCount > 0 ? (
          <span className={`font-mono text-[11px] font-bold tabular-nums ${scoreColor}`}>
            {health.score}%
          </span>
        ) : undefined,
    },
  ];

  // Compact mode: horizontal scrollable pill bar
  if (compact) {
    return (
      <nav
        aria-label={t('vault.title')}
        className="flex items-center gap-1.5 overflow-x-auto pb-1 shrink-0"
      >
        {navItems.map((item) => {
          const Icon = item.icon;
          const active = view === item.id;
          return (
            <button
              key={item.id}
              type="button"
              aria-pressed={active}
              onClick={() => onSelectView(item.id)}
              className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-r-md text-[11.5px] whitespace-nowrap shrink-0 transition-colors ${
                active
                  ? 'bg-tonal-tile text-[var(--aether-tonal-indigo)] font-semibold shadow-[var(--aether-shadow-rest)]'
                  : 'bg-[var(--aether-tonal-surface-low)] text-chrome-muted hover:text-chrome font-medium'
              }`}
            >
              <Icon className="w-3.5 h-3.5 shrink-0" />
              <span>{item.label}</span>
              {typeof item.count === 'number' && (
                <span className="font-mono text-[11px] tabular-nums opacity-75">
                  ({item.count})
                </span>
              )}
              {item.badge}
            </button>
          );
        })}
        <button
          type="button"
          aria-pressed={view === 'security'}
          onClick={() => onSelectView('security')}
          className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-r-md text-[11.5px] whitespace-nowrap shrink-0 transition-colors ${
            view === 'security'
              ? 'bg-tonal-tile text-[var(--aether-tonal-indigo)] font-semibold shadow-[var(--aether-shadow-rest)]'
              : 'bg-[var(--aether-tonal-surface-low)] text-chrome-muted hover:text-chrome font-medium'
          }`}
        >
          <ShieldCheck className="w-3.5 h-3.5 shrink-0" />
          <span>{t('vault.navSecurity')}</span>
        </button>
      </nav>
    );
  }

  // Desktop left navigation rail (~220px)
  return (
    <aside
      aria-label={t('vault.title')}
      className="w-[220px] shrink-0 rounded-r-2xl bg-[var(--aether-tonal-surface-low)] p-3 flex flex-col gap-4 overflow-y-auto min-h-0"
    >
      {/* Active protection mode pill */}
      <button
        type="button"
        onClick={() => onSelectView('security')}
        className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-r-lg text-[11px] font-semibold w-full text-start transition-opacity hover:opacity-90 ${modeMeta.toneClass}`}
      >
        <ModeIcon className="w-3.5 h-3.5 shrink-0" />
        <span className="truncate">{t(modeMeta.labelKey)}</span>
      </button>

      {/* Primary Categories */}
      <nav className="space-y-0.5 flex-1">
        {navItems.map((item) => {
          const Icon = item.icon;
          const active = view === item.id;
          return (
            <button
              key={item.id}
              type="button"
              aria-pressed={active}
              onClick={() => onSelectView(item.id)}
              className={`w-full flex items-center gap-2.5 px-3 py-2 rounded-r-lg text-[12px] text-start transition-colors ${
                active
                  ? 'bg-tonal-tile text-[var(--aether-tonal-indigo)] font-semibold shadow-[var(--aether-shadow-rest)]'
                  : 'text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)] font-medium'
              }`}
            >
              <Icon className="w-4 h-4 shrink-0" />
              <span className="flex-1 truncate">{item.label}</span>
              {typeof item.count === 'number' && (
                <span className="font-mono text-[11px] tabular-nums opacity-70 shrink-0">
                  {item.count}
                </span>
              )}
              {item.badge}
            </button>
          );
        })}
      </nav>

      {/* Utilities */}
      <div className="pt-3 border-t border-[var(--aether-border)] space-y-1">
        <div className="px-3 pb-1 text-[11px] font-mono font-semibold uppercase tracking-wider text-chrome-muted">
          {t('vault.navTools')}
        </div>
        <button
          type="button"
          onClick={onToggleGenerator}
          className="w-full flex items-center gap-2.5 px-3 py-1.5 rounded-r-lg text-[12px] text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)] text-start transition-colors"
        >
          <Sliders className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
          <span className="truncate">{t('vault.generate')}</span>
        </button>
        <button
          type="button"
          onClick={onOpenImportExport}
          className="w-full flex items-center gap-2.5 px-3 py-1.5 rounded-r-lg text-[12px] text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)] text-start transition-colors"
        >
          <ArrowDownToLine className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)] shrink-0" />
          <span className="truncate">{t('vault.importExportBtn')}</span>
        </button>
        <button
          type="button"
          aria-pressed={view === 'security'}
          onClick={() => onSelectView('security')}
          className={`w-full flex items-center gap-2.5 px-3 py-1.5 rounded-r-lg text-[12px] text-start transition-colors ${
            view === 'security'
              ? 'bg-tonal-tile text-[var(--aether-tonal-indigo)] font-semibold shadow-[var(--aether-shadow-rest)]'
              : 'text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)] font-medium'
          }`}
        >
          <ShieldCheck className="w-3.5 h-3.5 shrink-0" />
          <span className="truncate">{t('vault.navSecurity')}</span>
        </button>
      </div>
    </aside>
  );
};
