import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  BookOpen,
  ChevronRight,
  Columns2,
  Cpu,
  Globe,
  GlobeLock,
  KeyRound,
  Maximize2,
  Moon,
  Pause,
  PictureInPicture2,
  Play,
  Shield,
  SlidersHorizontal,
  Sun,
  Volume2,
  VolumeX,
} from 'lucide-react';
import { isSplitViewShowingForTab } from '../../utils/splitView';
import type { ChromeStyleMode, EcoMode, ThemeMode } from '@shared/types';
import {
  useApi,
  useAutofillOverlay,
  useMetrics,
  useOverlayCore,
  useSettingsCore,
  useShieldStats,
  useTabsCore,
  useToast,
  useTunnel,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { useMediaSessions } from '../../hooks/useMediaSessions';
import { getHostname, isInternalUrl, isSafeChromeImageSrc } from '../../utils/format';
import { resolveScheduledTheme, resolveThemePolarity } from '../../utils/theme';
import { AnchoredPopover } from '../AnchoredPopover';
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
  const {
    activeTab,
    splitView,
    toggleReaderMode,
    openInternalPage,
  } = useTabsCore();
  const {
    activePopover,
    setActivePopover,
    readerContent,
    zenMode,
    setZenMode,
  } = useOverlayCore();
  const { autofillState, passwordPrompt } = useAutofillOverlay();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [mediaFaviconFailed, setMediaFaviconFailed] = useState(false);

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

  const primaryMedia = useMemo(() => {
    if (sessions.length === 0) return null;
    return sessions.find((s) => s.isAudible && !s.isPaused) ?? sessions[0] ?? null;
  }, [sessions]);

  useEffect(() => {
    setMediaFaviconFailed(false);
  }, [primaryMedia?.favicon]);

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
  const trFallback = (key: string, fallback: string) => {
    const val = t(key);
    return val === key ? fallback : val;
  };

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

  const handleMediaControl = async (
    tabId: string,
    action: 'play' | 'pause' | 'mute' | 'unmute' | 'pip',
    wasPip?: boolean
  ) => {
    try {
      const res = (await api.media.control(tabId, action)) as
        | { ok?: boolean; error?: string }
        | undefined;
      if (res && res.ok === false) {
        showToast(res.error || t('common.actionFailed'), 'error');
        return;
      }
      if (action === 'pip') {
        showToast(wasPip ? t('media.pipExit') : t('media.pipEnter'), 'info');
      }
      await loadSessions();
    } catch (err) {
      showToast(
        err instanceof Error && err.message ? err.message : t('common.actionFailed'),
        'error'
      );
    }
  };

  const handleSwitchLayout = (style: ChromeStyleMode) => {
    void api.settings
      .update({
        tabLayout: style === 'spatial' ? 'vertical' : 'horizontal',
        chromeStyle: style,
      })
      .catch(() => showToast(t('common.actionFailed'), 'error'));
  };

  const handleSwitchTheme = (target: 'dark' | 'light' | 'system') => {
    if (target === 'system') {
      if (settings.theme === 'system' && !settings.themeScheduleEnabled) return;
      void api.settings
        .update({
          theme: 'system',
          ...(settings.themeScheduleEnabled ? { themeScheduleEnabled: false } : {}),
        })
        .catch(() => showToast(t('common.actionFailed'), 'error'));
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

    void api.settings
      .update({
        theme: nextTheme,
        ...(settings.themeScheduleEnabled ? { themeScheduleEnabled: false } : {}),
      })
      .catch(() => showToast(t('common.actionFailed'), 'error'));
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
      widthClassName="w-[356px] max-w-[calc(100vw-16px)]"
      className="aether-glass-popover"
      title={t('controlCenter.title')}
      subtitle={t('controlCenter.subtitle')}
      closeLabel={t('common.close')}
      icon={
        <div className="w-7 h-7 rounded-[10px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
          <SlidersHorizontal className="w-3.5 h-3.5" />
        </div>
      }
      footer={
        <div className="space-y-2">
          <div className="flex items-center justify-between gap-2">
            <span className="text-[11px] font-semibold tracking-tight text-chrome-muted shrink-0">
              {t('controlCenter.layoutLabel')}
            </span>
            <div className="inline-flex items-center p-0.5 rounded-[10px] bg-[var(--aether-tonal-surface-high)]">
              <button
                type="button"
                aria-pressed={activeChromeStyle === 'island'}
                onClick={() => handleSwitchLayout('island')}
                className={`px-2.5 py-1 rounded-[8px] text-[11px] font-semibold transition-[background-color,color,transform] active:scale-[0.97] ${
                  activeChromeStyle === 'island'
                    ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shadow-[var(--aether-shadow-rest)]'
                    : 'text-chrome-secondary hover:text-chrome'
                }`}
              >
                {trFallback('controlCenter.layoutIsland', 'Island')}
              </button>
              <button
                type="button"
                aria-pressed={activeChromeStyle === 'spatial'}
                onClick={() => handleSwitchLayout('spatial')}
                className={`px-2.5 py-1 rounded-[8px] text-[11px] font-semibold transition-[background-color,color,transform] active:scale-[0.97] ${
                  activeChromeStyle === 'spatial'
                    ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shadow-[var(--aether-shadow-rest)]'
                    : 'text-chrome-secondary hover:text-chrome'
                }`}
              >
                {trFallback('controlCenter.layoutSpatial', 'Spatial')}
              </button>
              <button
                type="button"
                aria-pressed={activeChromeStyle === 'classic'}
                onClick={() => handleSwitchLayout('classic')}
                className={`px-2.5 py-1 rounded-[8px] text-[11px] font-semibold transition-[background-color,color,transform] active:scale-[0.97] ${
                  activeChromeStyle === 'classic'
                    ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shadow-[var(--aether-shadow-rest)]'
                    : 'text-chrome-secondary hover:text-chrome'
                }`}
              >
                {trFallback('controlCenter.layoutClassic', 'Classic')}
              </button>
            </div>
          </div>

          <div className="flex items-center justify-between gap-2">
            <span className="text-[11px] font-semibold tracking-tight text-chrome-muted shrink-0">
              {t('controlCenter.themeLabel')}
            </span>
            <div className="flex items-center justify-end gap-1.5">
              <div className="inline-flex items-center p-0.5 rounded-[10px] bg-[var(--aether-tonal-surface-high)]">
                <button
                  type="button"
                  aria-pressed={isDarkPolarity}
                  onClick={() => handleSwitchTheme('dark')}
                  className={`inline-flex items-center gap-1 px-2 py-1 rounded-[8px] text-[11px] font-semibold transition-[background-color,color,transform] active:scale-[0.97] ${
                    isDarkPolarity
                      ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shadow-[var(--aether-shadow-rest)]'
                      : 'text-chrome-secondary hover:text-chrome'
                  }`}
                >
                  <Moon className="w-3 h-3" />
                  <span>{t('controlCenter.themeDark')}</span>
                </button>
                <button
                  type="button"
                  aria-pressed={isLightPolarity}
                  onClick={() => handleSwitchTheme('light')}
                  className={`inline-flex items-center gap-1 px-2 py-1 rounded-[8px] text-[11px] font-semibold transition-[background-color,color,transform] active:scale-[0.97] ${
                    isLightPolarity
                      ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shadow-[var(--aether-shadow-rest)]'
                      : 'text-chrome-secondary hover:text-chrome'
                  }`}
                >
                  <Sun className="w-3 h-3" />
                  <span>{t('controlCenter.themeLight')}</span>
                </button>
                <button
                  type="button"
                  aria-pressed={isSystemTheme}
                  onClick={() => handleSwitchTheme('system')}
                  className={`px-2 py-1 rounded-[8px] text-[11px] font-semibold transition-[background-color,color,transform] active:scale-[0.97] ${
                    isSystemTheme
                      ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shadow-[var(--aether-shadow-rest)]'
                      : 'text-chrome-secondary hover:text-chrome'
                  }`}
                >
                  {t('settings.themeSystem')}
                </button>
              </div>
              <button
                type="button"
                aria-pressed={zenMode}
                onClick={() => {
                  setActivePopover('none');
                  setZenMode(!zenMode);
                }}
                className={`inline-flex items-center gap-1 px-2.5 py-1.5 rounded-[10px] text-[11px] font-semibold transition-[background-color,color,transform] active:scale-[0.97] ${
                  zenMode
                    ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shadow-[var(--aether-shadow-rest)]'
                    : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome-secondary hover:text-chrome shadow-[var(--aether-shadow-rest)]'
                }`}
              >
                <Maximize2 className="w-3 h-3" />
                <span>{t('controlCenter.quickZen')}</span>
              </button>
            </div>
          </div>
        </div>
      }
    >
      <div className="p-3.5 space-y-2.5">
        {/* 2x2 Quick Toggle Tiles */}
        <div className="grid grid-cols-2 gap-2">
          <div
            className={`relative rounded-[12px] shadow-[var(--aether-shadow-rest)] transition-colors ${
              shieldEnabled
                ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)]'
            }`}
          >
            <button
              type="button"
              aria-pressed={shieldEnabled}
              onClick={() => void handleToggleShield()}
              className="w-full p-2.5 pr-7 rounded-[12px] text-left transition-[transform] active:scale-[0.985]"
            >
              <Shield
                className={`w-4 h-4 mb-1.5 ${
                  shieldEnabled ? 'text-[var(--aether-tonal-on-teal-soft)]' : 'text-chrome-muted'
                }`}
              />
              <div
                className={`text-[12px] font-semibold tracking-tight truncate ${
                  shieldEnabled ? 'text-[var(--aether-tonal-on-teal-soft)]' : 'text-chrome'
                }`}
              >
                {t('shield.title')}
              </div>
              <div
                className={`text-[11px] truncate mt-0.5 font-mono tabular-nums ${
                  shieldEnabled ? 'text-[var(--aether-tonal-on-teal-soft)]/85' : 'text-chrome-muted'
                }`}
              >
                {shieldEnabled
                  ? t('controlCenter.blockedShort', { count: blockedCount })
                  : t('common.disabled')}
              </div>
            </button>
            <button
              type="button"
              aria-label={`${t('shield.title')} - ${t('controlCenter.openDetails')}`}
              onClick={() => setActivePopover('shield')}
              className={`absolute top-2 right-2 btn-ghost w-6 h-6 rounded-[8px] ${
                shieldEnabled ? 'text-[var(--aether-tonal-on-teal-soft)]' : ''
              }`}
            >
              <ChevronRight className="w-3.5 h-3.5" />
            </button>
          </div>

          <div
            className={`relative rounded-[12px] shadow-[var(--aether-shadow-rest)] transition-colors ${
              tunnelStatus.mode !== 'off'
                ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)]'
            }`}
          >
            <button
              type="button"
              aria-pressed={tunnelStatus.mode !== 'off'}
              onClick={() => void quickToggleTunnel()}
              className="w-full p-2.5 pr-7 rounded-[12px] text-left transition-[transform] active:scale-[0.985]"
            >
              <GlobeLock
                className={`w-4 h-4 mb-1.5 ${
                  tunnelStatus.mode !== 'off'
                    ? 'text-[var(--aether-tonal-on-indigo)]'
                    : 'text-chrome-muted'
                }`}
              />
              <div
                className={`text-[12px] font-semibold tracking-tight truncate ${
                  tunnelStatus.mode !== 'off'
                    ? 'text-[var(--aether-tonal-on-indigo)]'
                    : 'text-chrome'
                }`}
              >
                {t('tunnel.title')}
              </div>
              <div
                className={`text-[11px] truncate mt-0.5 font-mono tabular-nums ${
                  tunnelStatus.mode !== 'off'
                    ? 'text-[var(--aether-tonal-on-indigo)]/85'
                    : 'text-chrome-muted'
                }`}
              >
                {tunnelModeLabel}
              </div>
            </button>
            <button
              type="button"
              aria-label={`${t('tunnel.title')} - ${t('controlCenter.openDetails')}`}
              onClick={() => setActivePopover('tunnel')}
              className={`absolute top-2 right-2 btn-ghost w-6 h-6 rounded-[8px] ${
                tunnelStatus.mode !== 'off' ? 'text-[var(--aether-tonal-on-indigo)]' : ''
              }`}
            >
              <ChevronRight className="w-3.5 h-3.5" />
            </button>
          </div>

          <div
            className={`relative rounded-[12px] shadow-[var(--aether-shadow-rest)] transition-colors ${
              settings.eco.mode === 'eco' || settings.eco.mode === 'ultra-eco'
                ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)]'
            }`}
          >
            <button
              type="button"
              onClick={() => void handleCycleEco()}
              className="w-full p-2.5 pr-7 rounded-[12px] text-left transition-[transform] active:scale-[0.985]"
            >
              <Cpu
                className={`w-4 h-4 mb-1.5 ${
                  settings.eco.mode === 'eco' || settings.eco.mode === 'ultra-eco'
                    ? 'text-[var(--aether-tonal-on-teal-soft)]'
                    : 'text-[var(--aether-tonal-teal)]'
                }`}
              />
              <div
                className={`text-[12px] font-semibold tracking-tight truncate ${
                  settings.eco.mode === 'eco' || settings.eco.mode === 'ultra-eco'
                    ? 'text-[var(--aether-tonal-on-teal-soft)]'
                    : 'text-chrome'
                }`}
              >
                {t('eco.title')}
              </div>
              <div
                className={`text-[11px] truncate mt-0.5 font-mono tabular-nums ${
                  settings.eco.mode === 'eco' || settings.eco.mode === 'ultra-eco'
                    ? 'text-[var(--aether-tonal-on-teal-soft)]/85'
                    : 'text-chrome-muted'
                }`}
              >
                {ecoModeLabel}
                {metrics ? ` · ${Math.round(metrics.totalMemoryMB)} MB` : ''}
              </div>
            </button>
            <button
              type="button"
              aria-label={`${t('eco.title')} - ${t('controlCenter.openDetails')}`}
              onClick={() => setActivePopover('eco')}
              className={`absolute top-2 right-2 btn-ghost w-6 h-6 rounded-[8px] ${
                settings.eco.mode === 'eco' || settings.eco.mode === 'ultra-eco'
                  ? 'text-[var(--aether-tonal-on-teal-soft)]'
                  : ''
              }`}
            >
              <ChevronRight className="w-3.5 h-3.5" />
            </button>
          </div>

          <div
            className={`relative rounded-[12px] shadow-[var(--aether-shadow-rest)] transition-colors ${
              readerActive || splitViewShowing
                ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)]'
            }`}
          >
            <button
              type="button"
              disabled={isInternal && !splitViewShowing}
              aria-pressed={readerActive}
              onClick={() => {
                setActivePopover('none');
                if (!isInternal) {
                  void toggleReaderMode();
                } else {
                  const op = splitViewShowing
                    ? api.splitView.disable()
                    : api.splitView.enable(activeTab?.id);
                  void op.catch(() => showToast(t('common.actionFailed'), 'error'));
                }
              }}
              className="w-full p-2.5 pr-7 rounded-[12px] text-left transition-[transform] active:scale-[0.985] disabled:opacity-45 disabled:cursor-not-allowed"
            >
              <BookOpen
                className={`w-4 h-4 mb-1.5 ${
                  readerActive || splitViewShowing
                    ? 'text-[var(--aether-tonal-on-indigo)]'
                    : 'text-chrome-muted'
                }`}
              />
              <div
                className={`text-[12px] font-semibold tracking-tight truncate ${
                  readerActive || splitViewShowing
                    ? 'text-[var(--aether-tonal-on-indigo)]'
                    : 'text-chrome'
                }`}
              >
                {t('reader.title')}
              </div>
              <div
                className={`text-[11px] truncate mt-0.5 ${
                  readerActive || splitViewShowing
                    ? 'text-[var(--aether-tonal-on-indigo)]/85'
                    : 'text-chrome-muted'
                }`}
              >
                {readerActive
                  ? t('common.active')
                  : splitViewShowing
                    ? t('controlCenter.quickSplit')
                    : t('common.disabled')}
              </div>
            </button>
            <button
              type="button"
              aria-pressed={splitViewShowing}
              aria-label={t('controlCenter.quickSplit')}
              title={t('controlCenter.quickSplit')}
              onClick={() => {
                setActivePopover('none');
                const op = splitViewShowing
                  ? api.splitView.disable()
                  : api.splitView.enable(activeTab?.id);
                void op.catch(() => showToast(t('common.actionFailed'), 'error'));
              }}
              className={`absolute top-2 right-2 w-6 h-6 rounded-[8px] inline-flex items-center justify-center transition-colors ${
                splitViewShowing
                  ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                  : readerActive
                    ? 'btn-ghost text-[var(--aether-tonal-on-indigo)]'
                    : 'btn-ghost'
              }`}
            >
              <Columns2 className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        {/* Live Media Strip — shown only when active/paused media exists */}
        {primaryMedia && (
          <div className="flex items-center justify-between gap-2.5 p-2.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]">
            <div className="flex items-center gap-2.5 min-w-0">
              <span className="w-8 h-8 rounded-[10px] bg-[var(--aether-tonal-surface)] flex items-center justify-center shrink-0">
                {isSafeChromeImageSrc(primaryMedia.favicon) && !mediaFaviconFailed ? (
                  <img
                    src={primaryMedia.favicon}
                    alt=""
                    onError={() => setMediaFaviconFailed(true)}
                    className="w-4 h-4 rounded-sm object-contain"
                  />
                ) : (
                  <Globe className="w-4 h-4 text-[var(--aether-tonal-teal)]" />
                )}
              </span>
              <div className="min-w-0">
                <div className="text-[12px] font-semibold text-chrome truncate">
                  {primaryMedia.title}
                </div>
                <div className="text-[11px] text-chrome-muted truncate">
                  {primaryMedia.isPaused
                    ? t('controlCenter.mediaPaused')
                    : t('controlCenter.mediaPlaying')}{' '}
                  · {getHostname(primaryMedia.url)}
                </div>
              </div>
            </div>
            <div className="flex items-center gap-1 shrink-0">
              <button
                type="button"
                aria-label={primaryMedia.isPaused ? t('media.play') : t('media.pause')}
                title={primaryMedia.isPaused ? t('media.play') : t('media.pause')}
                onClick={() =>
                  void handleMediaControl(
                    primaryMedia.tabId,
                    primaryMedia.isPaused ? 'play' : 'pause'
                  )
                }
                className="btn-ghost w-7 h-7 rounded-[8px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]"
              >
                {primaryMedia.isPaused ? (
                  <Play className="w-3.5 h-3.5" />
                ) : (
                  <Pause className="w-3.5 h-3.5" />
                )}
              </button>
              <button
                type="button"
                aria-label={primaryMedia.isMuted ? t('media.unmute') : t('media.mute')}
                title={primaryMedia.isMuted ? t('media.unmute') : t('media.mute')}
                onClick={() =>
                  void handleMediaControl(
                    primaryMedia.tabId,
                    primaryMedia.isMuted ? 'unmute' : 'mute'
                  )
                }
                className="btn-ghost w-7 h-7 rounded-[8px]"
              >
                {primaryMedia.isMuted ? (
                  <VolumeX className="w-3.5 h-3.5 text-[var(--aether-danger-fg)]" />
                ) : (
                  <Volume2 className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
                )}
              </button>
              <button
                type="button"
                aria-label={primaryMedia.isPip ? t('media.pipExit') : t('media.pipEnter')}
                aria-pressed={Boolean(primaryMedia.isPip)}
                title={primaryMedia.isPip ? t('media.pipExit') : t('media.pipEnter')}
                onClick={() =>
                  void handleMediaControl(primaryMedia.tabId, 'pip', Boolean(primaryMedia.isPip))
                }
                className={`w-7 h-7 rounded-[8px] inline-flex items-center justify-center transition-colors ${
                  primaryMedia.isPip
                    ? 'bg-accent text-[var(--aether-accent-fg)] shadow-sm'
                    : 'btn-ghost'
                }`}
              >
                <PictureInPicture2 className="w-3.5 h-3.5" />
              </button>
              {sessions.length > 1 && (
                <button
                  type="button"
                  aria-label={t('media.title')}
                  onClick={() => setActivePopover('media')}
                  className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono tabular-nums"
                >
                  +{sessions.length - 1}
                </button>
              )}
            </div>
          </div>
        )}

        {/* Vault / Autofill Strip */}
        <button
          type="button"
          onClick={() => {
            if (hasVaultAutofill) {
              setActivePopover('password');
            } else {
              setActivePopover('none');
              void openInternalPage('vault');
            }
          }}
          className="w-full flex items-center justify-between gap-2.5 px-3 py-2.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-left transition-colors"
        >
          <span className="flex items-center gap-2 min-w-0 text-[12px] font-medium text-chrome">
            <KeyRound className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
            <span className="truncate">
              {vaultCount > 0
                ? t('controlCenter.vaultReady', { count: vaultCount })
                : t('controlCenter.vaultOpen')}
            </span>
          </span>
          <ChevronRight className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
        </button>
      </div>
    </AnchoredPopover>
  );
};
