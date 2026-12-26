import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  ArrowDownToLine,
  CreditCard,
  Fingerprint,
  KeyRound,
  Lock,
  MapPin,
  MoreHorizontal,
  Plus,
  Search,
  Shield,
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
import { AnchoredPopover } from '../../AnchoredPopover';
import { PageHeader } from '../../ui/PageHeader';
import { AUTO_LOCK_OPTIONS, type VaultView } from './vaultTypes';

interface VaultHeaderProps {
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
  const vaultMenuBtnRef = useRef<HTMLButtonElement>(null);
  const vaultMenuRef = useRef<HTMLDivElement>(null);
  const firstMenuItemRef = useRef<HTMLButtonElement>(null);
  const restoreFocusOnCloseRef = useRef(false);

  useEffect(() => {
    if (!vaultMenuOpen) {
      if (restoreFocusOnCloseRef.current) {
        restoreFocusOnCloseRef.current = false;
        vaultMenuBtnRef.current?.focus();
      }
      return;
    }
    restoreFocusOnCloseRef.current = false;
    const rafId = window.requestAnimationFrame(() => {
      const firstItem =
        firstMenuItemRef.current && !firstMenuItemRef.current.disabled
          ? firstMenuItemRef.current
          : vaultMenuRef.current?.querySelector<HTMLButtonElement>(
              '[role="menuitem"]:not(:disabled)'
            );
      firstItem?.focus();
    });
    return () => window.cancelAnimationFrame(rafId);
  }, [vaultMenuOpen]);

  const handleCloseVaultMenu = useCallback(() => {
    // Defer focus return until after AnchoredPopover's cleanup lifts background `inert`.
    restoreFocusOnCloseRef.current = true;
    setVaultMenuOpen(false);
  }, []);

  const handleVaultMenuKeyDown = useCallback(
    (e: React.KeyboardEvent<HTMLDivElement>) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        handleCloseVaultMenu();
        return;
      }
      const items = Array.from(
        e.currentTarget.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not(:disabled)')
      );
      if (items.length === 0) return;
      const currentIndex = items.indexOf(document.activeElement as HTMLButtonElement);
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        items[currentIndex >= 0 ? (currentIndex + 1) % items.length : 0]?.focus();
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        items[
          currentIndex >= 0 ? (currentIndex - 1 + items.length) % items.length : items.length - 1
        ]?.focus();
      } else if (e.key === 'Home') {
        e.preventDefault();
        items[0]?.focus();
      } else if (e.key === 'End') {
        e.preventDefault();
        items[items.length - 1]?.focus();
      }
    },
    [handleCloseVaultMenu]
  );

  const vaultSettingsLabel = t('vault.settingsMenu');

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
      <PageHeader
        icon={<ShieldCheck className="w-[18px] h-[18px]" />}
        title={t('vault.title')}
        badge={
          modeBadgeLabel ? (
            <span className="px-2 py-0.5 rounded-full bg-tonal-surface-low text-tonal-teal text-micro font-medium font-mono">
              {modeBadgeLabel}
            </span>
          ) : undefined
        }
        subtitle={
          <span className="font-mono tabular-nums text-micro text-chrome-muted">
            AES-256-GCM · {entriesCount} {t('vault.entriesUnit')}
          </span>
        }
        actions={
          <>
            <button
              type="button"
              onClick={onAdd}
              className="aether-btn-primary px-3.5 py-2"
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
              className="aether-btn-secondary px-3 py-2"
            >
              <Lock className="w-3.5 h-3.5" />
              <span>{t('vault.lock')}</span>
            </button>

            <button
              ref={vaultMenuBtnRef}
              type="button"
              aria-label={vaultSettingsLabel}
              aria-haspopup="menu"
              aria-expanded={vaultMenuOpen}
              title={vaultSettingsLabel}
              onClick={() => setVaultMenuOpen((v) => !v)}
              className={`inline-flex items-center justify-center px-2.5 py-2 rounded-ae-lg text-caption font-medium transition-colors ${
                vaultMenuOpen
                  ? 'bg-tonal-indigo text-tonal-on-indigo'
                  : 'bg-tonal-surface-low hover:bg-tonal-surface text-chrome shadow-ae-rest'
              }`}
            >
              <MoreHorizontal className="w-4 h-4" />
            </button>

            <AnchoredPopover
              isOpen={vaultMenuOpen}
              onClose={handleCloseVaultMenu}
              ariaLabel={vaultSettingsLabel}
              anchorRef={vaultMenuBtnRef}
              initialFocusRef={firstMenuItemRef}
              align="end"
              size="sm"
              bodyClassName="overflow-y-auto flex-1 min-h-0"
            >
              <div
                ref={vaultMenuRef}
                role="menu"
                aria-label={vaultSettingsLabel}
                onKeyDown={handleVaultMenuKeyDown}
                className="divide-y divide-chrome text-caption"
              >
                <div className="p-1.5 space-y-0.5">
                  <button
                    ref={firstMenuItemRef}
                    type="button"
                    role="menuitem"
                    onClick={() => {
                      setVaultMenuOpen(false);
                      onToggleGenerator();
                    }}
                    className="aether-menu-item rounded-ae-md"
                  >
                    <Sliders className="w-4 h-4 text-tonal-teal shrink-0" />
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
                      className="aether-menu-item rounded-ae-md"
                    >
                      <ArrowDownToLine className="w-4 h-4 text-tonal-indigo shrink-0" />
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
                      className="aether-menu-item rounded-ae-md"
                    >
                      <ShieldCheck className="w-4 h-4 text-tonal-teal shrink-0" />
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
                      className="aether-menu-item rounded-ae-md"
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
                      className="aether-menu-item rounded-ae-md"
                    >
                      <Fingerprint
                        className={`w-4 h-4 shrink-0 ${
                          helloStatus.available && helloStatus.enabled
                            ? 'text-tonal-teal'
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
                    className="text-caption font-medium text-chrome-secondary truncate"
                  >
                    {t('vault.autoLock')}
                  </label>
                  <select
                    id="vault-auto-lock-select"
                    aria-label={t('vault.autoLock')}
                    value={autoLockMinutes}
                    onChange={(e) => onChangeAutoLock(Number(e.target.value))}
                    className="px-2 py-1 rounded-ae-md bg-tonal-tile border border-chrome text-caption text-chrome shadow-ae-rest"
                  >
                    {AUTO_LOCK_OPTIONS.map((m) => (
                      <option key={m} value={m}>
                        {m === 0 ? t('common.never') : `${m} ${t('common.min')}`}
                      </option>
                    ))}
                  </select>
                </div>
              </div>
            </AnchoredPopover>
          </>
        }
      />

      {/* Error banner */}
      {actionError && (
        <div className="flex items-center justify-between gap-2 px-3.5 py-2 rounded-ae-lg bg-status-danger-bg border border-status-danger-border text-status-danger-fg text-caption shrink-0">
          <div className="flex items-center gap-2">
            <ShieldAlert className="w-4 h-4 shrink-0 text-status-danger-fg" />
            <span>{actionError}</span>
          </div>
          <button
            type="button"
            aria-label={t('common.close')}
            onClick={onDismissActionError}
            className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-status-danger-bg shrink-0"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      )}
      {/* Legacy standalone view switcher (only rendered when caller supplies onSelectView) */}
      {onSelectView && (
        <div className="flex flex-wrap items-center justify-between gap-2.5 shrink-0">
          <div className="inline-flex flex-wrap items-center gap-1 p-1 rounded-ae-lg bg-tonal-surface-low">
            <button
              type="button"
              aria-pressed={view === 'entries'}
              onClick={() => onSelectView('entries')}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-md text-caption transition-colors ${
                view === 'entries'
                  ? 'bg-tonal-tile text-tonal-indigo font-semibold shadow-ae-rest'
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
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-md text-caption transition-colors ${
                view === 'cards'
                  ? 'bg-tonal-tile text-tonal-indigo font-semibold shadow-ae-rest'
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
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-md text-caption transition-colors ${
                view === 'addresses'
                  ? 'bg-tonal-tile text-tonal-indigo font-semibold shadow-ae-rest'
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
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-md text-caption transition-colors ${
                view === 'health'
                  ? 'bg-tonal-tile text-tonal-indigo font-semibold shadow-ae-rest'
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
            <div className="flex items-center gap-2 h-9 px-3 rounded-ae-lg bg-tonal-surface-low border border-transparent focus-within:border-accent flex-1 min-w-[200px] max-w-sm">
              <Search className="w-4 h-4 text-chrome-muted shrink-0" />
              <input
                aria-label={t('vault.searchPlaceholder')}
                value={search}
                onChange={(e) => onChangeSearch(e.target.value)}
                placeholder={t('vault.searchPlaceholder')}
                className="flex-1 min-w-0 bg-transparent text-caption focus-visible:outline-none placeholder:text-chrome-muted"
              />
            </div>
          )}
        </div>
      )}
    </>
  );
};
