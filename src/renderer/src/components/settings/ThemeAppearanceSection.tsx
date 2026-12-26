import React from 'react';
import type { NtpWidgetConfig } from '@shared/types';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { applyAetherModsToDocument } from '../../utils/theme';
import { SectionTitle } from './SettingsPrimitives';
import { SidebarAppsCard } from './ai-import/SidebarAppsCard';
import { ModsManagerCard } from './theme/ModsManagerCard';
import {
  LanguageCard,
  ShellAndLayoutCards,
  formatLanguageSavedToast,
} from './theme/ShellAndLayoutCards';
import { StudioPaletteCard } from './theme/StudioPaletteCard';
import { ThemePresetsCard } from './theme/ThemePresetsCard';
import { WallpaperCard } from './theme/WallpaperCard';
import { useThemeAppearanceController } from './theme/useThemeAppearanceController';

export const ThemeAppearanceSection: React.FC<{
  compact?: boolean;
  ntpWidgets: NtpWidgetConfig;
  onUpdateNtpWidgets: (patch: Partial<NtpWidgetConfig>) => Promise<void>;
  onSettingSaved?: () => void;
}> = ({ compact = false, ntpWidgets, onUpdateNtpWidgets, onSettingSaved }) => {
  const c = useThemeAppearanceController(ntpWidgets, onSettingSaved);

  const getPolarityLabel = (polarity: 'light' | 'dark' | 'system') => {
    if (polarity === 'light') return c.t('settings.themePolarityLight');
    if (polarity === 'dark') return c.t('settings.themePolarityDark');
    return c.t('settings.themePolarityAuto');
  };

  return (
    <>
      <SectionTitle title={c.t('settings.appearance')} desc={c.t('settings.appearanceDesc')} />

      {c.hasWsAppearanceOverride && c.activeWorkspace && (
        <div className="rounded-ae-lg bg-tonal-teal-soft px-4 py-3 text-caption text-tonal-on-teal-soft leading-snug">
          {c.t('settings.workspaceThemeOverrideNotice', { workspace: c.activeWsDisplayName })}
        </div>
      )}

      <LanguageCard
        compact={compact}
        lang={c.lang}
        languages={c.languages}
        onSelectLang={(code, nativeName) => {
          void c
            .setLang(code)
            .then(() => {
              if (c.mountedRef.current) {
                onSettingSaved?.();
                c.showToast(formatLanguageSavedToast(code, nativeName), 'success');
              }
            })
            .catch((err) => {
              logIgnoredError('ThemeAppearanceSection.setLang', err);
              if (c.mountedRef.current) c.showToast(c.t('common.actionFailed'), 'error');
            });
        }}
        t={c.t}
      />

      <ThemePresetsCard
        compact={compact}
        settings={c.settings}
        displayedTheme={c.displayedTheme}
        darkPolarity={c.darkPolarity}
        effectivePreviewAccentId={c.effectivePreviewAccentId}
        effectivePreviewCustomHex={c.effectivePreviewCustomHex}
        ecoReduced={c.ecoReduced}
        highContrast={c.highContrast}
        workspaceTintHex={c.workspaceTintHex}
        isPrivateMode={c.isPrivateMode}
        wsThemeOverride={c.wsThemeOverride || undefined}
        activeWsDisplayName={c.activeWsDisplayName}
        globalAccent={c.globalAccent}
        hexInput={c.hexInput}
        hexError={c.hexError}
        getPolarityLabel={getPolarityLabel}
        onUpdateSetting={c.updateSetting}
        onSelectPresetAccent={c.handleSelectPresetAccent}
        onApplyCustomHex={c.handleApplyCustomHex}
        onHexInputChange={c.setHexInput}
        onHexErrorChange={c.setHexError}
        t={c.t}
      />

      <StudioPaletteCard
        compact={compact}
        theme={c.settings.theme}
        studioPalette={c.studioPalette}
        studioTokens={c.studioTokens}
        grainIntensity={c.grainIntensity}
        getPolarityLabel={getPolarityLabel}
        onUpdateStudioPalette={c.updateStudioPalette}
        onChangeTheme={(theme) => c.updateSetting({ theme })}
        onGrainIntensityChange={c.setGrainIntensity}
        t={c.t}
      />

      <ModsManagerCard
        mods={c.mods}
        safeMode={Boolean(c.settings.safeMode)}
        modName={c.modName}
        modTokenKey={c.modTokenKey}
        modTokenValue={c.modTokenValue}
        onModNameChange={c.setModName}
        onModTokenKeyChange={c.setModTokenKey}
        onModTokenValueChange={c.setModTokenValue}
        onToggleSafeMode={(v) => {
          const prevSafeMode = Boolean(c.settings.safeMode);
          c.updateSetting({ safeMode: v }, () => {
            applyAetherModsToDocument(c.mods, prevSafeMode);
          });
        }}
        onToggleMod={(id, enabled) => void c.handleToggleMod(id, enabled)}
        onRemoveMod={(id) => void c.handleRemoveMod(id)}
        onSaveMod={(mod) => void c.handleSaveMod(mod)}
        onCreateMod={(e) => void c.handleCreateMod(e)}
        t={c.t}
      />

      <ShellAndLayoutCards
        compact={compact}
        settings={c.settings}
        onUpdateSetting={c.updateSetting}
        t={c.t}
      />

      <SidebarAppsCard compact={compact} onSettingSaved={onSettingSaved} />

      <WallpaperCard
        compact={compact}
        highContrast={c.highContrast}
        newTabPage={c.settings.newTabPage}
        ntpWidgets={ntpWidgets}
        ntpBackdrop={c.ntpBackdrop}
        wallpaperInput={c.wallpaperInput}
        wallpaperInvalidAttempt={c.wallpaperInvalidAttempt}
        wallpaperUploadError={c.wallpaperUploadError}
        onWallpaperInputChange={c.setWallpaperInput}
        onWallpaperInvalidAttemptChange={c.setWallpaperInvalidAttempt}
        onWallpaperUploadErrorChange={c.setWallpaperUploadError}
        onSelectBackdrop={c.handleSelectBackdrop}
        onUpdateNtpWidgets={onUpdateNtpWidgets}
        onUpdateSetting={(patch) => c.updateSetting(patch)}
        t={c.t}
      />
    </>
  );
};
