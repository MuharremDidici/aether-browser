import React, { useCallback } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { Bookmark, SearchEngine, Workspace } from '@shared/types';
import { useTabsList } from '../../../store/useBrowserStore';
import { NtpSearchBar } from './NtpSearchBar';
import { useNtpSearch } from './useNtpSearch';

interface NtpSearchContainerProps {
  api: AetherAPI;
  bookmarks: Bookmark[];
  resolvedTabId: string | null;
  activeWorkspaceId: string;
  activeWorkspace: Workspace | null;
  workspaces: Workspace[];
  isPrivateMode: boolean;
  activeEngine: SearchEngine;
  allSearchEngines: SearchEngine[];
  engineMenuOpen: boolean;
  searchPlaceholder: string;
  commandPaletteShortcut: string;
  onEngineMenuOpenChange: (open: boolean | ((prev: boolean) => boolean)) => void;
  onSelectEngine: (engineId: string) => void;
  onOpenCommandPalette: () => void;
  openUrl: (url: string) => void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const NtpSearchContainer: React.FC<NtpSearchContainerProps> = React.memo(
  ({
    api,
    bookmarks,
    resolvedTabId,
    activeWorkspaceId,
    activeWorkspace,
    workspaces,
    isPrivateMode,
    activeEngine,
    allSearchEngines,
    engineMenuOpen,
    searchPlaceholder,
    commandPaletteShortcut,
    onEngineMenuOpenChange,
    onSelectEngine,
    onOpenCommandPalette,
    openUrl,
    showToast,
    t,
  }) => {
    const { tabs } = useTabsList();
    const {
      query,
      setQuery,
      searchFocused,
      setSearchFocused,
      ntpSuggestions,
      safeSelectedIndex,
      setSelectedIndex,
      hasManualSelectionRef,
      workspaceMap,
      executeNtpSuggestion,
      handleSearch,
    } = useNtpSearch({
      api,
      bookmarks,
      tabs,
      resolvedTabId,
      activeWorkspaceId,
      activeWorkspace,
      workspaces,
      activeEngine,
      allSearchEngines,
      openUrl,
      showToast,
      t,
    });

    const handleManualSelection = useCallback(() => {
      hasManualSelectionRef.current = true;
    }, [hasManualSelectionRef]);

    return (
      <NtpSearchBar
        isPrivateMode={isPrivateMode}
        query={query}
        searchFocused={searchFocused}
        activeEngine={activeEngine}
        allSearchEngines={allSearchEngines}
        engineMenuOpen={engineMenuOpen}
        ntpSuggestions={ntpSuggestions}
        safeSelectedIndex={safeSelectedIndex}
        activeWorkspaceId={activeWorkspaceId}
        workspaceMap={workspaceMap}
        searchPlaceholder={searchPlaceholder}
        commandPaletteShortcut={commandPaletteShortcut}
        onQueryChange={setQuery}
        onSearchFocusedChange={setSearchFocused}
        onEngineMenuOpenChange={onEngineMenuOpenChange}
        onSelectEngine={onSelectEngine}
        onSelectedIndexChange={setSelectedIndex}
        onManualSelection={handleManualSelection}
        onSubmit={(e) => void handleSearch(e)}
        onExecuteSuggestion={(item) => void executeNtpSuggestion(item)}
        onOpenCommandPalette={onOpenCommandPalette}
        t={t}
      />
    );
  }
);
NtpSearchContainer.displayName = 'NtpSearchContainer';
