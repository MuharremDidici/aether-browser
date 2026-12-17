import React, { useCallback, useContext, useEffect, useState } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  Check,
  CheckCircle2,
  Globe,
  Loader2,
  Upload,
} from 'lucide-react';
import { AetherMonogram } from './chrome/AetherMonogram';
import type { BrowserSettings, ChromeStyleMode, DetectedBrowser, ThemeMode } from '@shared/types';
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
  const { settings } = useSettingsCore();
  const settingsDispatch = useContext(SettingsDispatchContext);
  const bookmarksActions = useContext(BookmarksActionsContext);
  const { showToast } = useToast();
  const { t, lang, setLang, languages } = useI18n();

  const extSettings = settings as ExtendedBrowserSettings;
  const [dismissed, setDismissed] = useState(false);
  const [step, setStep] = useState(0);
  const [finishing, setFinishing] = useState(false);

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
        <div className="w-8 h-8 rounded-xl bg-accent-soft text-accent flex items-center justify-center">
          <AetherMonogram size={17} />
        </div>
      }
      headerExtra={
        <span className="px-2 py-0.5 rounded-full bg-chrome-bg border border-chrome text-[11px] font-medium text-chrome-secondary tabular-nums">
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
              className="px-3 py-1.5 rounded-xl text-[12px] font-medium text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-colors disabled:opacity-50"
            >
              {t('onboarding.skip')}
            </button>
          </div>

          <div className="flex items-center gap-1.5" aria-hidden="true">
            {Array.from({ length: TOTAL_STEPS }).map((_, idx) => (
              <span
                key={idx}
                className={`h-1.5 rounded-full transition-colors duration-200 ${
                  idx === step ? 'w-5 bg-accent' : 'w-1.5 bg-chrome-strong'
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
                className="aether-btn-secondary px-3 py-1.5 text-[12px]"
              >
                <ArrowLeft className="w-3.5 h-3.5" />
                {t('onboarding.back')}
              </button>
            )}
            {step < TOTAL_STEPS - 1 ? (
              <button
                type="button"
                onClick={() => setStep((s) => Math.min(TOTAL_STEPS - 1, s + 1))}
                className="aether-btn-primary px-4 py-1.5 text-[12px]"
              >
                <span>{t('onboarding.next')}</span>
                <ArrowRight className="w-3.5 h-3.5" />
              </button>
            ) : (
              <button
                type="button"
                disabled={finishing}
                onClick={() => void handleComplete()}
                className="aether-btn-primary px-4 py-1.5 text-[12px]"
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
              <div className="aether-section-label">{t('onboarding.languageLabel')}</div>
              <div className="grid grid-cols-2 sm:grid-cols-5 gap-2">
                {languages.map((l) => {
                  const active = lang === l.code;
                  return (
                    <button
                      key={l.code}
                      type="button"
                      aria-pressed={active}
                      onClick={() => setLang(l.code)}
                      className={`flex items-center justify-center gap-1.5 py-2 px-2.5 rounded-xl border text-[12px] font-medium transition-colors ${
                        active
                          ? 'border-accent bg-accent-soft text-accent font-semibold'
                          : 'border-chrome bg-chrome-bg hover:bg-chrome-hover text-chrome'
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
              <div className="aether-section-label">{t('onboarding.themeLabel')}</div>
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
                      className={`flex flex-col gap-1.5 p-2 rounded-xl border text-left transition-colors ${
                        active
                          ? 'border-accent bg-accent-soft'
                          : 'border-chrome bg-chrome-bg hover:border-chrome-strong'
                      }`}
                    >
                      <div
                        className="w-full h-11 rounded-lg overflow-hidden flex flex-col border"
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
                            active ? 'text-accent font-semibold' : 'text-chrome font-medium'
                          }`}
                        >
                          {t(th.labelKey)}
                        </span>
                        {active && <Check className="w-3 h-3 text-accent shrink-0" />}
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
                  className={`flex flex-col gap-2.5 p-3.5 rounded-2xl border text-left transition-colors ${
                    active
                      ? 'border-accent bg-accent-soft text-chrome'
                      : 'border-chrome bg-chrome-bg hover:border-chrome-strong hover:bg-chrome-hover'
                  }`}
                >
                  <div className="w-full h-20 rounded-xl bg-chrome-surface border border-chrome p-2 flex flex-col gap-1.5 overflow-hidden">
                    {opt.id === 'island' && (
                      <>
                        <div className="h-3 rounded-md bg-chrome-elevated flex items-center gap-1 px-1.5">
                          <span className="w-5 h-1.5 rounded-full bg-accent/70" />
                          <span className="flex-1 h-1.5 rounded-full bg-chrome-bg" />
                        </div>
                        <div className="flex-1 rounded-md bg-chrome-bg border border-chrome/60" />
                      </>
                    )}
                    {opt.id === 'spatial' && (
                      <div className="flex-1 flex gap-1.5">
                        <div className="w-6 rounded-md bg-chrome-elevated p-1 flex flex-col gap-1">
                          <span className="h-1.5 rounded-full bg-accent/70" />
                          <span className="h-1.5 rounded-full bg-chrome-bg" />
                          <span className="h-1.5 rounded-full bg-chrome-bg" />
                        </div>
                        <div className="flex-1 rounded-md bg-chrome-bg border border-chrome/60" />
                      </div>
                    )}
                    {opt.id === 'classic' && (
                      <>
                        <div className="h-2.5 rounded-md bg-chrome-elevated flex items-center gap-1 px-1">
                          <span className="w-6 h-1.5 rounded-sm bg-accent/70" />
                          <span className="w-6 h-1.5 rounded-sm bg-chrome-bg" />
                        </div>
                        <div className="h-2.5 rounded-md bg-chrome-elevated px-1 flex items-center">
                          <span className="w-full h-1 rounded-full bg-chrome-bg" />
                        </div>
                        <div className="flex-1 rounded-md bg-chrome-bg border border-chrome/60" />
                      </>
                    )}
                  </div>

                  <div className="space-y-1">
                    <div className="flex items-center justify-between gap-2">
                      <span
                        className={`text-[12.5px] font-semibold ${
                          active ? 'text-accent' : 'text-chrome'
                        }`}
                      >
                        {opt.title}
                      </span>
                      {active && <Check className="w-3.5 h-3.5 text-accent shrink-0" />}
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
                <Loader2 className="w-4 h-4 animate-spin text-accent" />
                <span>{t('importer.detectBtn')}</span>
              </div>
            ) : detectedBrowsers.length === 0 ? (
              <div className="py-8 text-center rounded-2xl bg-chrome-bg border border-chrome px-4 text-[12px] text-chrome-muted">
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
                      className="flex flex-wrap items-center justify-between gap-3 p-3 rounded-xl bg-chrome-bg border border-chrome"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="text-[12.5px] font-semibold text-chrome flex items-center gap-2">
                          <Globe className="w-4 h-4 text-accent shrink-0" />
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
                        <span className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-[var(--aether-success-bg)] border border-[var(--aether-success-border)] text-[var(--aether-success-fg)] text-[11.5px] font-semibold shrink-0">
                          <CheckCircle2 className="w-3.5 h-3.5" />
                          {t('onboarding.importDone', { count: importedCount })}
                        </span>
                      ) : (
                        <button
                          type="button"
                          disabled={busy || importingBrowserId !== null}
                          onClick={() => void handleImportBrowser(browser)}
                          className="aether-btn-primary px-3.5 py-1.5 text-[12px] shrink-0"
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
