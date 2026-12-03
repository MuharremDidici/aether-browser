import React, { Suspense, lazy, useEffect, useState } from 'react';
import {
  Activity,
  Bot,
  Cpu,
  HardDriveDownload,
  Info,
  Keyboard,
  Palette,
  Plus,
  Power,
  Search,
  Settings,
  Shield,
  Trash2,
} from 'lucide-react';
import { DEFAULT_NTP_WIDGETS, SEARCH_ENGINES } from '@shared/constants';
import type {
  BrowserSettings,
  CustomSearchEngine,
  EcoMode,
  NtpWidgetConfig,
} from '@shared/types';
import {
  useAppUpdate,
  useSettings,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { ToggleSwitch } from '../ToggleSwitch';
import { ThemeAppearanceSection } from '../settings/ThemeAppearanceSection';
import { SectionTitle, SettingCard, SettingRow } from '../settings/SettingsPrimitives';

const PrivacySecuritySection = lazy(() =>
  import('../settings/PrivacySecuritySection').then((m) => ({
    default: m.PrivacySecuritySection,
  })),
);
const StartupSection = lazy(() =>
  import('../settings/StartupUpdaterSection').then((m) => ({
    default: m.StartupSection,
  })),
);
const UpdaterAboutSection = lazy(() =>
  import('../settings/StartupUpdaterSection').then((m) => ({
    default: m.UpdaterAboutSection,
  })),
);
const AiAssistantSection = lazy(() =>
  import('../settings/AiImportSection').then((m) => ({
    default: m.AiAssistantSection,
  })),
);
const BrowserImporterSection = lazy(() =>
  import('../settings/AiImportSection').then((m) => ({
    default: m.BrowserImporterSection,
  })),
);
const ShortcutsSection = lazy(() =>
  import('../settings/ShortcutsSection').then((m) => ({
    default: m.ShortcutsSection,
  })),
);

const SectionFallback: React.FC = () => (
  <div className="py-12 flex items-center justify-center">
    <div className="w-5 h-5 rounded-full border-2 border-[var(--aether-accent)] border-t-transparent animate-spin" />
  </div>
);

export type SettingsSection =
  | 'appearance'
  | 'performance'
  | 'privacy'
  | 'search'
  | 'ai'
  | 'import'
  | 'startup'
  | 'shortcuts'
  | 'about';

export const SettingsPage: React.FC<{
  compact?: boolean;
  initialSection?: SettingsSection;
}> = ({ compact = false, initialSection }) => {
  const { api, settings } = useSettings();
  const { showToast } = useToast();
  const { updateState } = useAppUpdate();
  const { openInternalPage } = useTabsCore();
  const { t } = useI18n();

  const customEngines: CustomSearchEngine[] = settings.customSearchEngines ?? [];
  const ntpWidgets: NtpWidgetConfig = settings.ntpWidgets ?? DEFAULT_NTP_WIDGETS;

  const [section, setSection] = useState<SettingsSection>(initialSection ?? 'appearance');
  const [engName, setEngName] = useState('');
  const [engKeyword, setEngKeyword] = useState('');
  const [engUrl, setEngUrl] = useState('');

  useEffect(() => {
    if (initialSection) {
      setSection(initialSection);
    }
  }, [initialSection]);

  const runSettingUpdate = async (action: () => Promise<unknown>) => {
    try {
      await action();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleUpdateNtpWidgets = async (patch: Partial<NtpWidgetConfig>) => {
    await runSettingUpdate(() =>
      api.settings.update({
        ntpWidgets: { ...ntpWidgets, ...patch },
      }),
    );
  };

  const navItems: { id: SettingsSection; label: string; icon: React.ReactNode }[] = [
    { id: 'appearance', label: t('settings.appearance'), icon: <Palette className="w-4 h-4" /> },
    { id: 'performance', label: t('settings.performance'), icon: <Cpu className="w-4 h-4" /> },
    { id: 'privacy', label: t('settings.privacy'), icon: <Shield className="w-4 h-4" /> },
    { id: 'search', label: t('settings.search'), icon: <Search className="w-4 h-4" /> },
    { id: 'ai', label: t('ai.title'), icon: <Bot className="w-4 h-4" /> },
    { id: 'import', label: t('importer.title'), icon: <HardDriveDownload className="w-4 h-4" /> },
    { id: 'startup', label: t('settings.startup'), icon: <Power className="w-4 h-4" /> },
    { id: 'shortcuts', label: t('settings.shortcuts'), icon: <Keyboard className="w-4 h-4" /> },
    { id: 'about', label: t('settings.about'), icon: <Info className="w-4 h-4" /> },
  ];

  const hasPendingUpdate =
    updateState.status === 'available' || updateState.status === 'ready';

  const ecoModeLabels: Record<EcoMode, string> = {
    performance: t('eco.performance'),
    balanced: t('eco.balanced'),
    eco: t('eco.eco'),
    'ultra-eco': t('eco.ultraEco'),
  };

  const handleAddCustomEngine = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = engName.trim();
    const keyword = engKeyword.trim().replace(/^!/, '');
    const searchUrl = engUrl.trim();
    if (!name || !keyword || !searchUrl) return;
    if (!/^https?:\/\/.+$/i.test(searchUrl) || !searchUrl.includes('{query}')) {
      showToast(t('settings.invalidSearchUrl'), 'error');
      return;
    }
    const next: CustomSearchEngine[] = [
      ...customEngines,
      { id: `custom-${Date.now()}`, name, keyword, searchUrl },
    ];
    try {
      await api.settings.update({
        customSearchEngines: next,
      } as Partial<BrowserSettings>);
      setEngName('');
      setEngKeyword('');
      setEngUrl('');
      showToast(`${t('settings.addSearchEngine')}: ${name}`, 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleDeleteCustomEngine = async (id: string) => {
    const next = customEngines.filter((c) => c.id !== id);
    const patch: Partial<BrowserSettings> = { customSearchEngines: next };
    if (settings.defaultSearchEngineId === id) {
      patch.defaultSearchEngineId = SEARCH_ENGINES[0].id;
    }
    await runSettingUpdate(() => api.settings.update(patch));
  };

  return (
    <div
      className={`h-full flex bg-chrome-bg text-chrome overflow-hidden ${compact ? 'flex-col' : ''}`}
    >
      {/* Left Settings Nav */}
      <nav
        className={`${
          compact
            ? 'flex items-center gap-1 p-2 border-b border-chrome overflow-x-auto no-scrollbar shrink-0'
            : 'w-[17.5rem] p-4 border-r border-chrome space-y-1 shrink-0 overflow-y-auto'
        }`}
      >
        {!compact && (
          <div className="flex items-center gap-2 px-2 pb-3 mb-2 border-b border-chrome">
            <Settings className="w-5 h-5 text-accent" />
            <span className="text-[15px] font-bold">{t('settings.title')}</span>
          </div>
        )}
        {navItems.map((item) => (
          <button
            key={item.id}
            type="button"
            onClick={() => setSection(item.id)}
            className={`flex items-center gap-2.5 px-3 py-2 rounded-xl text-[12px] font-medium shrink-0 transition-colors ${
              compact ? 'whitespace-nowrap' : 'w-full text-left'
            } ${
              section === item.id
                ? 'bg-accent-soft text-accent'
                : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
            }`}
          >
            <span className="shrink-0">{item.icon}</span>
            <span className={compact ? '' : 'flex-1 whitespace-normal leading-snug'}>
              {item.label}
            </span>
            {item.id === 'about' && hasPendingUpdate && (
              <span className="w-2 h-2 rounded-full bg-accent shrink-0" />
            )}
          </button>
        ))}
      </nav>

      {/* Main Content */}
      <div className="flex-1 overflow-y-auto p-6">
        <div className="max-w-2xl space-y-6">
          {section === 'appearance' && (
            <ThemeAppearanceSection
              ntpWidgets={ntpWidgets}
              onUpdateNtpWidgets={handleUpdateNtpWidgets}
            />
          )}

          {section === 'performance' && (
            <>
              <SectionTitle title={t('settings.performance')} desc={t('settings.perfDesc')} />

              <SettingCard title={t('limiter.title')}>
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div className="text-[12px] text-chrome-muted">{t('limiter.subtitle')}</div>
                  <button
                    type="button"
                    onClick={() => openInternalPage('performance')}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90"
                  >
                    <Activity className="w-3.5 h-3.5" />
                    {t('eco.openTaskManager')}
                  </button>
                </div>
              </SettingCard>

              <SettingCard title={t('settings.activeEcoProfile')}>
                <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                  {(['performance', 'balanced', 'eco', 'ultra-eco'] as EcoMode[]).map((m) => (
                    <button
                      key={m}
                      type="button"
                      onClick={() => void runSettingUpdate(() => api.performance.setEcoMode(m))}
                      className={`py-2 px-3 rounded-xl border text-[12px] font-medium ${
                        settings.eco.mode === m
                          ? 'border-accent bg-accent-soft text-accent'
                          : 'border-chrome bg-chrome-bg hover:bg-chrome-hover'
                      }`}
                    >
                      {ecoModeLabels[m]}
                    </button>
                  ))}
                </div>
              </SettingCard>

              <SettingCard title={t('settings.fineGovernance')}>
                <SettingRow label={t('settings.hibernateAfter')}>
                  <select
                    aria-label={t('settings.hibernateAfter')}
                    value={settings.eco.hibernateAfterMinutes}
                    onChange={(e) =>
                      void runSettingUpdate(() =>
                        api.performance.updateEcoPolicy({
                          hibernateAfterMinutes: Number(e.target.value),
                        }),
                      )
                    }
                    className="px-2.5 py-1 rounded-lg bg-chrome-bg border border-chrome text-[12px]"
                  >
                    <option value={0}>{t('common.never')}</option>
                    <option value={2}>2 {t('common.min')}</option>
                    <option value={5}>5 {t('common.min')}</option>
                    <option value={15}>15 {t('common.min')}</option>
                    <option value={30}>30 {t('common.min')}</option>
                    <option value={60}>60 {t('common.min')}</option>
                  </select>
                </SettingRow>
                <SettingRow label={t('perf.throttleBg')}>
                  <ToggleSwitch
                    ariaLabel={t('perf.throttleBg')}
                    checked={settings.eco.throttleBackgroundTabs}
                    onChange={(v) =>
                      void runSettingUpdate(() =>
                        api.performance.updateEcoPolicy({ throttleBackgroundTabs: v }),
                      )
                    }
                  />
                </SettingRow>
                <SettingRow label={t('perf.blockHeavyMedia')}>
                  <ToggleSwitch
                    ariaLabel={t('perf.blockHeavyMedia')}
                    checked={settings.eco.blockHeavyMedia}
                    onChange={(v) =>
                      void runSettingUpdate(() =>
                        api.performance.updateEcoPolicy({ blockHeavyMedia: v }),
                      )
                    }
                  />
                </SettingRow>
                <SettingRow label={t('perf.aggressiveGc')}>
                  <ToggleSwitch
                    ariaLabel={t('perf.aggressiveGc')}
                    checked={settings.eco.aggressiveGc}
                    onChange={(v) =>
                      void runSettingUpdate(() =>
                        api.performance.updateEcoPolicy({ aggressiveGc: v }),
                      )
                    }
                  />
                </SettingRow>
                <div className="flex items-center justify-between gap-4 py-1 text-[13px]">
                  <span className="flex items-center gap-2 flex-wrap">
                    <span>{t('settings.hwAccel')}</span>
                    <span className="px-1.5 py-0.5 rounded bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-[10px] font-semibold">
                      {t('settings.restartRequired')}
                    </span>
                  </span>
                  <ToggleSwitch
                    ariaLabel={t('settings.hwAccel')}
                    checked={settings.eco.hardwareAcceleration}
                    onChange={(v) =>
                      void runSettingUpdate(() =>
                        api.performance.updateEcoPolicy({ hardwareAcceleration: v }),
                      )
                    }
                  />
                </div>
                <SettingRow label={t('settings.suspendMedia')}>
                  <ToggleSwitch
                    ariaLabel={t('settings.suspendMedia')}
                    checked={settings.eco.suspendAudiolessBackgroundMedia}
                    onChange={(v) =>
                      void runSettingUpdate(() =>
                        api.performance.updateEcoPolicy({
                          suspendAudiolessBackgroundMedia: v,
                        }),
                      )
                    }
                  />
                </SettingRow>
              </SettingCard>
            </>
          )}

          {section === 'privacy' && (
            <Suspense fallback={<SectionFallback />}>
              <PrivacySecuritySection />
            </Suspense>
          )}

          {section === 'search' && (
            <>
              <SectionTitle title={t('settings.search')} desc={t('settings.searchDesc')} />
              <SettingCard title={t('settings.defaultSearch')}>
                <div className="space-y-2">
                  {[...SEARCH_ENGINES, ...customEngines].map((engine) => {
                    const isCustom = customEngines.some((c) => c.id === engine.id);
                    return (
                      <div
                        key={engine.id}
                        role="button"
                        tabIndex={0}
                        onClick={() =>
                          void runSettingUpdate(() =>
                            api.settings.update({ defaultSearchEngineId: engine.id }),
                          )
                        }
                        onKeyDown={(e) => {
                          if (e.key === 'Enter' || e.key === ' ') {
                            if (e.target !== e.currentTarget) return;
                            e.preventDefault();
                            void runSettingUpdate(() =>
                              api.settings.update({ defaultSearchEngineId: engine.id }),
                            );
                          }
                        }}
                        className={`w-full flex items-center justify-between gap-2 px-3.5 py-2.5 rounded-xl border text-left cursor-pointer ${
                          settings.defaultSearchEngineId === engine.id
                            ? 'border-accent bg-accent-soft'
                            : 'border-chrome bg-chrome-bg hover:bg-chrome-hover'
                        }`}
                      >
                        <div className="min-w-0 flex-1">
                          <div className="text-[13px] font-semibold truncate">{engine.name}</div>
                          <div className="text-[11px] text-chrome-muted truncate">
                            {engine.searchUrl}
                          </div>
                        </div>
                        <span className="text-[11px] font-mono px-2 py-0.5 rounded bg-chrome-surface border border-chrome shrink-0">
                          !{engine.keyword}
                        </span>
                        {isCustom && (
                          <button
                            type="button"
                            aria-label={`${t('common.delete')} ${engine.name}`}
                            onClick={(e) => {
                              e.stopPropagation();
                              handleDeleteCustomEngine(engine.id);
                            }}
                            className="p-1 rounded hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)] shrink-0"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        )}
                      </div>
                    );
                  })}
                </div>
              </SettingCard>

              <SettingCard title={t('settings.customSearch')}>
                <form onSubmit={handleAddCustomEngine} className="space-y-2">
                  <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
                    <input
                      required
                      value={engName}
                      onChange={(e) => setEngName(e.target.value)}
                      placeholder="Perplexity"
                      className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                    />
                    <input
                      required
                      value={engKeyword}
                      onChange={(e) => setEngKeyword(e.target.value)}
                      placeholder="px"
                      className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                    />
                    <input
                      required
                      value={engUrl}
                      onChange={(e) => setEngUrl(e.target.value)}
                      placeholder="https://...?q={query}"
                      className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                    />
                  </div>
                  <button
                    type="submit"
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[12px] font-medium"
                  >
                    <Plus className="w-3.5 h-3.5" />
                    {t('settings.addSearchEngine')}
                  </button>
                </form>
              </SettingCard>
            </>
          )}

          {section === 'ai' && (
            <Suspense fallback={<SectionFallback />}>
              <AiAssistantSection />
            </Suspense>
          )}

          {section === 'import' && (
            <Suspense fallback={<SectionFallback />}>
              <BrowserImporterSection />
            </Suspense>
          )}

          {section === 'startup' && (
            <Suspense fallback={<SectionFallback />}>
              <StartupSection />
            </Suspense>
          )}

          {section === 'shortcuts' && (
            <Suspense fallback={<SectionFallback />}>
              <ShortcutsSection />
            </Suspense>
          )}

          {section === 'about' && (
            <Suspense fallback={<SectionFallback />}>
              <UpdaterAboutSection />
            </Suspense>
          )}
        </div>
      </div>
    </div>
  );
};
