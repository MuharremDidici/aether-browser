import React, { useMemo } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  Columns2,
  Download,
  Leaf,
  MoreHorizontal,
  Music,
  PanelLeft,
  PanelRight,
  PictureInPicture2,
  RotateCw,
  Timer,
  VolumeX,
  X,
} from 'lucide-react';
import { useBrowser } from '../store/useBrowserStore';
import { aetherExtras } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { Omnibox } from './Omnibox';
import { formatCountdown } from './FocusTimerPopover';

export const Toolbar: React.FC = () => {
  const {
    api,
    tabs,
    activeTab,
    activeTabId,
    activeWorkspace,
    splitView,
    settings,
    metrics,
    downloads,
    sidebarPanel,
    toggleSidebarPanel,
    activePopover,
    setActivePopover,
    focusTimer,
    showToast,
  } = useBrowser();

  const { t } = useI18n();
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);

  const bgAudibleTab = useMemo(
    () => tabs.find((tab) => tab.id !== activeTabId && tab.isAudible && !tab.isMuted) ?? null,
    [tabs, activeTabId]
  );

  const activeDownloads = useMemo(
    () => downloads.filter((d) => d.state === 'progressing'),
    [downloads]
  );

  const downloadProgress = useMemo(() => {
    if (activeDownloads.length === 0) return 0;
    let received = 0;
    let total = 0;
    for (const d of activeDownloads) {
      received += d.receivedBytes;
      total += d.totalBytes || 1;
    }
    return Math.min(100, Math.round((received / total) * 100));
  }, [activeDownloads]);

  const ecoDotColors: Record<string, string> = {
    performance: 'bg-indigo-400',
    balanced: 'bg-cyan-400',
    eco: 'bg-emerald-400',
    'ultra-eco': 'bg-amber-400',
  };

  const ecoTooltip = metrics
    ? `${t('eco.title')} (${settings.eco.mode.toUpperCase()}) • ${metrics.totalCpuPercent.toFixed(1)}% CPU • ${Math.round(metrics.totalMemoryMB)} MB RAM`
    : `${t('eco.title')} (${settings.eco.mode.toUpperCase()})`;

  return (
    <div
      className={`relative flex items-center h-[44px] px-2.5 gap-2 bg-chrome-surface border-b shrink-0 select-none ${
        isPrivateMode ? 'border-violet-500/50' : 'border-chrome'
      }`}
    >
      {/* Clean Left Navigation Ghost Cluster */}
      <div className="flex items-center gap-0.5 shrink-0">
        <NavButton
          label={t('toolbar.back')}
          disabled={!activeTab?.canGoBack}
          onClick={() => activeTabId && api.tabs.goBack(activeTabId)}
        >
          <ArrowLeft className="w-4 h-4" />
        </NavButton>
        <NavButton
          label={t('toolbar.forward')}
          disabled={!activeTab?.canGoForward}
          onClick={() => activeTabId && api.tabs.goForward(activeTabId)}
        >
          <ArrowRight className="w-4 h-4" />
        </NavButton>
        <NavButton
          label={activeTab?.isLoading ? t('toolbar.stop') : t('toolbar.reload')}
          onClick={() => {
            if (!activeTabId) return;
            if (activeTab?.isLoading) api.tabs.stop(activeTabId);
            else api.tabs.reload(activeTabId);
          }}
        >
          {activeTab?.isLoading ? (
            <X className="w-4 h-4" />
          ) : (
            <RotateCw className="w-3.5 h-3.5" />
          )}
        </NavButton>
        <NavButton
          label={
            settings.tabLayout === 'vertical'
              ? t('toolbar.horizontalTabs')
              : t('toolbar.verticalTabs')
          }
          active={settings.tabLayout === 'vertical'}
          onClick={() =>
            api.settings.update({
              tabLayout: settings.tabLayout === 'vertical' ? 'horizontal' : 'vertical',
            })
          }
        >
          <PanelLeft className="w-4 h-4" />
        </NavButton>
      </div>

      {/* Sculptural Centered Omnibox */}
      <Omnibox />

      {/* Clean Borderless Right Ghost Cluster */}
      <div className="flex items-center gap-1 shrink-0">
        {/* Arc-Style Background Audio Media Pill */}
        {bgAudibleTab && (
          <div
            title={`${t('media.nowPlaying')}: ${bgAudibleTab.title}`}
            className="hidden lg:flex items-center gap-1.5 h-7 pl-2 pr-1 rounded-full bg-chrome-bg border border-chrome text-[11px] max-w-[170px]"
          >
            <button
              type="button"
              onClick={() => api.tabs.activate(bgAudibleTab.id)}
              className="flex items-center gap-1.5 min-w-0 flex-1 text-left hover:text-accent transition-colors"
            >
              <Music className="w-3 h-3 text-emerald-400 shrink-0" />
              <span className="truncate text-chrome font-medium">
                {bgAudibleTab.title || bgAudibleTab.url}
              </span>
            </button>
            <button
              type="button"
              title={t('tabs.mute')}
              onClick={() => api.tabs.toggleMute(bgAudibleTab.id)}
              className="p-1 rounded-full hover:bg-chrome-hover text-chrome-muted hover:text-rose-400 shrink-0"
            >
              <VolumeX className="w-3 h-3" />
            </button>
          </div>
        )}

        {/* Calm Focus Timer Countdown Pill when Running */}
        {focusTimer.running && (
          <button
            type="button"
            title={t('timer.title')}
            onClick={() =>
              setActivePopover(activePopover === 'focus-timer' ? 'none' : 'focus-timer')
            }
            className="flex items-center gap-1 h-7 px-2 rounded-full bg-accent-soft text-accent text-[11px] font-mono font-semibold tabular-nums"
          >
            <Timer className="w-3 h-3" />
            {formatCountdown(focusTimer.secondsLeft)}
          </button>
        )}

        {/* Show PiP inline ONLY when active tab is playing audio */}
        {activeTab?.isAudible && activeTabId && (
          <NavButton
            label={t('toolbar.pip')}
            onClick={async () => {
              await aetherExtras.pip(activeTabId);
              showToast(t('toolbar.pip'), 'info');
            }}
          >
            <PictureInPicture2 className="w-4 h-4 text-accent" />
          </NavButton>
        )}

        {/* Eco Leaf Ghost Icon with Subtle Profile Dot (live CPU/RAM in tooltip & popover) */}
        <button
          type="button"
          aria-label={t('eco.title')}
          title={ecoTooltip}
          onClick={() =>
            setActivePopover(activePopover === 'eco' ? 'none' : 'eco')
          }
          className={`btn-ghost relative w-8 h-8 ${
            activePopover === 'eco' ? 'bg-accent-soft text-accent' : ''
          }`}
        >
          <Leaf className="w-4 h-4" />
          <span
            className={`absolute bottom-1.5 right-1.5 w-1.5 h-1.5 rounded-full ${
              ecoDotColors[settings.eco.mode] ?? 'bg-emerald-400'
            }`}
          />
        </button>

        {/* Split View */}
        <NavButton
          label={t('toolbar.splitView')}
          active={splitView.enabled}
          onClick={() => {
            if (splitView.enabled) api.splitView.disable();
            else api.splitView.enable();
          }}
        >
          <Columns2 className="w-4 h-4" />
        </NavButton>

        {/* Downloads Button with Progress Ring ONLY while downloading */}
        <button
          type="button"
          aria-label={t('toolbar.downloads')}
          title={t('toolbar.downloads')}
          onClick={() => toggleSidebarPanel('downloads')}
          className={`btn-ghost relative w-8 h-8 ${
            sidebarPanel === 'downloads' ? 'bg-accent-soft text-accent' : ''
          }`}
        >
          {activeDownloads.length > 0 && (
            <svg className="absolute inset-0 w-8 h-8 -rotate-90" viewBox="0 0 32 32">
              <circle
                cx="16"
                cy="16"
                r="13"
                fill="none"
                stroke="currentColor"
                strokeOpacity="0.2"
                strokeWidth="2"
              />
              <circle
                cx="16"
                cy="16"
                r="13"
                fill="none"
                stroke="var(--aether-accent)"
                strokeWidth="2"
                strokeDasharray={81.68}
                strokeDashoffset={81.68 - (81.68 * downloadProgress) / 100}
              />
            </svg>
          )}
          <Download className="w-4 h-4" />
        </button>

        {/* Right Sidebar Toggle */}
        <NavButton
          label={t('toolbar.sidebar')}
          active={sidebarPanel !== 'none'}
          onClick={() => toggleSidebarPanel('bookmarks')}
        >
          <PanelRight className="w-4 h-4" />
        </NavButton>

        {/* Main Browser Menu */}
        <NavButton
          label={t('toolbar.menu')}
          active={activePopover === 'menu'}
          onClick={() =>
            setActivePopover(activePopover === 'menu' ? 'none' : 'menu')
          }
        >
          <MoreHorizontal className="w-4 h-4" />
        </NavButton>
      </div>

      {/* Hairline 2px Accent Loading Bar */}
      {activeTab?.isLoading && (
        <div className="absolute bottom-0 left-0 right-0 h-[2px] bg-transparent overflow-hidden">
          <div className="h-full w-2/5 bg-accent rounded-r-full" />
        </div>
      )}
    </div>
  );
};

const NavButton: React.FC<{
  label: string;
  disabled?: boolean;
  active?: boolean;
  onClick: () => void;
  children: React.ReactNode;
}> = ({ label, disabled, active, onClick, children }) => (
  <button
    type="button"
    aria-label={label}
    title={label}
    disabled={disabled}
    onClick={onClick}
    className={`btn-ghost w-8 h-8 ${
      disabled
        ? 'opacity-30 cursor-not-allowed'
        : active
          ? 'bg-accent-soft text-accent'
          : ''
    }`}
  >
    {children}
  </button>
);
