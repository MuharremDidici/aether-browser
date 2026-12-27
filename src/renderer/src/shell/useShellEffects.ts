import { useEffect, useLayoutEffect } from 'react';
import type { ActivePopover, TabContextMenuState } from '../store/useBrowserStore';
import { preloadHotMenus } from './lazyComponents';

export interface UseShellEffectsOptions {
  isFullScreen: boolean;
  isPrivateMode: boolean;
  micaBackdrop: boolean;
  ecoMode?: string;
  setActivePopover: (p: ActivePopover) => void;
  setCommandPaletteOpen: (open: boolean) => void;
  setClearDataModalOpen: (open: boolean) => void;
  setVisualSwitcherOpen: (open: boolean) => void;
  setQrModalOpen: (open: boolean) => void;
  setRegionCaptureOpen: (open: boolean) => void;
  setTabContextMenu: (menu: TabContextMenuState | null) => void;
  setFindBarOpen: (open: boolean) => void;
  setGlassDrawerOpen?: (open: boolean) => void;
  setOmniboxDropdownOpen: (open: boolean) => void;
}

/**
 * Houses shell-level DOM marker synchronization (Mica / Private mode),
 * idle menu preloading, and fullscreen overlay dismissal.
 */
export function useShellEffects({
  isFullScreen,
  isPrivateMode,
  micaBackdrop,
  ecoMode,
  setActivePopover,
  setCommandPaletteOpen,
  setClearDataModalOpen,
  setVisualSwitcherOpen,
  setQrModalOpen,
  setRegionCaptureOpen,
  setTabContextMenu,
  setFindBarOpen,
  setGlassDrawerOpen,
  setOmniboxDropdownOpen,
}: UseShellEffectsOptions): void {
  useEffect(() => {
    if (typeof window === 'undefined') return;
    const onWheel = (event: WheelEvent) => {
      if (event.ctrlKey || event.metaKey) {
        event.preventDefault();
      }
    };
    const onGestureStart = (event: Event) => {
      event.preventDefault();
    };
    window.addEventListener('wheel', onWheel, { passive: false });
    window.addEventListener('gesturestart', onGestureStart, { passive: false });
    return () => {
      window.removeEventListener('wheel', onWheel);
      window.removeEventListener('gesturestart', onGestureStart);
    };
  }, []);

  useEffect(() => {
    if (typeof window === 'undefined' || ecoMode === 'ultra-eco') return;
    return preloadHotMenus({ batchSize: 2, delayMs: 150, initialDelayMs: 450, idleTimeoutMs: 1500 });
  }, [ecoMode]);

  useEffect(() => {
    if (!isFullScreen) return;
    setActivePopover('none');
    setCommandPaletteOpen(false);
    setClearDataModalOpen(false);
    setVisualSwitcherOpen(false);
    setQrModalOpen(false);
    setRegionCaptureOpen(false);
    setTabContextMenu(null);
    setFindBarOpen(false);
    setGlassDrawerOpen?.(false);
    setOmniboxDropdownOpen(false);
  }, [
    isFullScreen,
    setActivePopover,
    setCommandPaletteOpen,
    setClearDataModalOpen,
    setVisualSwitcherOpen,
    setQrModalOpen,
    setRegionCaptureOpen,
    setTabContextMenu,
    setFindBarOpen,
    setGlassDrawerOpen,
    setOmniboxDropdownOpen,
  ]);

  useLayoutEffect(() => {
    if (typeof document === 'undefined' || !document.documentElement) return;
    const root = document.documentElement;
    root.classList.toggle('aether-mica', micaBackdrop);
    return () => {
      root.classList.remove('aether-mica');
    };
  }, [micaBackdrop]);

  // Sync private-mode markers; theme polarity (`dark` class) is owned by SettingsProvider -> applyThemeToDocument.
  useLayoutEffect(() => {
    if (typeof document === 'undefined' || !document.documentElement) return;
    const root = document.documentElement;
    root.classList.toggle('aether-private-mode', isPrivateMode);
    if (isPrivateMode) {
      root.setAttribute('data-private-mode', 'true');
    } else {
      root.removeAttribute('data-private-mode');
    }
    return () => {
      root.classList.remove('aether-private-mode');
      root.removeAttribute('data-private-mode');
    };
  }, [isPrivateMode]);
}
