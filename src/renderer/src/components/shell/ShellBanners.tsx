import React, { useEffect } from 'react';
import { AlertTriangle, RotateCcw, X } from 'lucide-react';
import { useApi, useTabsCore, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';

export interface ShellBannersProps {
  edgeToEdge: boolean;
  unresponsiveTabIds: string[];
  onDismissHungTab: (tabId: string) => void;
}

export const ShellBanners: React.FC<ShellBannersProps> = React.memo(
  ({ edgeToEdge, unresponsiveTabIds, onDismissHungTab }) => {
    const api = useApi();
    const { activeTab, uncleanShutdown, bootstrapError, retryBootstrap, dismissCrashBanner } =
      useTabsCore();
    const { showToast } = useToast();
    const { t } = useI18n();

    const showHungTabBanner = Boolean(
      !edgeToEdge && activeTab && unresponsiveTabIds.includes(activeTab.id)
    );
    const showCrashBanner = Boolean(!edgeToEdge && uncleanShutdown);
    const showBootstrapBanner = Boolean(bootstrapError);

    useEffect(() => {
      if (typeof window !== 'undefined') {
        window.dispatchEvent(new CustomEvent('aether:sync-insets'));
      }
    }, [showBootstrapBanner, showHungTabBanner, showCrashBanner]);

    const handleRestoreCrash = async () => {
      try {
        const res = await api.sessions.restoreCrash();
        showToast(t('crash.restoredToast', { count: res.restoredCount ?? 0 }), 'success');
      } catch {
        showToast(t('crash.title'), 'error');
      } finally {
        dismissCrashBanner();
      }
    };

    const handleKillHungTab = async (tabId: string) => {
      onDismissHungTab(tabId);
      try {
        await api.performance.killTab(tabId);
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    };

    return (
      <>
        {bootstrapError && (
          <div
            role="alert"
            className="flex items-center justify-between gap-3 px-3 py-1.5 text-[var(--aether-danger-fg)] bg-[var(--aether-danger-bg)] border-t border-[var(--aether-danger-border)] text-[12px] shrink-0"
          >
            <div className="flex items-center gap-2 min-w-0">
              <AlertTriangle className="w-4 h-4 text-[var(--aether-danger-fg)] shrink-0" />
              <span className="font-semibold text-[var(--aether-danger-fg)] truncate">
                {t('bootstrap.errorTitle')}
              </span>
              <span className="hidden md:inline text-chrome-muted truncate">{bootstrapError}</span>
            </div>
            <div className="flex items-center gap-1.5 shrink-0">
              <button
                type="button"
                onClick={() => retryBootstrap?.()}
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11px] font-semibold hover:opacity-95 transition-opacity"
              >
                <RotateCcw className="w-3 h-3" />
                {t('bootstrap.retry')}
              </button>
            </div>
          </div>
        )}

        {showHungTabBanner && activeTab && (
          <div
            role="alert"
            className="flex items-center justify-between gap-3 px-3 py-1.5 text-[var(--aether-warning-fg)] bg-[var(--aether-warning-bg)] border-t border-[var(--aether-warning-border)] text-[12px] shrink-0"
          >
            <div className="flex items-center gap-2 min-w-0">
              <AlertTriangle className="w-4 h-4 text-[var(--aether-warning-fg)] shrink-0" />
              <span className="font-semibold text-[var(--aether-warning-fg)] truncate">
                {t('tabs.unresponsiveTitle')}
              </span>
              <span className="hidden md:inline text-chrome-muted truncate">
                {t('tabs.unresponsiveDesc', { title: activeTab.title || activeTab.url })}
              </span>
            </div>
            <div className="flex items-center gap-1.5 shrink-0">
              <button
                type="button"
                onClick={() => onDismissHungTab(activeTab.id)}
                className="px-2.5 py-1 rounded-lg bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-chrome text-[11px] font-medium hover:bg-[var(--aether-tonal-surface-high)] transition-colors"
              >
                {t('tabs.unresponsiveWait')}
              </button>
              <button
                type="button"
                onClick={() => void handleKillHungTab(activeTab.id)}
                className="aether-btn-danger px-2.5 py-1 rounded-lg text-[11px]"
              >
                {t('tabs.unresponsiveKill')}
              </button>
            </div>
          </div>
        )}

        {showCrashBanner && (
          <div
            role="alert"
            className="flex items-center justify-between gap-3 px-3 py-1.5 text-[var(--aether-warning-fg)] bg-[var(--aether-warning-bg)] border-t border-[var(--aether-warning-border)] text-[12px] shrink-0"
          >
            <div className="flex items-center gap-2 min-w-0">
              <AlertTriangle className="w-4 h-4 text-[var(--aether-warning-fg)] shrink-0" />
              <span className="font-semibold text-[var(--aether-warning-fg)] truncate">
                {t('crash.title')}
              </span>
              <span className="hidden md:inline text-chrome-muted truncate">{t('crash.desc')}</span>
            </div>
            <div className="flex items-center gap-1.5 shrink-0">
              <button
                type="button"
                onClick={handleRestoreCrash}
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11px] font-semibold hover:opacity-95 transition-opacity"
              >
                <RotateCcw className="w-3 h-3" />
                {t('crash.restoreBtn')}
              </button>
              <button
                type="button"
                onClick={dismissCrashBanner}
                aria-label={t('crash.dismissBtn')}
                className="p-1 rounded-lg text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] transition-colors"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>
        )}
      </>
    );
  }
);
ShellBanners.displayName = 'ShellBanners';

export default ShellBanners;
