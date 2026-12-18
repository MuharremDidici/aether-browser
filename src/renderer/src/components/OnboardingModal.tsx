import React, { useCallback, useContext, useEffect, useState } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  Check,
  CheckCircle2,
  Cpu,
  Globe,
  Layers,
  Loader2,
  Minimize2,
  Shield,
  Sparkles,
  Upload,
} from 'lucide-react';
import { AetherMonogram } from './chrome/AetherMonogram';
import { PERSONA_PRESETS, normalizePersonaPreset } from '@shared/constants';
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

  const [detectedBrowsers, setDetectedBrowsers] = useState<DetectedBrowser[]>([]);
  const [detectingBrowsers, setDetectingBrowsers] = useState(false);
  const [detectAttempted, setDetectAttempted] = useState(false);
  const [importingBrowserId, setImportingBrowserId] = useState<string | null>(null);
  const [importedCounts, setImportedCounts] = useState<Record<string, number>>({});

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
    setDismissed(true);
    try {
      await updateSettings({ onboardingCompleted: true });
    } catch {
      // Allow clean close even if persistence fails in preview/offline mode
    } finally {
      setFinishing(false);
      onClose?.();
    }
  }, [finishing, updateSettings, onClose]);

  useEffect(() => {
    if (!open || step !== 2 || detectAttempted) return;
    let active = true;
    setDetectingBrowsers(true);
    api.importer
      .detect()
      .then((list) => {
        if (!active) return;
        setDetectedBrowsers(Array.isArray(list) ? list : []);
      })
      .catch(() => {
        if (!active) return;
        setDetectedBrowsers([]);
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
        return <Sparkles className="w-4 h-4 text-[var(--aether-tonal-indigo)] shrink-0" />;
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
    try {
      const res = await api.importer.run(browser.id, {
        bookmarks: browser.hasBookmarks,
        history: browser.hasHistory,
        passwords: false,
      });
      const count = (res.bookmarksImported ?? 0) + (res.historyImported ?? 0);
      setImportedCounts((prev) => ({ ...prev, [browser.id]: count }));
      await bookmarksActions?.refreshBookmarks().catch(() => {});
      if (res.errors && res.errors.length > 0) {
        showToast(t('importer.partialError', { error: res.errors[0] ?? '' }), 'error');
      }
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    } finally {
      setImportingBrowserId(null);
    }
  };

  const currentShell: ChromeStyleMode =
    settings.tabLayout === 'vertical'
      ? 'spatial'
      : settings.chromeStyle === 'classic'
        ? 'classic'
        : 'island';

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
      overlayClassName="inset-x-0 bottom-0 top-[52px]"
      scrim
      icon={
        <div className="w-8 h-8 rounded-[12px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
          <AetherMonogram size={17} />
        </div>
      }
      headerExtra={
        <span className="px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-[11px] font-mono font-semibold text-[var(--aether-tonal-teal)] shadow-[var(--aether-shadow-rest)] tabular-nums">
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
              className="px-3 py-1.5 rounded-[12px] text-[12px] font-medium text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] transition-colors disabled:opacity-50"
            >
              {t('onboarding.skip')}
            </button>
          </div>

          <div className="flex items-center gap-1.5" aria-hidden="true">
            {Array.from({ length: TOTAL_STEPS }).map((_, idx) => (
              <span
                key={idx}
                className={`h-1.5 rounded-full transition-colors duration-200 ${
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
                className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome text-[12px] font-medium shadow-[var(--aether-shadow-rest)] transition-colors disabled:opacity-45"
              >
                <ArrowLeft className="w-3.5 h-3.5" />
                {t('onboarding.back')}
              </button>
            )}
            {step < TOTAL_STEPS - 1 ? (
              <button
                type="button"
                onClick={() => setStep((s) => Math.min(TOTAL_STEPS - 1, s + 1))}
                className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-[12px] font-semibold transition-opacity"
              >
                <span>{t('onboarding.next')}</span>
                <ArrowRight className="w-3.5 h-3.5" />
              </button>
            ) : (
              <button
                type="button"
                disabled={finishing}
                onClick={() => void handleComplete()}
                className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-[12px] font-semibold transition-opacity disabled:opacity-45"
              >
                <Check className="w-3.5 h-3.5" />
                <span>{t('onboarding.finish')}</span>
              </button>
            )}
          </div>
        </div>
      }
    >
      <div className="p-5 space-y-5">
        {step === 0 && (
          <>
            <div className="space-y-2">
              <div className="flex items-center justify-between gap-2">
                <div className="font-mono text-[10.5px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
                  {t('persona.title')}
                </div>
                <span className="text-[10.5px] text-chrome-muted">
                  {t('persona.zeroBloatNote')}
                </span>
              </div>
              <p className="text-[11px] text-chrome-muted leading-snug">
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
                      className={`flex flex-col justify-between gap-1.5 p-2.5 rounded-[14px] text-left transition-colors shadow-[var(--aether-shadow-rest)] ${
                        active
                          ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] ring-2 ring-[var(--aether-tonal-indigo)]'
                          : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)]'
                      }`}
                    >
                      <div className="flex items-center justify-between gap-1.5">
                        <span className="inline-flex items-center gap-1.5 min-w-0">
                          {renderPersonaIcon(preset.id)}
                          <span
                            className={`text-[12px] font-semibold truncate ${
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
                      <p className="text-[10.5px] text-chrome-muted leading-snug line-clamp-2">
                        {t(preset.descKey)}
                      </p>
                      <div className="flex items-center gap-1 pt-0.5 flex-wrap">
                        <span className="px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-surface)] text-[9.5px] font-mono text-chrome-secondary">
                          {preset.capabilities.chromeStyle === 'spatial'
                            ? t('onboarding.layoutSpatial')
                            : t('onboarding.layoutIsland')}
                        </span>
                        <span className="px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[9.5px] font-mono">
                          {aiLabel}
                        </span>
                      </div>
                    </button>
                  );
                })}
              </div>
            </div>

            <div className="space-y-2">
              <div className="font-mono text-[10.5px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">{t('onboarding.languageLabel')}</div>
              <div className="grid grid-cols-2 sm:grid-cols-5 gap-2">
                {languages.map((l) => {
                  const active = lang === l.code;
                  return (
                    <button
                      key={l.code}
                      type="button"
                      aria-pressed={active}
                      onClick={() => setLang(l.code)}
                      className={`flex items-center justify-center gap-1.5 py-2 px-2.5 rounded-[12px] text-[12px] font-medium transition-colors shadow-[var(--aether-shadow-rest)] ${
                        active
                          ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold'
                          : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome'
                      }`}
                    >
                      <Globe className="w-3.5 h-3.5 shrink-0" />
                      <span className="truncate">{l.nativeName}</span>
                    </button>
                  );
                })}
              </div>
            </div>

            <div className="space-y-2">
              <div className="font-mono text-[10.5px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">{t('onboarding.themeLabel')}</div>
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
                      className={`flex flex-col gap-1.5 p-2 rounded-[14px] text-left transition-colors shadow-[var(--aether-shadow-rest)] ${
                        active
                          ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] ring-2 ring-[var(--aether-tonal-indigo)]'
                          : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)]'
                      }`}
                    >
                      <div
                        className="w-full h-11 rounded-[10px] overflow-hidden flex flex-col border"
                        style={{
                          background: isSystem
                            ? 'linear-gradient(135deg, #090a0f 50%, #f4f5f8 50%)'
                            : th.swatches.bg,
                          borderColor: th.swatches.border,
                        }}
                      >
                        <div
                          className="h-3 px-1.5 flex items-center"
                          style={{ backgroundColor: isSystem ? '#161a25' : th.swatches.surface }}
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
                          className={`text-[11.5px] truncate ${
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
            </div>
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
                  className={`flex flex-col gap-2.5 p-3.5 rounded-[14px] text-left transition-colors shadow-[var(--aether-shadow-rest)] ${
                    active
                      ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] ring-2 ring-[var(--aether-tonal-indigo)] text-chrome'
                      : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome'
                  }`}
                >
                  <div className="w-full h-20 rounded-[10px] bg-[var(--aether-tonal-surface)] p-2 flex flex-col gap-1.5 overflow-hidden">
                    {opt.id === 'island' && (
                      <>
                        <div className="h-3 rounded-md bg-[var(--aether-tonal-surface-high)] flex items-center gap-1 px-1.5">
                          <span className="w-5 h-1.5 rounded-full bg-[var(--aether-tonal-indigo)]" />
                          <span className="flex-1 h-1.5 rounded-full bg-[var(--aether-tonal-surface-lowest)]" />
                        </div>
                        <div className="flex-1 rounded-md bg-[var(--aether-tonal-surface-lowest)]" />
                      </>
                    )}
                    {opt.id === 'spatial' && (
                      <div className="flex-1 flex gap-1.5">
                        <div className="w-6 rounded-md bg-[var(--aether-tonal-surface-high)] p-1 flex flex-col gap-1">
                          <span className="h-1.5 rounded-full bg-[var(--aether-tonal-indigo)]" />
                          <span className="h-1.5 rounded-full bg-[var(--aether-tonal-surface-lowest)]" />
                          <span className="h-1.5 rounded-full bg-[var(--aether-tonal-surface-lowest)]" />
                        </div>
                        <div className="flex-1 rounded-md bg-[var(--aether-tonal-surface-lowest)]" />
                      </div>
                    )}
                    {opt.id === 'classic' && (
                      <>
                        <div className="h-2.5 rounded-md bg-[var(--aether-tonal-surface-high)] flex items-center gap-1 px-1">
                          <span className="w-6 h-1.5 rounded-sm bg-[var(--aether-tonal-indigo)]" />
                          <span className="w-6 h-1.5 rounded-sm bg-[var(--aether-tonal-surface-lowest)]" />
                        </div>
                        <div className="h-2.5 rounded-md bg-[var(--aether-tonal-surface-high)] px-1 flex items-center">
                          <span className="w-full h-1 rounded-full bg-[var(--aether-tonal-surface-lowest)]" />
                        </div>
                        <div className="flex-1 rounded-md bg-[var(--aether-tonal-surface-lowest)]" />
                      </>
                    )}
                  </div>

                  <div className="space-y-1">
                    <div className="flex items-center justify-between gap-2">
                      <span
                        className={`text-[12.5px] font-semibold ${
                          active ? 'text-[var(--aether-tonal-indigo)]' : 'text-chrome'
                        }`}
                      >
                        {opt.title}
                      </span>
                      {active && <Check className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />}
                    </div>
                    <p className="text-[11px] text-chrome-muted leading-snug">{opt.desc}</p>
                  </div>
                </button>
              );
            })}
          </div>
        )}

        {step === 2 && (
          <div className="space-y-3">
            {detectingBrowsers ? (
              <div className="py-8 flex items-center justify-center gap-2 text-[12px] text-chrome-muted">
                <Loader2 className="w-4 h-4 animate-spin text-[var(--aether-tonal-indigo)]" />
                <span>{t('importer.detectBtn')}</span>
              </div>
            ) : detectedBrowsers.length === 0 ? (
              <div className="py-8 text-center rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] px-4 text-[12px] text-chrome-muted shadow-[var(--aether-shadow-rest)]">
                {t('importer.noneFound')}
              </div>
            ) : (
              <div className="space-y-2">
                {detectedBrowsers.map((browser) => {
                  const busy = importingBrowserId === browser.id;
                  const importedCount = importedCounts[browser.id];
                  const isDone = typeof importedCount === 'number';
                  return (
                    <div
                      key={`${browser.id}-${browser.profilePath}`}
                      className="flex flex-wrap items-center justify-between gap-3 p-3.5 rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="text-[12.5px] font-semibold text-chrome flex items-center gap-2">
                          <Globe className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
                          <span className="truncate">{browser.name}</span>
                        </div>
                        <div className="text-[11px] text-chrome-muted truncate mt-0.5">
                          {t('importer.bookmarksCount', { count: browser.bookmarkCountEstimate })}
                          {browser.hasHistory
                            ? ` · ${browser.historyCountEstimate} ${t('importer.history')}`
                            : ''}
                        </div>
                      </div>

                      {isDone ? (
                        <span className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11.5px] font-semibold shrink-0">
                          <CheckCircle2 className="w-3.5 h-3.5" />
                          {t('onboarding.importDone', { count: importedCount })}
                        </span>
                      ) : (
                        <button
                          type="button"
                          disabled={busy || importingBrowserId !== null}
                          onClick={() => void handleImportBrowser(browser)}
                          className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-[12px] font-semibold transition-opacity shrink-0 disabled:opacity-45"
                        >
                          {busy ? (
                            <Loader2 className="w-3.5 h-3.5 animate-spin" />
                          ) : (
                            <Upload className="w-3.5 h-3.5" />
                          )}
                          <span>
                            {busy ? t('onboarding.importing') : t('onboarding.importNow')}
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
