import React, { useEffect, useRef, useState } from 'react';
import {
  ArrowDownToLine,
  Fingerprint,
  KeyRound,
  Lock,
  MoreHorizontal,
  Plus,
  ShieldAlert,
  ShieldCheck,
  Sliders,
  X,
} from 'lucide-react';
import type {
  VaultHealthReport,
  VaultHelloStatus,
  VaultProtectionMode,
} from '@shared/security-types';
import { useI18n } from '../../../i18n';
import { AUTO_LOCK_OPTIONS, type VaultView } from './vaultTypes';
import { CreditCard, MapPin, Search, Shield } from 'lucide-react';

export interface VaultHeaderProps {
  /** Optional legacy fields retained for backwards-compatible standalone usage */
  view?: VaultView;
  cardsCount?: number;
  addressesCount?: number;
  health?: VaultHealthReport | null;
  scoreColor?: string;
  search?: string;
  onSelectView?: (view: VaultView) => void;
  onChangeSearch?: (value: string) => void;
  entriesCount: number;
  protectionMode?: VaultProtectionMode;
  hasMasterPassword?: boolean;
  actionError: string;
  autoLockMinutes: number;
  helloStatus: VaultHelloStatus | null;
  helloBusy: boolean;
  onAdd: () => void;
  onLock: () => void;
  onToggleGenerator: () => void;
  onOpenChangeMaster: () => void;
  onOpenImportExport?: () => void;
  onOpenSecurity?: () => void;
  onToggleHello: () => void;
  onChangeAutoLock: (minutes: number) => void;
  onDismissActionError: () => void;
}

export const VaultHeader: React.FC<VaultHeaderProps> = ({
  view,
  cardsCount = 0,
  addressesCount = 0,
  health = null,
  scoreColor = '',
  search = '',
  onSelectView,
  onChangeSearch,
  entriesCount,
  protectionMode,
  hasMasterPassword = true,
  actionError,
  autoLockMinutes,
  helloStatus,
  helloBusy,
  onAdd,
  onLock,
  onToggleGenerator,
  onOpenChangeMaster,
  onOpenImportExport,
  onOpenSecurity,
  onToggleHello,
  onChangeAutoLock,
  onDismissActionError,
}) => {
  const { t } = useI18n();
  const [vaultMenuOpen, setVaultMenuOpen] = useState(false);
  const vaultMenuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!vaultMenuOpen) return;
    const onPointerDown = (e: MouseEvent) => {
      if (vaultMenuRef.current && !vaultMenuRef.current.contains(e.target as Node)) {
        setVaultMenuOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setVaultMenuOpen(false);
    };
    document.addEventListener('mousedown', onPointerDown);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('mousedown', onPointerDown);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [vaultMenuOpen]);

  const rawSettingsLabel = t('vault.settingsMenu');
  const vaultSettingsLabel =
    rawSettingsLabel === 'vault.settingsMenu' ? 'Vault Settings' : rawSettingsLabel;

  const modeBadgeLabel =
    protectionMode === 'device-seamless'
      ? t('vault.modeSeamlessBadge')
      : protectionMode === 'device-hello'
        ? t('vault.modeHelloBadge')
        : protectionMode === 'master-password'
          ? t('vault.modeMasterBadge')
          : null;

  return (
    <>
      {/* Top Action Header (3 actions: + Add, Lock, ··· Vault Settings menu) */}
      <div className="flex flex-wrap items-center justify-between gap-3 shrink-0">
        <div className="space-y-0.5 min-w-0">
          <h1 className="text-[20px] font-semibold tracking-[-0.02em] flex items-center gap-2.5">
            <div className="w-9 h-9 rounded-r-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center shrink-0">
              <ShieldCheck className="w-[18px] h-[18px]" />
            </div>
            <span className="truncate">{t('vault.title')}</span>
          </h1>
          <div className="text-[11.5px] font-mono text-chrome-muted tabular-nums ps-0.5 flex items-center gap-2 flex-wrap">
            <span>
              AES-256-GCM · {entriesCount} {t('vault.entriesUnit')}
            </span>
            {modeBadgeLabel && (
              <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-surface-low)] text-[var(--aether-tonal-teal)] text-[11px] font-semibold">
                {modeBadgeLabel}
              </span>
            )}
          </div>
        </div>

        <div className="flex items-center gap-2 shrink-0">
          <button
            type="button"
            onClick={onAdd}
            className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-[12px] font-semibold transition-opacity"
          >
            <Plus className="w-3.5 h-3.5" />
            <span>{t('common.add')}</span>
          </button>

          <button
            type="button"
            onClick={() => {
              setVaultMenuOpen(false);
              onLock();
            }}
            className="inline-flex items-center gap-1.5 px-3 py-2 rounded-r-lg bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-chrome text-[12px] font-medium shadow-[var(--aether-shadow-rest)] transition-colors"
          >
            <Lock className="w-3.5 h-3.5" />
            <span>{t('vault.lock')}</span>
          </button>

          <div ref={vaultMenuRef} className="relative">
            <button
              type="button"
              aria-label={vaultSettingsLabel}
              aria-haspopup="menu"
              aria-expanded={vaultMenuOpen}
              title={vaultSettingsLabel}
              onClick={() => setVaultMenuOpen((v) => !v)}
              className={`inline-flex items-center justify-center px-2.5 py-2 rounded-r-lg text-[12px] font-medium shadow-[var(--aether-shadow-rest)] transition-colors ${
                vaultMenuOpen
                  ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                  : 'bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-chrome'
              }`}
            >
              <MoreHorizontal className="w-4 h-4" />
            </button>

            {vaultMenuOpen && (
              <div
                role="menu"
                aria-label={vaultSettingsLabel}
                className="surface-popover aether-pop-in absolute end-0 top-11 z-40 w-64 rounded-r-xl bg-[var(--aether-tonal-surface-low)] border border-[var(--aether-border)] shadow-[var(--aether-shadow-flyout)] divide-y divide-[var(--aether-border)] text-[12px] overflow-hidden"
              >
                <div className="p-1.5 space-y-0.5">
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => {
                      setVaultMenuOpen(false);
                      onToggleGenerator();
                    }}
                    className="aether-menu-item rounded-r-md"
                  >
                    <Sliders className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
                    <span className="flex-1 truncate">{t('vault.generate')}</span>
                  </button>

                  {onOpenImportExport && (
                    <button
                      type="button"
                      role="menuitem"
                      onClick={() => {
                        setVaultMenuOpen(false);
                        onOpenImportExport();
                      }}
                      className="aether-menu-item rounded-r-md"
                    >
                      <ArrowDownToLine className="w-4 h-4 text-[var(--aether-tonal-indigo)] shrink-0" />
                      <span className="flex-1 truncate">{t('vault.importExportBtn')}</span>
                    </button>
                  )}

                  {onOpenSecurity && (
                    <button
                      type="button"
                      role="menuitem"
                      onClick={() => {
                        setVaultMenuOpen(false);
                        onOpenSecurity();
                      }}
                      className="aether-menu-item rounded-r-md"
                    >
                      <ShieldCheck className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
                      <span className="flex-1 truncate">{t('vault.navSecurity')}</span>
                    </button>
                  )}

                  {hasMasterPassword && (
                    <button
                      type="button"
                      role="menuitem"
                      onClick={() => {
                        setVaultMenuOpen(false);
                        onOpenChangeMaster();
                      }}
                      className="aether-menu-item rounded-r-md"
                    >
                      <KeyRound className="w-4 h-4 text-chrome-muted shrink-0" />
                      <span className="flex-1 truncate">{t('vault.changeMaster')}</span>
                    </button>
                  )}

                  {helloStatus && (
                    <button
                      type="button"
                      role="menuitem"
                      disabled={!helloStatus.available || helloBusy}
                      title={
                        helloStatus.available
                          ? helloStatus.enabled
                            ? t('vault.helloDisable')
                            : t('vault.helloEnable')
                          : t('vault.helloUnavailableTooltip')
                      }
                      onClick={() => {
                        setVaultMenuOpen(false);
                        onToggleHello();
                      }}
                      className="aether-menu-item rounded-r-md"
                    >
                      <Fingerprint
                        className={`w-4 h-4 shrink-0 ${
                          helloStatus.available && helloStatus.enabled
                            ? 'text-[var(--aether-tonal-teal)]'
                            : 'text-chrome-muted'
                        }`}
                      />
                      <span className="flex-1 truncate">
                        {helloStatus.enabled ? t('vault.helloDisable') : t('vault.helloEnable')}
                      </span>
                    </button>
                  )}
                </div>

                <div className="px-3.5 py-2.5 flex items-center justify-between gap-2">
                  <label
                    htmlFor="vault-auto-lock-select"
                    title={t('vault.autoLockBackendNote')}
                    className="text-[11.5px] font-medium text-chrome-secondary truncate"
                  >
                    {t('vault.autoLock')}
                  </label>
                  <select
                    id="vault-auto-lock-select"
                    aria-label={t('vault.autoLock')}
                    value={autoLockMinutes}
                    onChange={(e) => onChangeAutoLock(Number(e.target.value))}
                    className="px-2 py-1 rounded-[8px] bg-tonal-tile border border-[var(--aether-border)] text-[11.5px] text-chrome shadow-[var(--aether-shadow-rest)]"
                  >
                    {AUTO_LOCK_OPTIONS.map((m) => (
                      <option key={m} value={m}>
                        {m === 0 ? t('common.never') : `${m} ${t('common.min')}`}
                      </option>
                    ))}
                  </select>
                </div>
              </div>
            )}
          </div>
        </div>
      </div>

      {/* Error banner */}
      {actionError && (
        <div className="flex items-center justify-between gap-2 px-3.5 py-2 rounded-r-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[12px] shrink-0">
          <div className="flex items-center gap-2">
            <ShieldAlert className="w-4 h-4 shrink-0 text-[var(--aether-danger-fg)]" />
            <span>{actionError}</span>
          </div>
          <button
            type="button"
            aria-label={t('common.close')}
            onClick={onDismissActionError}
            className="p-0.5 rounded hover:bg-[var(--aether-danger-bg)]"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      )}
      {/* Legacy standalone view switcher (only rendered when caller supplies onSelectView) */}
      {onSelectView && (
        <div className="flex flex-wrap items-center justify-between gap-2.5 shrink-0">
          <div className="inline-flex flex-wrap items-center gap-1 p-1 rounded-r-lg bg-[var(--aether-tonal-surface-low)]">
            <button
              type="button"
              aria-pressed={view === 'entries'}
              onClick={() => onSelectView('entries')}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-r-md text-[12px] transition-colors ${
                view === 'entries'
                  ? 'bg-tonal-tile text-[var(--aether-tonal-indigo)] font-semibold shadow-[var(--aether-shadow-rest)]'
                  : 'text-chrome-muted hover:text-chrome font-medium'
              }`}
            >
              <KeyRound className="w-3.5 h-3.5" />
              {t('vault.tabLogins')}
              <span className="font-mono tabular-nums opacity-75">({entriesCount})</span>
            </button>
            <button
              type="button"
              aria-pressed={view === 'cards'}
              onClick={() => onSelectView('cards')}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-r-md text-[12px] transition-colors ${
                view === 'cards'
                  ? 'bg-tonal-tile text-[var(--aether-tonal-indigo)] font-semibold shadow-[var(--aether-shadow-rest)]'
                  : 'text-chrome-muted hover:text-chrome font-medium'
              }`}
            >
              <CreditCard className="w-3.5 h-3.5" />
              {t('vault.tabCards')}
              <span className="font-mono tabular-nums opacity-75">({cardsCount})</span>
            </button>
            <button
              type="button"
              aria-pressed={view === 'addresses'}
              onClick={() => onSelectView('addresses')}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-r-md text-[12px] transition-colors ${
                view === 'addresses'
                  ? 'bg-tonal-tile text-[var(--aether-tonal-indigo)] font-semibold shadow-[var(--aether-shadow-rest)]'
                  : 'text-chrome-muted hover:text-chrome font-medium'
              }`}
            >
              <MapPin className="w-3.5 h-3.5" />
              {t('vault.tabAddresses')}
              <span className="font-mono tabular-nums opacity-75">({addressesCount})</span>
            </button>
            <button
              type="button"
              aria-pressed={view === 'health'}
              onClick={() => onSelectView('health')}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-r-md text-[12px] transition-colors ${
                view === 'health'
                  ? 'bg-tonal-tile text-[var(--aether-tonal-indigo)] font-semibold shadow-[var(--aether-shadow-rest)]'
                  : 'text-chrome-muted hover:text-chrome font-medium'
              }`}
            >
              <Shield className="w-3.5 h-3.5" />
              {t('vault.healthTitle')}
              {health && entriesCount > 0 && (
                <span className={`font-mono font-bold tabular-nums ${scoreColor}`}>
                  {health.score}%
                </span>
              )}
            </button>
          </div>
          {onChangeSearch && (view === 'entries' || view === 'cards' || view === 'addresses') && (
            <div className="flex items-center gap-2 h-9 px-3 rounded-r-lg bg-[var(--aether-tonal-surface-low)] border border-transparent focus-within:border-[var(--aether-tonal-indigo)] flex-1 min-w-[200px] max-w-sm">
              <Search className="w-4 h-4 text-chrome-muted shrink-0" />
              <input
                aria-label={t('vault.searchPlaceholder')}
                value={search}
                onChange={(e) => onChangeSearch(e.target.value)}
                placeholder={t('vault.searchPlaceholder')}
                className="flex-1 min-w-0 bg-transparent text-[12.5px] outline-none placeholder:text-chrome-muted"
              />
            </div>
          )}
        </div>
      )}
    </>
  );
};
