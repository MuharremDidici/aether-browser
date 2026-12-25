// @vitest-environment happy-dom
import React from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS, DEFAULT_TUNNEL_CONFIG } from '../src/shared/constants';
import { validateSettingsPatch } from './helpers/validateSettingsPatch';
import {
  FEATURE_CAPABILITIES_BY_PRESET,
  type PersonaPreset,
  type SplitViewState,
  type Tab,
} from '../src/shared/types';
import { ErrorBoundary } from '../src/renderer/src/components/ErrorBoundary';
import { I18nProvider } from '../src/renderer/src/i18n';
import { SplitViewStage } from '../src/renderer/src/shell/SplitViewStage';
import { ApiContext, SettingsCoreContext } from '../src/renderer/src/store/contexts';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';

function makeTab(id: string): Tab {
  return {
    id,
    url: 'https://example.com',
    title: id,
    favicon: '',
    workspaceId: 'ws-default',
    groupId: null,
    isLoading: false,
    canGoBack: false,
    canGoForward: false,
    isPinned: false,
    isMuted: false,
    isAudible: false,
    isHibernated: false,
    memoryKB: 0,
    cpuPercent: 0,
    lastActiveAt: 1,
    isPrivate: false,
    zoomFactor: 1,
  };
}

const ThrowingChild: React.FC = () => {
  throw new Error('boom');
};

describe('v4.6.0 Wave 1 & Wave 2 regressions', () => {
  afterEach(() => {
    document.documentElement.lang = 'en';
    document.documentElement.dir = 'ltr';
    vi.restoreAllMocks();
  });

  it('defaults torEphemeralPrivate to true', () => {
    expect(DEFAULT_TUNNEL_CONFIG.torEphemeralPrivate).toBe(true);
  });

  it.each([
    ['ar', 'حدث خطأ ما', 'إعادة تحميل الواجهة'],
    ['he', 'משהו השתבש', 'טען ממשק מחדש'],
    ['fa', 'مشکلی پیش آمد', 'بارگذاری مجدد رابط'],
  ])('renders %s localized ErrorBoundary fallback strings', (lang, expectedTitle, expectedReload) => {
    document.documentElement.lang = lang;
    const errSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    try {
      render(
        <ErrorBoundary>
          <ThrowingChild />
        </ErrorBoundary>
      );
      expect(screen.getByText(expectedTitle)).toBeTruthy();
      expect(screen.getByRole('button', { name: expectedReload })).toBeTruthy();
    } finally {
      errSpy.mockRestore();
    }
  });

  it('includes gamer, ai-studio, and custom in PersonaPreset capability map', () => {
    const keys = Object.keys(FEATURE_CAPABILITIES_BY_PRESET) as PersonaPreset[];
    expect(keys).toContain('gamer');
    expect(keys).toContain('ai-studio');
    expect(keys).toContain('custom');
  });

  it('strips __proto__, constructor, and prototype from validateSettingsPatch', () => {
    const raw = JSON.parse(
      '{"theme":"dark","__proto__":{"polluted":true},"constructor":{"bad":1},"prototype":{"bad":2},"shield":{"enabled":true,"__proto__":{"x":1},"constructor":{"y":2},"prototype":{"z":3}}}'
    ) as Record<string, unknown>;
    const sanitized = validateSettingsPatch(raw);
    expect(sanitized).not.toBeNull();
    expect(Object.prototype.hasOwnProperty.call(sanitized!, '__proto__')).toBe(false);
    expect(Object.prototype.hasOwnProperty.call(sanitized!, 'constructor')).toBe(false);
    expect(Object.prototype.hasOwnProperty.call(sanitized!, 'prototype')).toBe(false);
    expect(sanitized!.theme).toBe('dark');

    const shield = sanitized!.shield as Record<string, unknown>;
    expect(Object.prototype.hasOwnProperty.call(shield, '__proto__')).toBe(false);
    expect(Object.prototype.hasOwnProperty.call(shield, 'constructor')).toBe(false);
    expect(Object.prototype.hasOwnProperty.call(shield, 'prototype')).toBe(false);
    expect(shield.enabled).toBe(true);
  });

  it('mirrors SplitViewStage gutter ArrowLeft/ArrowRight and pointer drag math in RTL', () => {
    document.documentElement.dir = 'rtl';
    const api = createPreviewFallbackAPI();
    const setRatioSpy = vi.spyOn(api.splitView, 'setRatio').mockResolvedValue({
      enabled: true,
      layout: 'cols-2',
      leftTabId: 't1',
      rightTabId: 't2',
      ratio: 0.5,
      activePane: 'left',
    });

    const splitView: SplitViewState = {
      enabled: true,
      layout: 'cols-2',
      leftTabId: 't1',
      rightTabId: 't2',
      ratio: 0.5,
      activePane: 'left',
    };
    const vpDiv = document.createElement('div');
    Object.defineProperty(vpDiv, 'getBoundingClientRect', {
      value: () => ({ left: 100, right: 1100, width: 1000, top: 0, bottom: 600, height: 600 }),
    });
    const viewportRef = { current: vpDiv };

    render(
      <ApiContext.Provider value={api}>
        <SettingsCoreContext.Provider
          value={{
            settings: { ...DEFAULT_SETTINGS, language: 'ar' },
            hydrated: true,
            accentId: DEFAULT_SETTINGS.accentId ?? 'indigo',
            setAccentId: () => {},
            customAccentHex: '',
            setCustomAccentHex: () => {},
          }}
        >
          <I18nProvider>
            <SplitViewStage
              edgeToEdge={false}
              useFramedCanvas={false}
              isPrivateMode={false}
              isFullScreen={false}
              isSplitActive={true}
              splitView={splitView}
              activeTab={makeTab('t1')}
              leftSplitTab={makeTab('t1')}
              rightSplitTab={makeTab('t2')}
              showInternalPage={false}
              readerContent={null}
              viewportRef={viewportRef}
              bindViewportRef={() => {}}
            />
          </I18nProvider>
        </SettingsCoreContext.Provider>
      </ApiContext.Provider>
    );

    expect(document.documentElement.dir).toBe('rtl');
    const gutter = screen.getByRole('separator');
    // In RTL, ArrowLeft increases ratio (0.5 - (-0.05) = 0.55) and ArrowRight decreases ratio (0.45)
    fireEvent.keyDown(gutter, { key: 'ArrowLeft' });
    expect(setRatioSpy).toHaveBeenLastCalledWith(0.55);

    fireEvent.keyDown(gutter, { key: 'ArrowRight' });
    expect(setRatioSpy).toHaveBeenLastCalledWith(0.45);

    // In RTL, dragging from right=1100 to clientX=800 gives (1100 - 800) / 1000 = 0.3
    const origRaf = window.requestAnimationFrame;
    const origCancelRaf = window.cancelAnimationFrame;
    window.requestAnimationFrame = (cb) => {
      cb(0);
      return 1;
    };
    window.cancelAnimationFrame = () => {};
    try {
      fireEvent.pointerDown(gutter, { button: 0, pointerId: 1, clientX: 600 });
      fireEvent.pointerMove(window, { pointerId: 1, clientX: 800 });
      fireEvent.pointerUp(window, { pointerId: 1, clientX: 800 });
      expect(setRatioSpy).toHaveBeenLastCalledWith(0.3);
    } finally {
      window.requestAnimationFrame = origRaf;
      window.cancelAnimationFrame = origCancelRaf;
    }
  });
});
