import React, { useCallback, useContext, useEffect, useLayoutEffect, useState } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  Bot,
  Check,
  CheckCircle2,
  ChevronDown,
  Cpu,
  Globe,
  Layers,
  Loader2,
  Minimize2,
  Shield,
  Upload,
} from 'lucide-react';
import { AetherMonogram } from './chrome/AetherMonogram';
import { logIgnoredError } from '../utils/logIgnoredError';
import { PERSONA_PRESETS, normalizePersonaPreset } from '@shared/constants';
import { LAYOUT_TOKENS } from '@shared/generatedTokens';
import type {
  BrowserSettings,
  ChromeStyleMode,
  DetectedBrowser,
  PersonaPreset,
  ThemeMode,
} from '@shared/types';
import {
  BookmarksActionsContext,
  SettingsDispatchContext,
  useApi,
  useSettingsCore,
  useToast,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { THEME_DEFINITIONS } from '../utils/theme';
import { ModalShell } from './ModalShell';

type ExtendedBrowserSettings = BrowserSettings & {
  onboardingCompleted?: boolean;
};

export interface OnboardingModalProps {
  isOpen?: boolean;
  onClose?: () => void;
}

const TOTAL_STEPS = 3;

export const OnboardingModal: React.FC<OnboardingModalProps> = ({ isOpen, onClose }) => {
  const api = useApi();
  const { settings, applyPersonaPreset } = useSettingsCore();
  const settingsDispatch = useContext(SettingsDispatchContext);
  const bookmarksActions = useContext(BookmarksActionsContext);
  const { showToast } = useToast();
  const { t, lang, setLang, languages } = useI18n();

  const extSettings = settings as ExtendedBrowserSettings;
  const [dismissed, setDismissed] = useState(false);
  const [step, setStep] = useState(0);
  const [finishing, setFinishing] = useState(false);
  const [applyingPersona, setApplyingPersona] = useState<PersonaPreset | null>(null);
  const [expandedStep0Panel, setExpandedStep0Panel] = useState<'none' | 'language' | 'theme'>('none');

  const [detectedBrowsers, setDetectedBrowsers] = useState<DetectedBrowser[]>([]);
  const [detectingBrowsers, setDetectingBrowsers] = useState(false);
  const [detectAttempted, setDetectAttempted] = useState(false);
  const [detectError, setDetectError] = useState(false);
  const [importingBrowserId, setImportingBrowserId] = useState<string | null>(null);
  const [importedCounts, setImportedCounts] = useState<Record<string, number>>({});
  const [importErrors, setImportErrors] = useState<Record<string, string>>({});

  const open = (isOpen ?? extSettings.onboardingCompleted === false) && !dismissed;

  const updateSettings = useCallback(
    async (patch: Partial<ExtendedBrowserSettings>) => {
      if (settingsDispatch?.setSettings) {
        settingsDispatch.setSettings((prev) => ({
          ...prev,
          ...(patch as Partial<BrowserSettings>),
        }));
      }
      const updated = await api.settings.update(patch as Partial<BrowserSettings>);
      if (updated && settingsDispatch?.setSettings) {
        settingsDispatch.setSettings(updated);
      }
    },
    [api, settingsDispatch]
  );

  const handleComplete = useCallback(async () => {
    if (finishing) return;
    setFinishing(true);
    try {
      await updateSettings({ onboardingCompleted: true });
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setDismissed(true);
      setFinishing(false);
      onClose?.();
    }
  }, [finishing, updateSettings, onClose, showToast, t]);

  useEffect(() => {
    if (!open || step !== 2 || detectAttempted) return;
    let active = true;
    setDetectingBrowsers(true);
    setDetectError(false);
    api.importer
      .detect()
      .then((list) => {
        if (!active) return;
        setDetectedBrowsers(Array.isArray(list) ? list : []);
        setDetectError(false);
      })
      .catch(() => {
        if (!active) return;
        setDetectedBrowsers([]);
        setDetectError(true);
      })
      .finally(() => {
        if (!active) return;
        setDetectingBrowsers(false);
        setDetectAttempted(true);
      });
    return () => {
      active = false;
    };
  }, [open, step, detectAttempted, api]);

  const currentShell: ChromeStyleMode =
    settings.tabLayout === 'vertical'
      ? 'spatial'
      : settings.chromeStyle === 'classic'
        ? 'classic'
        : 'island';
  const bookmarksOffset = settings.showBookmarksBar ? LAYOUT_TOKENS.bookmarksBarHeight : 0;
  const fallbackTopPx =
    currentShell === 'classic'
      ? (settings.compactMode
          ? LAYOUT_TOKENS.classicCompactTitlebarHeight + LAYOUT_TOKENS.classicCompactToolbarHeight
          : LAYOUT_TOKENS.classicTitlebarHeight + LAYOUT_TOKENS.classicToolbarHeight) +
        bookmarksOffset +
        6
      : currentShell === 'spatial'
        ? LAYOUT_TOKENS.spatialCaptionHeight + bookmarksOffset + 8
        : (settings.compactMode
            ? LAYOUT_TOKENS.islandCompactCaptionHeight
            : LAYOUT_TOKENS.islandCaptionHeight) +
          bookmarksOffset +
          8;

  useLayoutEffect(() => {
    if (!open || typeof document === 'undefined') return;
    const root = document.documentElement;

    const computeAndApplyTop = () => {
      let measuredBottom = 0;
      const bars = document.querySelectorAll<HTMLElement>(
        '.aether-titlebar, .aether-toolbar, .aether-island-bar, .aether-aura-caption, .aether-bookmarks-bar'
      );
      bars.forEach((bar) => {
        const rect = bar.getBoundingClientRect();
        if (rect.height > 0 && rect.bottom > measuredBottom) {
          measuredBottom = Math.round(rect.bottom);
        }
      });
      const cssTopRaw =
        typeof window !== 'undefined'
          ? Number.parseFloat(window.getComputedStyle(root).getPropertyValue('--aether-chrome-top'))
          : Number.NaN;
      const resolvedTop =
        measuredBottom > 0
          ? measuredBottom + 6
          : Number.isFinite(cssTopRaw) && cssTopRaw > 0
            ? Math.round(cssTopRaw) + 6
            : fallbackTopPx;
      root.style.setProperty('--aether-onboarding-top', `${resolvedTop}px`);
    };

    computeAndApplyTop();
    const ro =
      typeof ResizeObserver !== 'undefined' ? new ResizeObserver(computeAndApplyTop) : null;
    if (ro) {
      document
        .querySelectorAll<HTMLElement>(
          '.aether-titlebar, .aether-toolbar, .aether-island-bar, .aether-aura-caption, .aether-bookmarks-bar'
        )
        .forEach((el) => ro.observe(el));
    }
    window.addEventListener('resize', computeAndApplyTop);
    window.addEventListener('aether:sync-insets', computeAndApplyTop);
    return () => {
      ro?.disconnect();
      window.removeEventListener('resize', computeAndApplyTop);
      window.removeEventListener('aether:sync-insets', computeAndApplyTop);
      root.style.removeProperty('--aether-onboarding-top');
    };
  }, [open, fallbackTopPx, currentShell, settings.compactMode, settings.showBookmarksBar]);

  if (!open) return null;

  const handleSelectTheme = (themeId: ThemeMode) => {
    void updateSettings({ theme: themeId }).catch(() => {
      showToast(t('common.actionFailed'), 'error');
    });
  };

  const handleSelectPersona = async (presetId: PersonaPreset) => {
    if (applyingPersona) return;
    setApplyingPersona(presetId);
    try {
      if (applyPersonaPreset) {
        await applyPersonaPreset(presetId);
      } else {
        const meta = PERSONA_PRESETS.find((p) => p.id === presetId);
        await updateSettings({
          personaPreset: presetId,
          ...(meta ? { aiPosture: meta.capabilities.aiPosture, chromeStyle: meta.capabilities.chromeStyle } : {}),
        });
      }
      const meta = PERSONA_PRESETS.find((p) => p.id === presetId);
      if (meta) {
        showToast(t('persona.switchToast', { name: t(meta.labelKey) }), 'success');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setApplyingPersona(null);
    }
  };

  const activePersona = normalizePersonaPreset(settings.personaPreset);

  const renderPersonaIcon = (id: PersonaPreset) => {
    switch (id) {
      case 'minimal':
        return <Minimize2 className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />;
      case 'spatial':
        return <Layers className="w-4 h-4 text-[var(--aether-tonal-indigo)] shrink-0" />;
      case 'privacy':
        return <Shield className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />;
      case 'gamer':
        return <Cpu className="w-4 h-4 text-[var(--aether-warning-fg)] shrink-0" />;
      case 'ai-studio':
        return <Bot className="w-4 h-4 text-[var(--aether-tonal-indigo)] shrink-0" />;
      default:
        return <Minimize2 className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />;
    }
  };

  const handleSelectLayout = (layout: ChromeStyleMode, tabLayout: 'horizontal' | 'vertical') => {
    void updateSettings({ chromeStyle: layout, tabLayout }).catch(() => {
      showToast(t('common.actionFailed'), 'error');
    });
  };

  const handleImportBrowser = async (browser: DetectedBrowser) => {
    if (importingBrowserId) return;
    setImportingBrowserId(browser.id);
    setImportErrors((prev) => {
      if (!(browser.id in prev)) return prev;
      const next = { ...prev };
      delete next[browser.id];
      return next;
    });
    try {
      const res = await api.importer.run(browser.id, {
        bookmarks: browser.hasBookmarks,
        history: browser.hasHistory,
        passwords: false,
      });
      const count = (res.bookmarksImported ?? 0) + (res.historyImported ?? 0);
      const firstErr = res.errors?.[0];
      if (firstErr) {
        setImportErrors((prev) => ({ ...prev, [browser.id]: firstErr }));
        if (count > 0) {
          setImportedCounts((prev) => ({ ...prev, [browser.id]: count }));
        } else {
          setImportedCounts((prev) => {
            if (!(browser.id in prev)) return prev;
            const next = { ...prev };
            delete next[browser.id];
            return next;
          });
        }
        showToast(t('importer.partialError', { error: firstErr }), 'error');
      } else {
        setImportedCounts((prev) => ({ ...prev, [browser.id]: count }));
      }
      await bookmarksActions
        ?.refreshBookmarks()
        .catch((err) => logIgnoredError('OnboardingModal.refreshBookmarks', err));
    } catch (err) {
      const msg = err instanceof Error && err.message ? err.message : t('onboarding.importFailed');
      setImportErrors((prev) => ({ ...prev, [browser.id]: msg }));
      showToast(msg, 'error');
    } finally {
      setImportingBrowserId(null);
    }
  };

  const darkPreviewSwatches =
    THEME_DEFINITIONS.find((d) => d.id === 'dark')?.swatches ?? THEME_DEFINITIONS[0]!.swatches;
  const lightPreviewSwatches =
    THEME_DEFINITIONS.find((d) => d.id === 'light')?.swatches ?? THEME_DEFINITIONS[0]!.swatches;

  const stepMeta = [
    {
      title: t('onboarding.welcomeTitle'),
      subtitle: t('onboarding.welcomeSubtitle'),
    },
    {
      title: t('onboarding.layoutTitle'),
      subtitle: t('onboarding.layoutSubtitle'),
    },
    {
      title: t('onboarding.importTitle'),
      subtitle: t('onboarding.importSubtitle'),
    },
  ][step]!;

  const layoutOptions: Array<{
    id: ChromeStyleMode;
    title: string;
    desc: string;
    tabLayout: 'horizontal' | 'vertical';
  }> = [
    {
      id: 'island',
      title: t('onboarding.layoutIsland'),
      desc: t('onboarding.layoutIslandDesc'),
      tabLayout: 'horizontal',
    },
    {
      id: 'spatial',
      title: t('onboarding.layoutSpatial'),
      desc: t('onboarding.layoutSpatialDesc'),
      tabLayout: 'vertical',
    },
    {
      id: 'classic',
      title: t('onboarding.layoutClassic'),
      desc: t('onboarding.layoutClassicDesc'),
      tabLayout: 'horizontal',
    },
  ];

  return (
    <ModalShell
      isOpen={open}
      onClose={() => void handleComplete()}
      closeDisabled={finishing}
      ariaLabel={stepMeta.title}
      title={stepMeta.title}
      subtitle={stepMeta.subtitle}
      closeLabel={t('onboarding.skip')}
      maxWidthClassName="max-w-xl"
      overlayClassName="inset-x-0 bottom-0 top-[var(--aether-onboarding-top,52px)]"
      scrim
      icon={
        <div className="w-8 h-8 rounded-ae-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
          <AetherMonogram size={17} />
        </div>
      }
      headerExtra={
        <span className="px-2.5 py-0.5 rounded-full bg-tonal-tile text-micro font-mono font-semibold text-[var(--aether-tonal-teal)] shadow-ae-rest tabular-nums">
          {t('onboarding.stepCounter', { current: step + 1, total: TOTAL_STEPS })}
        </span>
      }
      footer={
        <div className="flex items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={finishing}
              onClick={() => void handleComplete()}
              className="px-3 py-1.5 rounded-ae-lg text-caption font-medium text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] transition-colors disabled:opacity-50"
            >
              {t('onboarding.skip')}
            </button>
          </div>

          <div className="flex items-center gap-1.5" aria-hidden="true">
            {Array.from({ length: TOTAL_STEPS }).map((_, idx) => (
              <span
                key={idx}
                className={`h-1.5 rounded-full transition-colors duration-ae-state ${
                  idx === step ? 'w-5 bg-[var(--aether-tonal-indigo)]' : 'w-1.5 bg-[var(--aether-tonal-surface-highest)]'
                }`}
              />
            ))}
          </div>

          <div className="flex items-center gap-2">
            {step > 0 && (
              <button
                type="button"
                disabled={finishing}
                onClick={() => setStep((s) => Math.max(0, s - 1))}
                className="aether-btn-secondary px-3.5 py-1.5 text-caption"
              >
                <ArrowLeft className="w-3.5 h-3.5 rtl:rotate-180" />
                {t('onboarding.back')}
              </button>
            )}
            {step < TOTAL_STEPS - 1 ? (
              <button
                type="button"
                onClick={() => setStep((s) => Math.min(TOTAL_STEPS - 1, s + 1))}
                className="aether-btn-primary px-4 py-1.5 text-caption"
              >
                <span>{t('onboarding.next')}</span>
                <ArrowRight className="w-3.5 h-3.5 rtl:rotate-180" />
              </button>
            ) : (
              <button
                type="button"
                disabled={finishing}
                onClick={() => void handleComplete()}
                className="aether-btn-primary px-4 py-1.5 text-caption"
              >
                <Check className="w-3.5 h-3.5" />
                <span>{t('onboarding.finish')}</span>
              </button>
            )}
          </div>
        </div>
      }
    >
      <div className="p-5 space-y-4">
        {step === 0 && (
          <>
            <section className="space-y-2.5 rounded-ae-xl bg-[var(--aether-tonal-surface)] border border-[var(--aether-border)] p-3.5">
              <div className="flex items-center justify-between gap-2">
                <h3 className="text-caption font-semibold text-chrome">
                  {t('persona.title')}
                </h3>
                <span className="text-micro text-chrome-muted">
                  {t('persona.zeroBloatNote')}
                </span>
              </div>
              <p className="text-micro text-chrome-muted leading-snug">
                {t('persona.subtitle')}
              </p>
              <div
                role="group"
                aria-label={t('persona.title')}
                className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2"
              >
                {PERSONA_PRESETS.map((preset) => {
                  const active = activePersona === preset.id;
                  const aiLabel =
                    preset.capabilities.aiPosture === 'pure'
                      ? t('pilot.posturePure')
                      : preset.capabilities.aiPosture === 'pilot'
                        ? t('pilot.posturePilot')
                        : t('pilot.postureAssist');
                  return (
                    <button
                      key={preset.id}
                      type="button"
                      data-persona-preset={preset.id}
                      aria-pressed={active}
                      disabled={applyingPersona !== null}
                      onClick={() => void handleSelectPersona(preset.id)}
                      className={`flex flex-col justify-between gap-1.5 p-2.5 rounded-ae-lg text-start transition-colors shadow-ae-rest ${
                        active
                          ? 'bg-tonal-tile ring-2 ring-[var(--aether-tonal-indigo)]'
                          : 'bg-tonal-tile hover:bg-[var(--aether-tonal-surface)]'
                      }`}
                    >
                      <div className="flex items-center justify-between gap-1.5">
                        <span className="inline-flex items-center gap-1.5 min-w-0">
                          {renderPersonaIcon(preset.id)}
                          <span
                            className={`text-caption font-semibold truncate ${
                              active ? 'text-[var(--aether-tonal-indigo)]' : 'text-chrome'
                            }`}
                          >
                            {t(preset.labelKey)}
                          </span>
                        </span>
                        {active && (
                          <Check className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
                        )}
                      </div>
                      <p className="text-micro text-chrome-muted leading-snug line-clamp-2">
                        {t(preset.descKey)}
                      </p>
                      <div className="flex items-center gap-1.5 pt-0.5 flex-wrap text-micro font-mono text-chrome-secondary">
                        <span>
                          {preset.capabilities.chromeStyle === 'spatial'
                            ? t('onboarding.layoutSpatial')
                            : t('onboarding.layoutIsland')}
                        </span>
                        <span aria-hidden="true" className="text-chrome-muted">·</span>
                        <span className="text-[var(--aether-tonal-teal)]">
                          {aiLabel}
                        </span>
                      </div>
                    </button>
                  );
                })}
              </div>
            </section>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
              <div className="rounded-ae-xl bg-[var(--aether-tonal-surface)] border border-[var(--aether-border)] overflow-hidden">
                <button
                  type="button"
                  aria-expanded={expandedStep0Panel === 'language'}
                  aria-controls="onboarding-language-panel"
                  onClick={() =>
                    setExpandedStep0Panel((cur) => (cur === 'language' ? 'none' : 'language'))
                  }
                  className="w-full flex items-center justify-between gap-2 px-3.5 py-2.5 text-start hover:bg-[var(--aether-tonal-surface-high)] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent"
                >
                  <span className="inline-flex items-center gap-2 min-w-0">
                    <Globe className="w-3.5 h-3.5 text-chrome-secondary shrink-0" />
                    <span className="text-caption font-semibold text-chrome truncate">
                      {t('onboarding.languageLabel')}
                    </span>
                  </span>
                  <span className="inline-flex items-center gap-1.5 shrink-0">
                    <span className="text-micro text-chrome-muted truncate max-w-[120px]">
                      {languages.find((l) => l.code === lang)?.nativeName ?? lang}
                    </span>
                    <ChevronDown
                      className={`w-3.5 h-3.5 text-chrome-muted transition-transform duration-ae-state ${
                        expandedStep0Panel === 'language' ? 'rotate-180' : ''
                      }`}
                    />
                  </span>
                </button>
              </div>

              <div className="rounded-ae-xl bg-[var(--aether-tonal-surface)] border border-[var(--aether-border)] overflow-hidden">
                <button
                  type="button"
                  aria-expanded={expandedStep0Panel === 'theme'}
                  aria-controls="onboarding-theme-panel"
                  onClick={() =>
                    setExpandedStep0Panel((cur) => (cur === 'theme' ? 'none' : 'theme'))
                  }
                  className="w-full flex items-center justify-between gap-2 px-3.5 py-2.5 text-start hover:bg-[var(--aether-tonal-surface-high)] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent"
                >
                  <span className="text-caption font-semibold text-chrome truncate">
                    {t('onboarding.themeLabel')}
                  </span>
                  <span className="inline-flex items-center gap-1.5 shrink-0">
                    <span className="text-micro text-chrome-muted truncate max-w-[120px]">
                      {t(
                        THEME_DEFINITIONS.find((th) => th.id === settings.theme)?.labelKey ??
                          'theme.system'
                      )}
                    </span>
                    <ChevronDown
                      className={`w-3.5 h-3.5 text-chrome-muted transition-transform duration-ae-state ${
                        expandedStep0Panel === 'theme' ? 'rotate-180' : ''
                      }`}
                    />
                  </span>
                </button>
              </div>
            </div>

            {expandedStep0Panel === 'language' && (
              <section
                id="onboarding-language-panel"
                aria-label={t('onboarding.languageLabel')}
                className="space-y-2.5 rounded-ae-xl bg-[var(--aether-tonal-surface)] border border-[var(--aether-border)] p-3.5"
              >
                <h3 className="text-caption font-semibold text-chrome">{t('onboarding.languageLabel')}</h3>
                <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                  {languages.map((l) => {
                    const active = lang === l.code;
                    return (
                      <button
                        key={l.code}
                        type="button"
                        aria-pressed={active}
                        onClick={() => setLang(l.code)}
                        className={`flex items-center justify-center gap-1.5 py-2 px-2.5 rounded-ae-lg text-caption font-medium transition-colors shadow-ae-rest ${
                          active
                            ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold'
                            : 'bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome'
                        }`}
                      >
                        <Globe className="w-3.5 h-3.5 shrink-0" />
                        <span className="truncate">{l.nativeName}</span>
                      </button>
                    );
                  })}
                </div>
              </section>
            )}

            {expandedStep0Panel === 'theme' && (
              <section
                id="onboarding-theme-panel"
                aria-label={t('onboarding.themeLabel')}
                className="space-y-2.5 rounded-ae-xl bg-[var(--aether-tonal-surface)] border border-[var(--aether-border)] p-3.5"
              >
                <h3 className="text-caption font-semibold text-chrome">{t('onboarding.themeLabel')}</h3>
                <div className="grid grid-cols-2 sm:grid-cols-4 gap-2.5">
                  {THEME_DEFINITIONS.map((th) => {
                    const active = settings.theme === th.id;
                    const isSystem = th.id === 'system';
                    return (
                      <button
                        key={th.id}
                        type="button"
                        aria-pressed={active}
                        onClick={() => handleSelectTheme(th.id)}
                        className={`flex flex-col gap-1.5 p-2 rounded-ae-lg text-start transition-colors shadow-ae-rest ${
                          active
                            ? 'bg-tonal-tile ring-2 ring-[var(--aether-tonal-indigo)]'
                            : 'bg-tonal-tile hover:bg-[var(--aether-tonal-surface)]'
                        }`}
                      >
                        <div
                          className="w-full h-11 rounded-ae-md overflow-hidden flex flex-col border"
                          style={{
                            background: isSystem
                              ? `linear-gradient(135deg, ${darkPreviewSwatches.bg} 50%, ${lightPreviewSwatches.bg} 50%)`
                              : th.swatches.bg,
                            borderColor: th.swatches.border,
                          }}
                        >
                          <div
                            className="h-3 px-1.5 flex items-center"
                            style={{
                              backgroundColor: isSystem
                                ? darkPreviewSwatches.surface
                                : th.swatches.surface,
                            }}
                          >
                            <span
                              className="h-1 w-6 rounded-full opacity-75"
                              style={{ backgroundColor: th.swatches.text }}
                            />
                          </div>
                          <div className="flex-1 p-1.5 flex items-end">
                            <span
                              className="h-1.5 w-1/2 rounded-full opacity-60"
                              style={{ backgroundColor: th.swatches.text }}
                            />
                          </div>
                        </div>
                        <div className="flex items-center justify-between gap-1 px-0.5">
                          <span
                            className={`text-caption truncate ${
                              active ? 'text-[var(--aether-tonal-indigo)] font-semibold' : 'text-chrome font-medium'
                            }`}
                          >
                            {t(th.labelKey)}
                          </span>
                          {active && <Check className="w-3 h-3 text-[var(--aether-tonal-teal)] shrink-0" />}
                        </div>
                      </button>
                    );
                  })}
                </div>
              </section>
            )}
          </>
        )}

        {step === 1 && (
          <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
            {layoutOptions.map((opt) => {
              const active = currentShell === opt.id;
              return (
                <button
                  key={opt.id}
                  type="button"
                  aria-pressed={active}
                  onClick={() => handleSelectLayout(opt.id, opt.tabLayout)}
                  className={`flex flex-col gap-2.5 p-3.5 rounded-ae-lg text-start transition-colors shadow-ae-rest ${
                    active
                      ? 'bg-tonal-tile ring-2 ring-[var(--aether-tonal-indigo)] text-chrome'
                      : 'bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome'
                  }`}
                >
                  <div aria-hidden="true" className="w-full h-20 rounded-ae-md border border-[var(--aether-border)] overflow-hidden p-2 flex flex-col gap-1.5">
                    {opt.id === 'island' && (
                      <>
                        <div className="h-3 rounded-ae-sm bg-[var(--aether-tonal-surface-high)] flex items-center gap-1 px-1.5">
                          <span className="w-5 h-1.5 rounded-full bg-[var(--aether-tonal-indigo)]" />
                          <span className="flex-1 h-1.5 rounded-full bg-[var(--aether-border-strong)]" />
                        </div>
                        <div className="flex-1 rounded-ae-sm bg-[var(--aether-tonal-surface-lowest)]" />
                      </>
                    )}
                    {opt.id === 'spatial' && (
                      <div className="flex-1 flex gap-1.5">
                        <div className="w-6 rounded-ae-sm bg-[var(--aether-tonal-surface-high)] p-1 flex flex-col gap-1">
                          <span className="h-1.5 rounded-full bg-[var(--aether-tonal-indigo)]" />
                          <span className="h-1.5 rounded-full bg-[var(--aether-border-strong)]" />
                          <span className="h-1.5 rounded-full bg-[var(--aether-border-strong)]" />
                        </div>
                        <div className="flex-1 rounded-ae-sm bg-[var(--aether-tonal-surface-lowest)]" />
                      </div>
                    )}
                    {opt.id === 'classic' && (
                      <>
                        <div className="h-2.5 rounded-ae-sm bg-[var(--aether-tonal-surface-high)] flex items-center gap-1 px-1">
                          <span className="w-6 h-1.5 rounded-ae-xs bg-[var(--aether-tonal-indigo)]" />
                          <span className="w-6 h-1.5 rounded-ae-xs bg-[var(--aether-border-strong)]" />
                        </div>
                        <div className="h-2.5 rounded-ae-sm bg-[var(--aether-tonal-surface-high)] px-1 flex items-center">
                          <span className="w-full h-1 rounded-full bg-[var(--aether-border-strong)]" />
                        </div>
                        <div className="flex-1 rounded-ae-sm bg-[var(--aether-tonal-surface-lowest)]" />
                      </>
                    )}
                  </div>

                  <div className="space-y-1">
                    <div className="flex items-center justify-between gap-2">
                      <span
                        className={`text-body font-semibold ${
                          active ? 'text-[var(--aether-tonal-indigo)]' : 'text-chrome'
                        }`}
                      >
                        {opt.title}
                      </span>
                      {active && <Check className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />}
                    </div>
                    <p className="text-micro text-chrome-muted leading-snug">{opt.desc}</p>
                  </div>
                </button>
              );
            })}
          </div>
        )}

        {step === 2 && (
          <div className="space-y-3">
            {detectingBrowsers ? (
              <div className="py-8 flex items-center justify-center gap-2 text-caption text-chrome-muted">
                <Loader2 className="w-4 h-4 animate-spin text-[var(--aether-tonal-indigo)]" />
                <span>{t('importer.detectBtn')}</span>
              </div>
            ) : detectError ? (
              <div
                role="alert"
                className="py-6 px-4 rounded-ae-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-center space-y-3 shadow-ae-rest"
              >
                <p className="text-caption font-medium text-[var(--aether-danger-fg)]">
                  {t('common.actionFailed')}
                </p>
                <button
                  type="button"
                  onClick={() => {
                    setDetectError(false);
                    setDetectAttempted(false);
                  }}
                  className="aether-btn-secondary px-3.5 py-1.5 text-caption"
                >
                  {t('onboarding.importRetry')}
                </button>
              </div>
            ) : detectedBrowsers.length === 0 ? (
              <div className="py-8 text-center rounded-ae-lg bg-tonal-tile px-4 text-caption text-chrome-muted shadow-ae-rest">
                {t('importer.noneFound')}
              </div>
            ) : (
              <div className="space-y-2">
                {detectedBrowsers.map((browser) => {
                  const busy = importingBrowserId === browser.id;
                  const importedCount = importedCounts[browser.id];
                  const errorMsg = importErrors[browser.id];
                  const hasFailed = Boolean(errorMsg);
                  const isDone = typeof importedCount === 'number' && !hasFailed;
                  const isPartial = typeof importedCount === 'number' && importedCount > 0 && hasFailed;
                  return (
                    <div
                      key={`${browser.id}-${browser.profilePath}`}
                      className="flex flex-wrap items-center justify-between gap-3 p-3.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="text-caption font-semibold text-chrome flex items-center gap-2">
                          <Globe className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
                          <span className="truncate">{browser.name}</span>
                        </div>
                        <div className="text-micro text-chrome-muted truncate mt-0.5">
                          {t('importer.bookmarksCount', { count: browser.bookmarkCountEstimate })}
                          {browser.hasHistory
                            ? ` · ${browser.historyCountEstimate} ${t('importer.history')}`
                            : ''}
                        </div>
                        {hasFailed && (
                          <p role="alert" className="text-micro text-[var(--aether-danger-fg)] mt-1">
                            {isPartial
                              ? `${t('onboarding.importDone', { count: importedCount })} · ${errorMsg}`
                              : errorMsg}
                          </p>
                        )}
                      </div>

                      {isDone ? (
                        <span className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-caption font-semibold shrink-0">
                          <CheckCircle2 className="w-3.5 h-3.5" />
                          {t('onboarding.importDone', { count: importedCount })}
                        </span>
                      ) : (
                        <button
                          type="button"
                          disabled={busy || importingBrowserId !== null}
                          onClick={() => void handleImportBrowser(browser)}
                          className="aether-btn-primary px-3.5 py-1.5 text-caption shrink-0"
                        >
                          {busy ? (
                            <Loader2 className="w-3.5 h-3.5 animate-spin" />
                          ) : (
                            <Upload className="w-3.5 h-3.5" />
                          )}
                          <span>
                            {busy
                              ? t('onboarding.importing')
                              : hasFailed
                                ? t('onboarding.importRetry')
                                : t('onboarding.importNow')}
                          </span>
                        </button>
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        )}
      </div>
    </ModalShell>
  );
};

export default OnboardingModal;
