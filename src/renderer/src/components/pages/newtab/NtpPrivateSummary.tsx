import React from 'react';
import { Bot, Building2, Cookie, Eye, FileText, Globe, GlobeLock, History, ShieldCheck, Wifi } from 'lucide-react';

export const NtpPrivateSummary: React.FC<{
  onOpenTunnel: () => void;
  t: (key: string) => string;
}> = ({ onOpenTunnel, t }) => (
  <div className="max-w-2xl mx-auto space-y-4">
    <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
      <section className="rounded-r-lg border border-chrome bg-chrome-surface p-4 space-y-2.5">
        <div className="flex items-center gap-2 text-[13px] font-semibold text-chrome">
          <ShieldCheck className="w-4 h-4 text-[var(--aether-private-fg)] shrink-0" />
          <span>{t('private.wontSaveTitle')}</span>
        </div>
        <ul className="space-y-2 text-[12px] text-chrome-secondary">
          <li className="flex items-start gap-2.5">
            <History className="w-3.5 h-3.5 text-[var(--aether-private-fg)] shrink-0 mt-0.5" />
            <span>{t('private.wontSaveHistory')}</span>
          </li>
          <li className="flex items-start gap-2.5">
            <Cookie className="w-3.5 h-3.5 text-[var(--aether-private-fg)] shrink-0 mt-0.5" />
            <span>{t('private.wontSaveCookies')}</span>
          </li>
          <li className="flex items-start gap-2.5">
            <FileText className="w-3.5 h-3.5 text-[var(--aether-private-fg)] shrink-0 mt-0.5" />
            <span>{t('private.wontSaveForms')}</span>
          </li>
          <li className="flex items-start gap-2.5">
            <Bot className="w-3.5 h-3.5 text-[var(--aether-private-fg)] shrink-0 mt-0.5" />
            <span>{t('private.wontSaveAi')}</span>
          </li>
        </ul>
      </section>

      <section className="rounded-r-lg border border-chrome bg-chrome-surface p-4 space-y-2.5">
        <div className="flex items-center gap-2 text-[13px] font-semibold text-chrome">
          <Eye className="w-4 h-4 text-[var(--aether-warning-fg)] shrink-0" />
          <span>{t('private.stillVisibleTitle')}</span>
        </div>
        <ul className="space-y-2 text-[12px] text-chrome-secondary">
          <li className="flex items-start gap-2.5">
            <Globe className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0 mt-0.5" />
            <span>{t('private.visibleSites')}</span>
          </li>
          <li className="flex items-start gap-2.5">
            <Building2 className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0 mt-0.5" />
            <span>{t('private.visibleNetwork')}</span>
          </li>
          <li className="flex items-start gap-2.5">
            <Wifi className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0 mt-0.5" />
            <span>{t('private.visibleIsp')}</span>
          </li>
        </ul>
      </section>
    </div>

    <div className="flex flex-col sm:flex-row items-center justify-between gap-3 px-4 py-3 rounded-r-lg border border-chrome bg-chrome-surface">
      <p className="text-[12px] text-chrome-secondary leading-snug">{t('private.torHint')}</p>
      <button
        type="button"
        onClick={onOpenTunnel}
        className="inline-flex items-center gap-1.5 h-8 px-3.5 rounded-r-md bg-[var(--aether-private-bg)] hover:bg-[var(--aether-private-bg-hover)] border border-[var(--aether-private-border)] text-[var(--aether-private-fg)] text-[12px] font-semibold transition-colors shrink-0"
      >
        <GlobeLock className="w-3.5 h-3.5" />
        <span>{t('private.openTunnel')}</span>
      </button>
    </div>
  </div>
);
