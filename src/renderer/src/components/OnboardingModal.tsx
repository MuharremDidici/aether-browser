import React, { useCallback, useContext, useEffect, useLayoutEffect, useState } from 'react';
import { ArrowLeft, ArrowRight, Check } from 'lucide-react';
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
import { ModalShell } from './ModalShell';
import {
  OnboardingStepImport,
  OnboardingStepLayout,
  OnboardingStepZero,
  type OnboardingLayoutOption,
} from './OnboardingSteps';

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
      let prevSnapshot: BrowserSettings | null = null;
      if (settingsDispatch?.setSettings) {
        settingsDispatch.setSettings((prev) => {
          prevSnapshot = prev;
          return {
            ...prev,
            ...(patch as Partial<BrowserSettings>),
          };
        });
      }
      try {
        const updated = await api.settings.update(patch as Partial<BrowserSettings>);
        if (updated && settingsDispatch?.setSettings) {
          settingsDispatch.setSettings(updated);
        }
      } catch (err) {
        if (prevSnapshot && settingsDispatch?.setSettings) {
          const rollback = prevSnapshot;
          settingsDispatch.setSettings(rollback);
        }
        throw err;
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
          ...(meta
            ? { aiPosture: meta.capabilities.aiPosture, chromeStyle: meta.capabilities.chromeStyle }
            : {}),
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

  const activePersona = normalizePersonaPreset(settings.personaPreset);
  const activePersonaMeta = PERSONA_PRESETS.find((p) => p.id === activePersona);
  const recommendedShell: ChromeStyleMode | undefined = activePersonaMeta
    ? activePersonaMeta.capabilities.chromeStyle === 'spatial'
      ? 'spatial'
      : 'island'
    : undefined;
  const activePersonaLabel = activePersonaMeta ? t(activePersonaMeta.labelKey) : undefined;
  const stepMeta = [
    { title: t('onboarding.welcomeTitle'), subtitle: t('onboarding.welcomeSubtitle') },
    { title: t('onboarding.layoutTitle'), subtitle: t('onboarding.layoutSubtitle') },
    { title: t('onboarding.importTitle'), subtitle: t('onboarding.importSubtitle') },
  ][step]!;

  const layoutOptions: OnboardingLayoutOption[] = [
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
        <div className="w-8 h-8 rounded-ae-lg bg-tonal-teal-soft text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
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
              className="px-3 py-1.5 rounded-ae-lg text-caption font-medium text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high transition-colors disabled:opacity-50"
            >
              {t('onboarding.skip')}
            </button>
          </div>

          <div className="flex items-center gap-1.5" aria-hidden="true">
            {Array.from({ length: TOTAL_STEPS }).map((_, idx) => (
              <span
                key={idx}
                className={`h-1.5 rounded-full transition-colors duration-ae-state ${
                  idx === step
                    ? 'w-5 bg-tonal-indigo'
                    : 'w-1.5 bg-tonal-surface-highest'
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
          <OnboardingStepZero
            activePersona={activePersona}
            applyingPersona={applyingPersona}
            expandedStep0Panel={expandedStep0Panel}
            lang={lang}
            languages={languages}
            currentTheme={settings.theme}
            onSelectPersona={(id) => void handleSelectPersona(id)}
            onTogglePanel={(panel) =>
              setExpandedStep0Panel((cur) => (cur === panel ? 'none' : panel))
            }
            onSelectLang={(code) => setLang(code as typeof lang)}
            onSelectTheme={handleSelectTheme}
            t={t}
          />
        )}
        {step === 1 && (
          <OnboardingStepLayout
            currentShell={currentShell}
            recommendedShell={recommendedShell}
            activePersonaLabel={activePersonaLabel}
            layoutOptions={layoutOptions}
            onSelectLayout={handleSelectLayout}
            t={t}
          />
        )}
        {step === 2 && (
          <OnboardingStepImport
            detectingBrowsers={detectingBrowsers}
            detectError={detectError}
            detectedBrowsers={detectedBrowsers}
            importingBrowserId={importingBrowserId}
            importedCounts={importedCounts}
            importErrors={importErrors}
            onRetryDetect={() => {
              setDetectError(false);
              setDetectAttempted(false);
            }}
            onImportBrowser={(browser) => void handleImportBrowser(browser)}
            t={t}
          />
        )}
      </div>
    </ModalShell>
  );
};

export default OnboardingModal;
