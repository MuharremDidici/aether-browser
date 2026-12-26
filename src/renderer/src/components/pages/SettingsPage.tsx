import React, { Suspense, lazy, useEffect, useMemo, useRef, useState } from 'react';
import { DEFAULT_NTP_WIDGETS } from '@shared/constants';
import type { NtpWidgetConfig } from '@shared/types';
import { useActiveTab, useApi, useAppUpdate, useSettingsCore, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { fuzzyMatch } from '../../utils/format';
import { ThemeAppearanceSection } from '../settings/ThemeAppearanceSection';
import { SettingsSearchContext } from '../settings/SettingsPrimitives';
import { PageHeader } from '../ui/PageHeader';
import {
  buildSearchableSettings,
  buildSettingsNavItems,
  VALID_SETTINGS_SECTIONS,
  type SettingsSection,
} from './settings/settingsCatalog';
import { SettingsNavSidebar } from './settings/SettingsNavSidebar';
import { SettingsSearchResults } from './settings/SettingsSearchResults';
import { PerformanceSettingsSection } from './settings/PerformanceSettingsSection';
import { SearchSettingsSection } from './settings/SearchSettingsSection';

export type { SettingsSection } from './settings/settingsCatalog';

const TabsNavigationSection = lazy(() =>
  import('../settings/TabsNavigationSection').then((m) => ({
    default: m.TabsNavigationSection,
  }))
);
const PrivacySecuritySection = lazy(() =>
  import('../settings/PrivacySecuritySection').then((m) => ({
    default: m.PrivacySecuritySection,
  }))
);
const StartupSection = lazy(() =>
  import('../settings/StartupUpdaterSection').then((m) => ({
    default: m.StartupSection,
  }))
);
const UpdaterAboutSection = lazy(() =>
  import('../settings/StartupUpdaterSection').then((m) => ({
    default: m.UpdaterAboutSection,
  }))
);
const AiAssistantSection = lazy(() =>
  import('../settings/AiImportSection').then((m) => ({
    default: m.AiAssistantSection,
  }))
);
const BrowserImporterSection = lazy(() =>
  import('../settings/AiImportSection').then((m) => ({
    default: m.BrowserImporterSection,
  }))
);
const ShortcutsSection = lazy(() =>
  import('../settings/ShortcutsSection').then((m) => ({
    default: m.ShortcutsSection,
  }))
);
const SyncSection = lazy(() =>
  import('../settings/SyncSection').then((m) => ({
    default: m.SyncSection,
  }))
);

const SectionFallback: React.FC<{ label: string }> = ({ label }) => (
  <div role="status" aria-live="polite" className="py-12 flex items-center justify-center">
    <div
      aria-hidden="true"
      className="w-5 h-5 rounded-full border-2 border-accent border-t-transparent animate-spin motion-reduce:animate-none"
    />
    <span className="sr-only">{label}</span>
  </div>
);

export const SettingsPage: React.FC<{
  compact?: boolean;
  initialSection?: SettingsSection;
  url?: string;
}> = ({ compact = false, initialSection, url: propUrl }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { updateState } = useAppUpdate();
  const { activeTab } = useActiveTab();
  const { t } = useI18n();

  const ntpWidgets: NtpWidgetConfig = settings.ntpWidgets ?? DEFAULT_NTP_WIDGETS;

  const [section, setSection] = useState<SettingsSection>(initialSection ?? 'appearance');
  const [settingsSearch, setSettingsSearch] = useState('');
  const [focusedSettingLabel, setFocusedSettingLabel] = useState('');
  const [focusSettingSeq, setFocusSettingSeq] = useState(0);
  const [justSaved, setJustSaved] = useState(false);
  const savedTimerRef = useRef<number | null>(null);
  const lastHandledUrlRef = useRef<string | null>(null);
  const contentScrollRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    return () => {
      if (savedTimerRef.current !== null) {
        window.clearTimeout(savedTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    contentScrollRef.current?.scrollTo({ top: 0 });
  }, [section]);

  const flashSaved = () => {
    setJustSaved(true);
    if (savedTimerRef.current !== null) {
      window.clearTimeout(savedTimerRef.current);
    }
    savedTimerRef.current = window.setTimeout(() => {
      setJustSaved(false);
      savedTimerRef.current = null;
    }, 1800);
  };

  useEffect(() => {
    if (initialSection) {
      setSection(initialSection);
    }
  }, [initialSection]);

  // Also react if the active tab or routed URL navigates to aether://settings?section=...
  useEffect(() => {
    const rawUrl = propUrl ?? (!compact ? activeTab?.url : undefined);
    if (!rawUrl) return;
    const navKey = `${rawUrl}::${activeTab?.id ?? ''}::${activeTab?.lastActiveAt ?? ''}`;
    if (lastHandledUrlRef.current === navKey) return;
    if (!rawUrl.toLowerCase().startsWith('aether://settings')) return;
    lastHandledUrlRef.current = navKey;
    const qIdx = rawUrl.indexOf('?');
    if (qIdx === -1) return;
    const params = new URLSearchParams(rawUrl.slice(qIdx + 1).split('#')[0]);
    const sec = params.get('section') as SettingsSection | null;
    if (sec && VALID_SETTINGS_SECTIONS.has(sec)) {
      setSection(sec);
    }
  }, [propUrl, activeTab?.url, activeTab?.id, activeTab?.lastActiveAt, compact]);

  const runSettingUpdate = async (action: () => Promise<unknown>) => {
    try {
      await action();
      flashSaved();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleUpdateNtpWidgets = async (patch: Partial<NtpWidgetConfig>) => {
    await runSettingUpdate(() =>
      api.settings.update({
        ntpWidgets: { ...ntpWidgets, ...patch },
      })
    );
  };

  const navItems = useMemo(() => buildSettingsNavItems(t), [t]);
  const searchableSettings = useMemo(() => buildSearchableSettings(t), [t]);

  const navLabelMap = useMemo(() => {
    const map = new Map<SettingsSection, string>();
    for (const item of navItems) map.set(item.id, item.label);
    return map;
  }, [navItems]);

  const matchedSettings = useMemo(() => {
    const q = settingsSearch.trim();
    if (!q) return [];
    const qLower = q.toLowerCase();
    return searchableSettings
      .map((entry) => {
        const sectionLabel = navLabelMap.get(entry.section) ?? '';
        const exactBonus = entry.label.toLowerCase().includes(qLower)
          ? 200
          : entry.description.toLowerCase().includes(qLower)
            ? 120
            : entry.keywords.toLowerCase().includes(qLower)
              ? 90
              : 0;
        const fuzzy = Math.max(
          fuzzyMatch(q, entry.label) * 3,
          fuzzyMatch(q, entry.description) * 1.5,
          fuzzyMatch(q, entry.keywords),
          fuzzyMatch(q, sectionLabel)
        );
        return { entry, score: exactBonus + fuzzy };
      })
      .filter((x) => x.score > 0)
      .sort((a, b) => b.score - a.score)
      .map((x) => x.entry);
  }, [searchableSettings, settingsSearch, navLabelMap]);

  const sectionMatchCounts = useMemo(() => {
    const counts = new Map<SettingsSection, number>();
    for (const item of matchedSettings) {
      counts.set(item.section, (counts.get(item.section) ?? 0) + 1);
    }
    return counts;
  }, [matchedSettings]);

  const filteredNavItems = useMemo(() => {
    const q = settingsSearch.trim();
    if (!q) return navItems;
    return navItems
      .map((item) => ({
        item,
        score: Math.max(
          fuzzyMatch(q, item.label) * 2,
          fuzzyMatch(q, item.keywords),
          (sectionMatchCounts.get(item.id) ?? 0) * 50
        ),
      }))
      .filter((entry) => entry.score > 0)
      .sort((a, b) => b.score - a.score)
      .map((entry) => entry.item);
  }, [navItems, settingsSearch, sectionMatchCounts]);

  const jumpToSettingMatch = (targetSection: SettingsSection, targetLabel: string) => {
    lastHandledUrlRef.current = null;
    setSection(targetSection);
    setFocusedSettingLabel(targetLabel);
    setFocusSettingSeq((seq) => seq + 1);
  };

  // When searching, auto-focus the top matching section if current section is filtered out
  useEffect(() => {
    if (!settingsSearch.trim()) {
      setFocusedSettingLabel('');
      return;
    }
    if (filteredNavItems.length > 0 && !filteredNavItems.some((item) => item.id === section)) {
      const first = filteredNavItems[0];
      if (first) setSection(first.id);
    }
  }, [settingsSearch, filteredNavItems, section]);

  const settingsSearchCtxValue = useMemo(
    () => ({
      query: settingsSearch,
      focusedLabel: focusedSettingLabel,
      focusSeq: focusSettingSeq,
    }),
    [settingsSearch, focusedSettingLabel, focusSettingSeq]
  );

  const hasPendingUpdate =
    updateState.status === 'available' || updateState.status === 'ready';
  const activeNavItem = navItems.find((item) => item.id === section) ?? navItems[0]!;

  return (
    <div
      className={`h-full flex bg-tonal-surface-lowest text-chrome overflow-hidden ${
        compact ? 'flex-col' : 'flex-col md:flex-row'
      }`}
    >
      <a
        href="#settings-main-content"
        className="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:start-2 focus:z-toast focus:px-3 focus:py-1.5 focus:rounded-ae-lg focus:bg-tonal-indigo focus:text-tonal-on-indigo focus:text-caption focus:font-semibold focus:shadow-ae-raised"
      >
        {t('common.skipToContent')}
      </a>
      <SettingsNavSidebar
        compact={compact}
        section={section}
        settingsSearch={settingsSearch}
        justSaved={justSaved}
        hasPendingUpdate={hasPendingUpdate}
        filteredNavItems={filteredNavItems}
        matchedSettings={matchedSettings}
        sectionMatchCounts={sectionMatchCounts}
        onSearchChange={setSettingsSearch}
        onJumpToMatch={jumpToSettingMatch}
        onSelectSection={(nextSection) => {
          lastHandledUrlRef.current = null;
          setSection(nextSection);
        }}
      />

      {/* Main Content (Responsive content column) */}
      <div
        id="settings-main-content"
        tabIndex={-1}
        ref={contentScrollRef}
        className={`flex-1 overflow-y-auto focus:outline-none ${compact ? 'p-3' : 'px-5 py-5 sm:px-7 sm:py-6'}`}
      >
        <SettingsSearchContext.Provider value={settingsSearchCtxValue}>
          <div className="max-w-[920px] mx-auto space-y-5 pb-8">
            <PageHeader
              compact={compact}
              icon={activeNavItem.icon}
              title={activeNavItem.label}
              className="pb-1 border-b border-chrome"
            />
            {settingsSearch.trim().length > 0 && (
              <SettingsSearchResults
                matchedSettings={matchedSettings}
                section={section}
                focusedSettingLabel={focusedSettingLabel}
                navLabelMap={navLabelMap}
                onClear={() => setSettingsSearch('')}
                onJumpToMatch={jumpToSettingMatch}
              />
            )}
            {section === 'appearance' && (
              <ThemeAppearanceSection
                compact={compact}
                ntpWidgets={ntpWidgets}
                onUpdateNtpWidgets={handleUpdateNtpWidgets}
                onSettingSaved={flashSaved}
              />
            )}

            {section === 'tabs' && (
              <Suspense fallback={<SectionFallback label={t('common.loading')} />}>
                <TabsNavigationSection compact={compact} onSettingSaved={flashSaved} />
              </Suspense>
            )}

            {section === 'performance' && (
              <PerformanceSettingsSection compact={compact} onRunUpdate={runSettingUpdate} />
            )}

            {section === 'privacy' && (
              <Suspense fallback={<SectionFallback label={t('common.loading')} />}>
                <PrivacySecuritySection compact={compact} onSettingSaved={flashSaved} />
              </Suspense>
            )}

            {section === 'search' && (
              <SearchSettingsSection
                compact={compact}
                onRunUpdate={runSettingUpdate}
                onSettingSaved={flashSaved}
              />
            )}

            {section === 'ai' && (
              <Suspense fallback={<SectionFallback label={t('common.loading')} />}>
                <AiAssistantSection compact={compact} onSettingSaved={flashSaved} />
              </Suspense>
            )}

            {section === 'sync' && (
              <Suspense fallback={<SectionFallback label={t('common.loading')} />}>
                <SyncSection compact={compact} onSettingSaved={flashSaved} />
              </Suspense>
            )}

            {section === 'import' && (
              <Suspense fallback={<SectionFallback label={t('common.loading')} />}>
                <BrowserImporterSection />
              </Suspense>
            )}

            {section === 'startup' && (
              <Suspense fallback={<SectionFallback label={t('common.loading')} />}>
                <StartupSection compact={compact} onSettingSaved={flashSaved} />
              </Suspense>
            )}

            {section === 'shortcuts' && (
              <Suspense fallback={<SectionFallback label={t('common.loading')} />}>
                <ShortcutsSection onSettingSaved={flashSaved} />
              </Suspense>
            )}

            {section === 'about' && (
              <Suspense fallback={<SectionFallback label={t('common.loading')} />}>
                <UpdaterAboutSection onSettingSaved={flashSaved} />
              </Suspense>
            )}
          </div>
        </SettingsSearchContext.Provider>
      </div>
    </div>
  );
};
