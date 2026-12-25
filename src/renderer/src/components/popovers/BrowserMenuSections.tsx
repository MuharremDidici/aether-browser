import React from 'react';
import {
  BookMarked,
  ChevronDown,
  ChevronRight,
  Copy,
  ExternalLink,
  FileDown,
  Globe,
  Headphones,
  PictureInPicture2,
  QrCode,
  Timer,
  Trash2,
} from 'lucide-react';
import type { PwaManifestSummary } from '@shared/types';
import { tl } from '../../i18n';

interface LanguageOption {
  code: string;
  nativeName: string;
  flag: string;
}

export const MenuSection: React.FC<{ label: string; children: React.ReactNode }> = ({
  label,
  children,
}) => (
  <div role="group" aria-label={label} className="space-y-0.5">
    <div className="aether-section-label px-2.5 pt-1 pb-0.5">{label}</div>
    {children}
  </div>
);

export const MenuBtn: React.FC<{
  icon: React.ReactNode;
  label: string;
  badge?: string;
  shortcut?: string;
  disabled?: boolean;
  onClick: () => void;
}> = ({ icon, label, badge, shortcut, disabled, onClick }) => (
  <button
    type="button"
    role="menuitem"
    disabled={disabled}
    onClick={onClick}
    className="aether-menu-item"
  >
    <span className="text-chrome-muted shrink-0">{icon}</span>
    <span className="flex-1 truncate text-caption">{label}</span>
    {badge && (
      <span className="px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono text-micro font-semibold shrink-0 max-w-[96px] truncate">
        {badge}
      </span>
    )}
    {shortcut && <kbd className="aether-kbd shrink-0">{shortcut}</kbd>}
  </button>
);

interface BrowserMenuMoreToolsProps {
  open: boolean;
  onToggle: () => void;
  isWebPage: boolean;
  hasActiveTab: boolean;
  copyCleanShortcut?: string;
  lang: string;
  languages: readonly LanguageOption[];
  onSetLang: (code: string) => void;
  onOpenMedia: () => void;
  onOpenTimer: () => void;
  onCopyCleanUrl: () => void;
  onOpenQr: () => void;
  onSaveReadingList: () => void;
  onTogglePip: () => void;
  onPrintToPdf: () => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const BrowserMenuMoreTools: React.FC<BrowserMenuMoreToolsProps> = ({
  open,
  onToggle,
  isWebPage,
  hasActiveTab,
  copyCleanShortcut,
  lang,
  languages,
  onSetLang,
  onOpenMedia,
  onOpenTimer,
  onCopyCleanUrl,
  onOpenQr,
  onSaveReadingList,
  onTogglePip,
  onPrintToPdf,
  t,
}) => (
  <div className="rounded-ae-lg bg-tonal-tile shadow-ae-rest overflow-hidden">
    <button
      type="button"
      onClick={onToggle}
      aria-expanded={open}
      className="w-full flex items-center justify-between px-3.5 py-2.5 text-micro font-semibold text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors"
    >
      <span>{t('menu.moreTools')}</span>
      {open ? (
        <ChevronDown className="w-3.5 h-3.5 text-chrome-muted" />
      ) : (
        <ChevronRight className="w-3.5 h-3.5 text-chrome-muted rtl:rotate-180" />
      )}
    </button>

    {open && (
      <div className="p-1.5 border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)] space-y-0.5 bg-[color-mix(in_srgb,var(--aether-tonal-surface)_40%,transparent)]">
        <MenuBtn
          icon={<Headphones className="w-4 h-4 text-[var(--aether-success-fg)]" />}
          label={t('media.title')}
          onClick={onOpenMedia}
        />
        <MenuBtn
          icon={<Timer className="w-4 h-4 text-[var(--aether-warning-fg)]" />}
          label={t('timer.title')}
          onClick={onOpenTimer}
        />
        <MenuBtn
          icon={<Copy className="w-4 h-4" />}
          label={t('qr.copyClean')}
          shortcut={copyCleanShortcut}
          disabled={!isWebPage || !hasActiveTab}
          onClick={onCopyCleanUrl}
        />
        <MenuBtn
          icon={<QrCode className="w-4 h-4" />}
          label={t('qr.title')}
          disabled={!isWebPage || !hasActiveTab}
          onClick={onOpenQr}
        />
        <MenuBtn
          icon={<BookMarked className="w-4 h-4" />}
          label={t('toolbar.saveReadingList')}
          disabled={!isWebPage || !hasActiveTab}
          onClick={onSaveReadingList}
        />
        <MenuBtn
          icon={<PictureInPicture2 className="w-4 h-4" />}
          label={t('menu.pip')}
          disabled={!isWebPage || !hasActiveTab}
          onClick={onTogglePip}
        />
        <MenuBtn
          icon={<FileDown className="w-4 h-4" />}
          label={t('menu.savePdf')}
          disabled={!isWebPage || !hasActiveTab}
          onClick={onPrintToPdf}
        />

        <div className="px-2.5 pt-2 pb-1 space-y-1.5 border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)] mt-1">
          <div className="flex items-center gap-1.5 text-micro text-chrome-muted">
            <Globe className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
            <span>{t('common.language')}</span>
          </div>
          <div className="grid grid-cols-4 gap-1">
            {languages.map((l) => (
              <button
                key={l.code}
                type="button"
                aria-label={l.nativeName}
                aria-pressed={lang === l.code}
                onClick={() => onSetLang(l.code)}
                className={`py-1 rounded-ae-md text-micro font-semibold transition-colors ${
                  lang === l.code
                    ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shadow-ae-rest'
                    : 'bg-tonal-tile text-chrome-muted hover:text-chrome shadow-ae-rest'
                }`}
                title={l.nativeName}
              >
                {l.flag}
              </button>
            ))}
          </div>
        </div>
      </div>
    )}
  </div>
);

interface BrowserMenuPwaSectionProps {
  installedPwas: PwaManifestSummary[];
  canRemove: boolean;
  confirmRemovePwaId: string | null;
  onLaunch: (appId: string) => void;
  onRequestRemove: (appId: string | null) => void;
  onConfirmRemove: (appId: string, name: string) => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const BrowserMenuPwaSection: React.FC<BrowserMenuPwaSectionProps> = ({
  installedPwas,
  canRemove,
  confirmRemovePwaId,
  onLaunch,
  onRequestRemove,
  onConfirmRemove,
  t,
}) => (
  <div className="p-1.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
    <MenuSection label={tl(t, 'pwa.installedAppsTitle', 'Installed Apps')}>
      {installedPwas.map((app) => (
        <div key={app.appId} className="flex items-center gap-1">
          <div className="flex-1 min-w-0">
            <MenuBtn
              icon={<ExternalLink className="w-4 h-4 text-[var(--aether-tonal-teal)]" />}
              label={app.name}
              badge={t('pwa.installedBadge')}
              onClick={() => onLaunch(app.appId)}
            />
          </div>
          {canRemove &&
            (confirmRemovePwaId === app.appId ? (
              <div className="inline-flex items-center gap-1 shrink-0 pe-1">
                <button
                  type="button"
                  aria-label={`${tl(t, 'pwa.removeApp', 'Remove app')}: ${app.name}`}
                  onClick={() => onConfirmRemove(app.appId, app.name)}
                  className="px-2 py-1 rounded-ae-md bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-micro font-semibold"
                >
                  {t('common.delete')}
                </button>
                <button
                  type="button"
                  aria-label={t('common.cancel')}
                  onClick={() => onRequestRemove(null)}
                  className="px-1.5 py-1 rounded-ae-md bg-[var(--aether-tonal-surface)] text-micro text-chrome-muted hover:text-chrome"
                >
                  {t('common.cancel')}
                </button>
              </div>
            ) : (
              <button
                type="button"
                aria-label={`${tl(t, 'pwa.removeApp', 'Remove app')}: ${app.name}`}
                title={tl(t, 'pwa.removeApp', 'Remove app')}
                onClick={() => onRequestRemove(app.appId)}
                className="p-1.5 rounded-ae-md text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)] shrink-0"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            ))}
        </div>
      ))}
    </MenuSection>
  </div>
);
