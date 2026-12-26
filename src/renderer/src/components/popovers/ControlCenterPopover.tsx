import React, { useEffect, useMemo, useRef } from 'react';
import {
  ChevronRight,
  Columns2,
  KeyRound,
  Pause,
  PictureInPicture2,
  Play,
  SlidersHorizontal,
  Volume2,
  VolumeX,
} from 'lucide-react';
import { resolveEffectiveShortcuts } from '@shared/shortcuts';
import { isSplitViewShowingForTab } from '../../utils/splitView';
import type { ChromeStyleMode, EcoMode, ThemeMode } from '@shared/types';
import {
  useActiveTabMetaSelector,
  useApi,
  useAutofillOverlay,
  useMetrics,
  useModalOverlayState,
  useOverlayActions,
  usePopoverState,
  useSettingsCore,
  useShieldStats,
  useSplitViewSelector,
  useTabsActions,
  useToast,
  useTunnel,
} from '../../store/useBrowserStore';
import { Button, ChromeIcon } from '../ui';
import { useI18n } from '../../i18n';
import { useMediaSessions } from '../../hooks/useMediaSessions';
import { getHostname, isInternalUrl } from '../../utils/format';
import { fireAndForgetIpc } from '../../utils/ipcHelpers';
import { resolveScheduledTheme, resolveThemePolarity } from '../../utils/theme';
import { AnchoredPopover } from '../AnchoredPopover';
import { ControlCenterFooter } from './controlCenter/ControlCenterFooter';
import { ControlCenterQuickTiles } from './controlCenter/ControlCenterQuickTiles';
import { MediaFavicon, useMediaControlAction } from './media/SharedMediaControls';
import {
  ariaLabelButtonSelector,
  getControlCenterAnchorSource,
  getControlCenterAnchorSourceVersion,
  popoverTriggerSelector,
  setControlCenterAnchorSource,
  usePopoverAnchorRect,
} from './usePopoverAnchor';

const ECO_ORDER: EcoMode[] = ['balanced', 'eco', 'ultra-eco', 'performance'];
const LAST_DARK_THEME_KEY = 'aether.lastDarkTheme';
const LAST_LIGHT_THEME_KEY = 'aether.lastLightTheme';

export const ControlCenterPopover: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { shieldStats } = useShieldStats();
  const { metrics } = useMetrics();
  const { tunnelStatus, quickToggleTunnel } = useTunnel();
  const activeTab = useActiveTabMetaSelector();
  const splitView = useSplitViewSelector();
  const { toggleReaderMode, openInternalPage } = useTabsActions();
  const { activePopover, setActivePopover } = usePopoverState();
  const { readerContent, zenMode } = useModalOverlayState();
  const { setZenMode } = useOverlayActions();
  const { autofillState, passwordPrompt } = useAutofillOverlay();
  const { showToast } = useToast();
  const { t } = useI18n();

  const isOpen = activePopover === 'control-center';
  const anchorSource = isOpen ? getControlCenterAnchorSource() : null;
  const anchorSelectors = useMemo(() => {
    if (anchorSource === 'vertical') {
      return [
        '[data-control-center-anchor="vertical"]',
        popoverTriggerSelector('control-center'),
        ariaLabelButtonSelector(t('controlCenter.title')),
        '.aether-omnibox',
      ];
    }
    if (anchorSource) {
      return [
        `[data-control-center-anchor="${anchorSource}"]`,
        popoverTriggerSelector('control-center'),
        ariaLabelButtonSelector(t('controlCenter.title')),
        '.aether-omnibox',
      ];
    }
    return [
      popoverTriggerSelector('control-center'),
      ariaLabelButtonSelector(t('controlCenter.title')),
      '[data-control-center-anchor="vertical"]',
      '.aether-omnibox',
    ];
  }, [anchorSource, t]);
  const anchorRect = usePopoverAnchorRect(isOpen, anchorSelectors);

  const clearAnchorTimerRef = useRef<number | null>(null);

  useEffect(() => {
    if (!isOpen) return;
    if (clearAnchorTimerRef.current !== null) {
      window.clearTimeout(clearAnchorTimerRef.current);
      clearAnchorTimerRef.current = null;
    }
    const versionAtOpen = getControlCenterAnchorSourceVersion();
    return () => {
      // Defer clearing so React 19 StrictMode simulated unmount+remount cancels the timer
      clearAnchorTimerRef.current = window.setTimeout(() => {
        clearAnchorTimerRef.current = null;
        if (getControlCenterAnchorSourceVersion() === versionAtOpen) {
          setControlCenterAnchorSource(null);
        }
      }, 0);
    };
  }, [isOpen]);

  const { sessions, loadSessions } = useMediaSessions(isOpen);
  const handleMediaControl = useMediaControlAction(api, loadSessions, showToast, t);

  const primaryMedia = useMemo(() => {
    if (sessions.length === 0) return null;
    return sessions.find((s) => s.isAudible && !s.isPaused) ?? sessions[0] ?? null;
  }, [sessions]);

  const shortcuts = useMemo(
    () => resolveEffectiveShortcuts(settings.shortcutOverrides),
    [settings.shortcutOverrides]
  );

  if (!isOpen) return null;

  const shieldEnabled = settings.shield.enabled;
  const splitViewShowing = isSplitViewShowingForTab(splitView, activeTab?.id ?? null);
  const isInternal = !activeTab || isInternalUrl(activeTab.url);
  const blockedCount = isInternal ? shieldStats.totalBlocked : (activeTab?.blockedCount ?? 0);
  const readerActive = readerContent !== null;
  const activeChromeStyle: ChromeStyleMode =
    settings.chromeStyle === 'classic'
      ? 'classic'
      : settings.tabLayout === 'vertical' || settings.chromeStyle === 'spatial'
        ? 'spatial'
        : 'island';
  const isSystemTheme = settings.theme === 'system' && !settings.themeScheduleEnabled;
  const effectiveTheme = settings.themeScheduleEnabled
    ? resolveScheduledTheme(settings)
    : settings.theme;
  const isDarkPolarity = !isSystemTheme && resolveThemePolarity(effectiveTheme) === 'dark';
  const isLightPolarity = !isSystemTheme && resolveThemePolarity(effectiveTheme) === 'light';

  const tunnelModeLabel =
    tunnelStatus.mode === 'tor'
      ? t('tunnel.torShort')
      : tunnelStatus.mode === 'fast-dpi'
        ? t('tunnel.fastDpiShort')
        : tunnelStatus.mode === 'doh'
          ? t('tunnel.dohShort')
          : tunnelStatus.mode === 'proxy'
            ? t('tunnel.proxyShort')
            : t('tunnel.offShort');

  const ecoModeLabel =
    settings.eco.mode === 'performance'
      ? t('eco.performance')
      : settings.eco.mode === 'eco'
        ? t('eco.eco')
        : settings.eco.mode === 'ultra-eco'
          ? t('eco.ultraEco')
          : t('eco.balanced');

  const handleToggleShield = async () => {
    try {
      await api.security.updateShieldConfig({ enabled: !shieldEnabled });
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleCycleEco = async () => {
    const idx = ECO_ORDER.indexOf(settings.eco.mode);
    const next = ECO_ORDER[(idx + 1) % ECO_ORDER.length] ?? 'balanced';
    try {
      await api.performance.setEcoMode(next);
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleSwitchLayout = (style: ChromeStyleMode) => {
    fireAndForgetIpc(
      api.settings.update({
        tabLayout: style === 'spatial' ? 'vertical' : 'horizontal',
        chromeStyle: style,
      }),
      {
        label: 'ControlCenterPopover.switchLayout',
        notify: showToast,
        errorMessage: t('common.actionFailed'),
      }
    );
  };

  const handleSwitchTheme = (target: 'dark' | 'light' | 'system') => {
    if (target === 'system') {
      if (settings.theme === 'system' && !settings.themeScheduleEnabled) return;
      fireAndForgetIpc(
        api.settings.update({
          theme: 'system',
          ...(settings.themeScheduleEnabled ? { themeScheduleEnabled: false } : {}),
        }),
        {
          label: 'ControlCenterPopover.switchThemeSystem',
          notify: showToast,
          errorMessage: t('common.actionFailed'),
        }
      );
      return;
    }
    const targetPolarity = target;
    if (
      settings.theme !== 'system' &&
      !settings.themeScheduleEnabled &&
      resolveThemePolarity(settings.theme) === targetPolarity
    ) {
      return;
    }
    try {
      if (settings.theme !== 'system') {
        const currentPolarity = resolveThemePolarity(settings.theme);
        if (currentPolarity === 'dark') {
          localStorage.setItem(LAST_DARK_THEME_KEY, settings.theme);
        } else {
          localStorage.setItem(LAST_LIGHT_THEME_KEY, settings.theme);
        }
      }
    } catch {
      // ignore storage errors
    }

    let nextTheme: ThemeMode = targetPolarity;
    try {
      const saved = localStorage.getItem(
        targetPolarity === 'dark' ? LAST_DARK_THEME_KEY : LAST_LIGHT_THEME_KEY
      ) as ThemeMode | null;
      if (saved && saved !== 'system' && resolveThemePolarity(saved) === targetPolarity) {
        nextTheme = saved;
      } else if (
        targetPolarity === 'dark' &&
        settings.themeScheduleDarkTheme &&
        resolveThemePolarity(settings.themeScheduleDarkTheme) === 'dark'
      ) {
        nextTheme = settings.themeScheduleDarkTheme;
      } else if (
        targetPolarity === 'light' &&
        settings.themeScheduleLightTheme &&
        resolveThemePolarity(settings.themeScheduleLightTheme) === 'light'
      ) {
        nextTheme = settings.themeScheduleLightTheme;
      }
    } catch {
      // fallback to 'dark' | 'light'
    }

    fireAndForgetIpc(
      api.settings.update({
        theme: nextTheme,
        ...(settings.themeScheduleEnabled ? { themeScheduleEnabled: false } : {}),
      }),
      {
        label: 'ControlCenterPopover.switchTheme',
        notify: showToast,
        errorMessage: t('common.actionFailed'),
      }
    );
  };

  const vaultCount = autofillState?.entries.length ?? 0;
  const hasVaultAutofill = vaultCount > 0 || passwordPrompt !== null;

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={() => {
        setControlCenterAnchorSource(null);
        setActivePopover('none');
      }}
      ariaLabel={t('controlCenter.title')}
      anchorRect={anchorRect}
      align={anchorSource === 'vertical' ? 'start' : 'end'}
      side={anchorSource === 'vertical' ? 'top' : 'bottom'}
      size="md"
      className="aether-glass-popover"
      title={t('controlCenter.title')}
      subtitle={t('controlCenter.subtitle')}
      closeLabel={t('common.close')}
      icon={
        <div className="w-7 h-7 rounded-ae-md bg-tonal-teal-soft text-tonal-on-teal-soft flex items-center justify-center">
          <ChromeIcon icon={SlidersHorizontal} className="w-3.5 h-3.5" />
        </div>
      }
      footer={
        <ControlCenterFooter
          activeChromeStyle={activeChromeStyle}
          isDarkPolarity={isDarkPolarity}
          isLightPolarity={isLightPolarity}
          isSystemTheme={isSystemTheme}
          zenMode={zenMode}
          zenShortcut={shortcuts['ui.toggle-zen-mode']}
          spatialShortcut={shortcuts['view.verticalTabs']}
          historyShortcut={shortcuts['tools.history']}
          downloadsShortcut={shortcuts['tools.downloads']}
          settingsShortcut={shortcuts['app.settings']}
          onSwitchLayout={handleSwitchLayout}
          onSwitchTheme={handleSwitchTheme}
          onToggleZen={() => {
            setActivePopover('none');
            setZenMode(!zenMode);
          }}
          onOpenPage={(page) => {
            setControlCenterAnchorSource(null);
            setActivePopover('none');
            void openInternalPage(page);
          }}
          t={t}
        />
      }
    >
      <div className="p-3.5 space-y-2.5">
        <ControlCenterQuickTiles
          shieldEnabled={shieldEnabled}
          blockedCount={blockedCount}
          tunnelStatus={tunnelStatus}
          tunnelModeLabel={tunnelModeLabel}
          ecoMode={settings.eco.mode}
          ecoModeLabel={ecoModeLabel}
          totalMemoryMB={metrics?.totalMemoryMB}
          isInternal={isInternal}
          readerActive={readerActive}
          shieldShortcut={shortcuts['privacy.shieldPanel']}
          readerShortcut={shortcuts['view.readerMode']}
          onToggleShield={() => void handleToggleShield()}
          onToggleTunnel={() => void quickToggleTunnel()}
          onCycleEco={() => void handleCycleEco()}
          onToggleReader={() => {
            if (isInternal) return;
            setActivePopover('none');
            void toggleReaderMode();
          }}
          onOpenPopover={(p) => setActivePopover(p)}
          t={t}
        />

        <Button
          variant="tonal"
          size="md"
          fullWidth
          active={splitViewShowing}
          aria-pressed={splitViewShowing}
          onClick={() => {
            setActivePopover('none');
            const op = splitViewShowing
              ? api.splitView.disable()
              : api.splitView.enable(activeTab?.id);
            fireAndForgetIpc(op, {
              label: 'ControlCenterPopover.toggleSplitView',
              notify: showToast,
              errorMessage: t('common.actionFailed'),
            });
          }}
          className={`h-auto justify-between gap-2.5 px-3 py-2.5 shadow-ae-rest text-start ${
            splitViewShowing
              ? 'bg-tonal-indigo text-tonal-on-indigo border-transparent hover:bg-tonal-indigo'
              : 'bg-tonal-tile hover:bg-tonal-surface text-chrome'
          }`}
        >
          <span className="flex items-center gap-2 min-w-0 text-caption font-semibold">
            <ChromeIcon
              icon={Columns2}
              className={`w-4 h-4 shrink-0 ${
                splitViewShowing ? 'text-tonal-on-indigo' : 'text-tonal-teal'
              }`}
            />
            <span className="truncate">{t('toolbar.splitView')}</span>
          </span>
          <span className="flex items-center gap-1.5 shrink-0">
            <span
              className={`text-caption font-medium ${
                splitViewShowing
                  ? 'text-[color-mix(in_srgb,var(--aether-tonal-on-indigo)_85%,transparent)]'
                  : 'text-chrome-muted'
              }`}
            >
              {splitViewShowing ? t('common.active') : t('controlCenter.quickSplit')}
            </span>
            {shortcuts['view.splitView'] && (
              <kbd className="aether-kbd shrink-0">{shortcuts['view.splitView']}</kbd>
            )}
          </span>
        </Button>

        {primaryMedia && (
          <div className="flex items-center justify-between gap-2.5 p-2.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
            <div className="flex items-center gap-2.5 min-w-0">
              <span className="w-8 h-8 rounded-ae-md bg-tonal-surface flex items-center justify-center shrink-0">
                <MediaFavicon favicon={primaryMedia.favicon} />
              </span>
              <div className="min-w-0">
                <div className="text-caption font-semibold text-chrome truncate">
                  {primaryMedia.title}
                </div>
                <div className="text-caption text-chrome-muted truncate">
                  {primaryMedia.isPaused
                    ? t('controlCenter.mediaPaused')
                    : t('controlCenter.mediaPlaying')}{' '}
                  · {getHostname(primaryMedia.url)}
                </div>
              </div>
            </div>
            <div className="flex items-center gap-1 shrink-0">
              <Button
                variant="ghost"
                size="icon"
                aria-label={primaryMedia.isPaused ? t('media.play') : t('media.pause')}
                title={primaryMedia.isPaused ? t('media.play') : t('media.pause')}
                onClick={() =>
                  void handleMediaControl(
                    primaryMedia.tabId,
                    primaryMedia.isPaused ? 'play' : 'pause'
                  )
                }
                className="btn-ghost bg-tonal-teal-soft text-tonal-on-teal-soft hover:bg-tonal-teal-soft"
              >
                <ChromeIcon icon={primaryMedia.isPaused ? Play : Pause} className="w-3.5 h-3.5" />
              </Button>
              <Button
                variant="ghost"
                size="icon"
                aria-label={primaryMedia.isMuted ? t('media.unmute') : t('media.mute')}
                title={primaryMedia.isMuted ? t('media.unmute') : t('media.mute')}
                onClick={() =>
                  void handleMediaControl(
                    primaryMedia.tabId,
                    primaryMedia.isMuted ? 'unmute' : 'mute'
                  )
                }
                className="btn-ghost"
              >
                <ChromeIcon
                  icon={primaryMedia.isMuted ? VolumeX : Volume2}
                  className={
                    primaryMedia.isMuted
                      ? 'w-3.5 h-3.5 text-[var(--aether-danger-fg)]'
                      : 'w-3.5 h-3.5 text-tonal-teal'
                  }
                />
              </Button>
              <Button
                variant="ghost"
                size="icon"
                active={Boolean(primaryMedia.isPip)}
                aria-label={primaryMedia.isPip ? t('media.pipExit') : t('media.pipEnter')}
                aria-pressed={Boolean(primaryMedia.isPip)}
                title={primaryMedia.isPip ? t('media.pipExit') : t('media.pipEnter')}
                onClick={() =>
                  void handleMediaControl(primaryMedia.tabId, 'pip', Boolean(primaryMedia.isPip))
                }
                className={
                  primaryMedia.isPip
                    ? 'bg-accent text-[var(--aether-accent-fg)] shadow-ae-rest hover:bg-accent'
                    : 'btn-ghost'
                }
              >
                <ChromeIcon icon={PictureInPicture2} className="w-3.5 h-3.5" />
              </Button>
              {sessions.length > 1 && (
                <button
                  type="button"
                  aria-label={t('media.title')}
                  onClick={() => setActivePopover('media')}
                  className="aether-badge bg-tonal-teal-soft text-tonal-on-teal-soft font-mono tabular-nums"
                >
                  +{sessions.length - 1}
                </button>
              )}
            </div>
          </div>
        )}

        <Button
          variant="tonal"
          size="md"
          fullWidth
          onClick={() => {
            if (hasVaultAutofill) {
              setActivePopover('password');
            } else {
              setActivePopover('none');
              void openInternalPage('vault');
            }
          }}
          className="h-auto justify-between gap-2.5 px-3 py-2.5 bg-tonal-tile hover:bg-tonal-surface shadow-ae-rest text-start"
        >
          <span className="flex items-center gap-2 min-w-0 text-caption font-medium text-chrome">
            <ChromeIcon icon={KeyRound} className="w-4 h-4 text-tonal-teal shrink-0" />
            <span className="truncate">
              {vaultCount > 0
                ? t('controlCenter.vaultReady', { count: vaultCount })
                : t('controlCenter.vaultOpen')}
            </span>
          </span>
          <ChromeIcon icon={ChevronRight} className="w-3.5 h-3.5 text-chrome-muted shrink-0 rtl:rotate-180" />
        </Button>
      </div>
    </AnchoredPopover>
  );
};
