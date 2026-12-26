import React from 'react';
import {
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
import { PERSONA_PRESETS } from '@shared/constants';
import type {
  ChromeStyleMode,
  DetectedBrowser,
  PersonaPreset,
  ThemeMode,
} from '@shared/types';
import { THEME_DEFINITIONS } from '../utils/theme';

function renderPersonaIcon(id: PersonaPreset) {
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
}

export interface OnboardingStepZeroProps {
  activePersona: PersonaPreset;
  applyingPersona: PersonaPreset | null;
  expandedStep0Panel: 'none' | 'language' | 'theme';
  lang: string;
  languages: ReadonlyArray<{ code: string; nativeName: string }>;
  currentTheme: ThemeMode;
  onSelectPersona: (id: PersonaPreset) => void;
  onTogglePanel: (panel: 'language' | 'theme') => void;
  onSelectLang: (code: string) => void;
  onSelectTheme: (id: ThemeMode) => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export const OnboardingStepZero: React.FC<OnboardingStepZeroProps> = ({
  activePersona,
  applyingPersona,
  expandedStep0Panel,
  lang,
  languages,
  currentTheme,
  onSelectPersona,
  onTogglePanel,
  onSelectLang,
  onSelectTheme,
  t,
}) => {
  const darkPreviewSwatches =
    THEME_DEFINITIONS.find((d) => d.id === 'dark')?.swatches ?? THEME_DEFINITIONS[0]!.swatches;
  const lightPreviewSwatches =
    THEME_DEFINITIONS.find((d) => d.id === 'light')?.swatches ?? THEME_DEFINITIONS[0]!.swatches;

  return (
    <>
      <section className="space-y-2.5 rounded-ae-xl bg-tonal-surface border border-chrome p-3.5">
        <div className="flex items-center justify-between gap-2">
          <h3 className="text-caption font-semibold text-chrome">{t('persona.title')}</h3>
          <span className="text-caption text-chrome-muted">{t('persona.zeroBloatNote')}</span>
        </div>
        <p className="text-caption text-chrome-muted leading-snug">{t('persona.subtitle')}</p>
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
                onClick={() => onSelectPersona(preset.id)}
                className={`flex flex-col justify-between gap-1.5 p-2.5 rounded-ae-lg text-start transition-colors shadow-ae-rest ${
                  active
                    ? 'bg-tonal-tile ring-2 ring-[var(--aether-tonal-indigo)]'
                    : 'bg-tonal-tile hover:bg-tonal-surface'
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
                <p className="text-caption text-chrome-muted leading-snug line-clamp-2">
                  {t(preset.descKey)}
                </p>
                <div className="flex items-center gap-1.5 pt-0.5 flex-wrap text-micro font-mono text-chrome-secondary">
                  <span>
                    {preset.capabilities.chromeStyle === 'spatial'
                      ? t('onboarding.layoutSpatial')
                      : t('onboarding.layoutIsland')}
                  </span>
                  <span aria-hidden="true" className="text-chrome-muted">
                    ·
                  </span>
                  <span className="text-[var(--aether-tonal-teal)]">{aiLabel}</span>
                </div>
              </button>
            );
          })}
        </div>
      </section>

      <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
        <div className="rounded-ae-xl bg-tonal-surface border border-chrome overflow-hidden">
          <button
            type="button"
            aria-expanded={expandedStep0Panel === 'language'}
            aria-controls="onboarding-language-panel"
            onClick={() => onTogglePanel('language')}
            className="w-full flex items-center justify-between gap-2 px-3.5 py-2.5 text-start hover:bg-tonal-surface-high transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent"
          >
            <span className="inline-flex items-center gap-2 min-w-0">
              <Globe className="w-3.5 h-3.5 text-chrome-secondary shrink-0" />
              <span className="text-caption font-semibold text-chrome truncate">
                {t('onboarding.languageLabel')}
              </span>
            </span>
            <span className="inline-flex items-center gap-1.5 shrink-0">
              <span className="text-caption text-chrome-muted truncate max-w-[120px]">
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

        <div className="rounded-ae-xl bg-tonal-surface border border-chrome overflow-hidden">
          <button
            type="button"
            aria-expanded={expandedStep0Panel === 'theme'}
            aria-controls="onboarding-theme-panel"
            onClick={() => onTogglePanel('theme')}
            className="w-full flex items-center justify-between gap-2 px-3.5 py-2.5 text-start hover:bg-tonal-surface-high transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent"
          >
            <span className="text-caption font-semibold text-chrome truncate">
              {t('onboarding.themeLabel')}
            </span>
            <span className="inline-flex items-center gap-1.5 shrink-0">
              <span className="text-caption text-chrome-muted truncate max-w-[120px]">
                {t(
                  THEME_DEFINITIONS.find((th) => th.id === currentTheme)?.labelKey ??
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
          className="space-y-2.5 rounded-ae-xl bg-tonal-surface border border-chrome p-3.5"
        >
          <h3 className="text-caption font-semibold text-chrome">
            {t('onboarding.languageLabel')}
          </h3>
          <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
            {languages.map((l) => {
              const active = lang === l.code;
              return (
                <button
                  key={l.code}
                  type="button"
                  aria-pressed={active}
                  onClick={() => onSelectLang(l.code)}
                  className={`flex items-center justify-center gap-1.5 py-2 px-2.5 rounded-ae-lg text-caption font-medium transition-colors shadow-ae-rest ${
                    active
                      ? 'bg-tonal-indigo text-[var(--aether-tonal-on-indigo)] font-semibold'
                      : 'bg-tonal-tile hover:bg-tonal-surface text-chrome'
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
          className="space-y-2.5 rounded-ae-xl bg-tonal-surface border border-chrome p-3.5"
        >
          <h3 className="text-caption font-semibold text-chrome">{t('onboarding.themeLabel')}</h3>
          <div className="grid grid-cols-2 sm:grid-cols-4 gap-2.5">
            {THEME_DEFINITIONS.map((th) => {
              const active = currentTheme === th.id;
              const isSystem = th.id === 'system';
              return (
                <button
                  key={th.id}
                  type="button"
                  aria-pressed={active}
                  onClick={() => onSelectTheme(th.id)}
                  className={`flex flex-col gap-1.5 p-2 rounded-ae-lg text-start transition-colors shadow-ae-rest ${
                    active
                      ? 'bg-tonal-tile ring-2 ring-[var(--aether-tonal-indigo)]'
                      : 'bg-tonal-tile hover:bg-tonal-surface'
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
                        active
                          ? 'text-[var(--aether-tonal-indigo)] font-semibold'
                          : 'text-chrome font-medium'
                      }`}
                    >
                      {t(th.labelKey)}
                    </span>
                    {active && (
                      <Check className="w-3 h-3 text-[var(--aether-tonal-teal)] shrink-0" />
                    )}
                  </div>
                </button>
              );
            })}
          </div>
        </section>
      )}
    </>
  );
};

export interface OnboardingLayoutOption {
  id: ChromeStyleMode;
  title: string;
  desc: string;
  tabLayout: 'horizontal' | 'vertical';
}

export const OnboardingStepLayout: React.FC<{
  currentShell: ChromeStyleMode;
  recommendedShell?: ChromeStyleMode;
  activePersonaLabel?: string;
  layoutOptions: OnboardingLayoutOption[];
  onSelectLayout: (layout: ChromeStyleMode, tabLayout: 'horizontal' | 'vertical') => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}> = ({
  currentShell,
  recommendedShell,
  activePersonaLabel,
  layoutOptions,
  onSelectLayout,
  t,
}) => {
  const recommendedOption = recommendedShell
    ? layoutOptions.find((opt) => opt.id === recommendedShell)
    : undefined;

  return (
    <div className="space-y-3">
      {activePersonaLabel && recommendedOption && (
        <div className="flex items-center justify-between gap-2 px-3.5 py-2.5 rounded-ae-lg bg-tonal-surface border border-chrome text-caption text-chrome-secondary">
          <span>
            {t('onboarding.layoutPersonaHint', {
              persona: activePersonaLabel,
              layout: recommendedOption.title,
            })}
          </span>
        </div>
      )}
      <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
        {layoutOptions.map((opt) => {
          const active = currentShell === opt.id;
          const isRecommended = recommendedShell === opt.id && Boolean(activePersonaLabel);
          return (
            <button
              key={opt.id}
              type="button"
              aria-pressed={active}
              onClick={() => onSelectLayout(opt.id, opt.tabLayout)}
              className={`flex flex-col gap-2.5 p-3.5 rounded-ae-lg text-start transition-colors shadow-ae-rest ${
                active
                  ? 'bg-tonal-tile ring-2 ring-[var(--aether-tonal-indigo)] text-chrome'
                  : 'bg-tonal-tile hover:bg-tonal-surface text-chrome'
              }`}
            >
              <div
                aria-hidden="true"
                className="w-full h-20 rounded-ae-md border border-chrome overflow-hidden p-2 flex flex-col gap-1.5"
              >
                {opt.id === 'island' && (
                  <>
                    <div className="h-3 rounded-ae-sm bg-tonal-surface-high flex items-center gap-1 px-1.5">
                      <span className="w-5 h-1.5 rounded-full bg-tonal-indigo" />
                      <span className="flex-1 h-1.5 rounded-full bg-[var(--aether-border-strong)]" />
                    </div>
                    <div className="flex-1 rounded-ae-sm bg-tonal-surface-lowest" />
                  </>
                )}
                {opt.id === 'spatial' && (
                  <div className="flex-1 flex flex-col gap-1.5">
                    <div className="h-2.5 rounded-ae-sm bg-tonal-surface-high flex items-center justify-center px-1.5">
                      <span className="w-10 h-1 rounded-full bg-tonal-indigo" />
                    </div>
                    <div className="flex-1 flex gap-1.5">
                      <div className="w-6 rounded-ae-sm bg-tonal-surface-high p-1 flex flex-col gap-1">
                        <span className="h-1.5 rounded-full bg-tonal-indigo" />
                        <span className="h-1.5 rounded-full bg-[var(--aether-border-strong)]" />
                        <span className="h-1.5 rounded-full bg-[var(--aether-border-strong)]" />
                      </div>
                      <div className="flex-1 rounded-ae-sm bg-tonal-surface-lowest" />
                    </div>
                  </div>
                )}
                {opt.id === 'classic' && (
                  <>
                    <div className="h-2.5 rounded-ae-sm bg-tonal-surface-high flex items-center gap-1 px-1">
                      <span className="w-6 h-1.5 rounded-ae-xs bg-tonal-indigo" />
                      <span className="w-6 h-1.5 rounded-ae-xs bg-[var(--aether-border-strong)]" />
                    </div>
                    <div className="h-2.5 rounded-ae-sm bg-tonal-surface-high px-1 flex items-center">
                      <span className="w-full h-1 rounded-full bg-[var(--aether-border-strong)]" />
                    </div>
                    <div className="flex-1 rounded-ae-sm bg-tonal-surface-lowest" />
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
                  {active && (
                    <Check className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
                  )}
                </div>
                {isRecommended && activePersonaLabel && (
                  <span className="inline-flex items-center px-1.5 py-0.5 rounded-full bg-tonal-teal-soft text-[var(--aether-tonal-on-teal-soft)] text-micro font-medium">
                    {t('onboarding.recommendedForPersona', { persona: activePersonaLabel })}
                  </span>
                )}
                <p className="text-caption text-chrome-muted leading-snug">{opt.desc}</p>
              </div>
            </button>
          );
        })}
      </div>
    </div>
  );
};

export const OnboardingStepImport: React.FC<{
  detectingBrowsers: boolean;
  detectError: boolean;
  detectedBrowsers: DetectedBrowser[];
  importingBrowserId: string | null;
  importedCounts: Record<string, number>;
  importErrors: Record<string, string>;
  onRetryDetect: () => void;
  onImportBrowser: (browser: DetectedBrowser) => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}> = ({
  detectingBrowsers,
  detectError,
  detectedBrowsers,
  importingBrowserId,
  importedCounts,
  importErrors,
  onRetryDetect,
  onImportBrowser,
  t,
}) => (
  <div className="space-y-3">
    {detectingBrowsers ? (
      <div className="py-8 flex items-center justify-center gap-2 text-caption text-chrome-muted">
        <Loader2 className="w-4 h-4 animate-spin motion-reduce:animate-none text-[var(--aether-tonal-indigo)]" />
        <span>{t('importer.detectBtn')}</span>
      </div>
    ) : detectError ? (
      <div
        role="alert"
        className="py-6 px-4 rounded-ae-lg bg-[var(--aether-danger-bg)] border border-status-danger-border text-center space-y-3 shadow-ae-rest"
      >
        <p className="text-caption font-medium text-[var(--aether-danger-fg)]">
          {t('common.actionFailed')}
        </p>
        <button
          type="button"
          onClick={onRetryDetect}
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
                <div className="text-caption text-chrome-muted truncate mt-0.5">
                  {t('importer.bookmarksCount', { count: browser.bookmarkCountEstimate })}
                  {browser.hasHistory
                    ? ` · ${browser.historyCountEstimate} ${t('importer.history')}`
                    : ''}
                </div>
                {hasFailed && (
                  <p role="alert" className="text-caption text-[var(--aether-danger-fg)] mt-1">
                    {isPartial
                      ? `${t('onboarding.importDone', { count: importedCount })} · ${errorMsg}`
                      : errorMsg}
                  </p>
                )}
              </div>

              {isDone ? (
                <span className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-lg bg-tonal-teal-soft text-[var(--aether-tonal-on-teal-soft)] text-caption font-semibold shrink-0">
                  <CheckCircle2 className="w-3.5 h-3.5" />
                  {t('onboarding.importDone', { count: importedCount })}
                </span>
              ) : (
                <button
                  type="button"
                  disabled={busy || importingBrowserId !== null}
                  onClick={() => onImportBrowser(browser)}
                  className="aether-btn-primary px-3.5 py-1.5 text-caption shrink-0"
                >
                  {busy ? (
                    <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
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
);
