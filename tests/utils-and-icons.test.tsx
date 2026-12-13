import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import type { Tab } from '@shared/types';
import { isDirectUrlOrBang } from '../src/renderer/src/components/pages/newtab/ntpTypes';
import { buildLocalMediaSessions } from '../src/renderer/src/components/popovers/mediaUtils';
import {
  MIN_MASTER_PASSWORD_LENGTH,
  formatTotpDisplay,
  normalizeTimestampMs,
  scorePasswordStrength,
} from '../src/renderer/src/components/vault/vaultUtils';
import {
  registerNativeClipboardBridge,
  scrubClipboardIfUnchanged,
} from '../src/renderer/src/utils/clipboard';
import { renderDownloadFileIcon } from '../src/renderer/src/utils/downloadIcons';
import { createNotesSaveController, parseNotesPayload } from '../src/renderer/src/utils/notesUtils';

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
    url: 'https://example.com',
    title: 'Example',
    favicon: '',
    isLoading: false,
    canGoBack: false,
    canGoForward: false,
    isPinned: false,
    isMuted: false,
    isAudible: false,
    isHibernated: false,
    groupId: null,
    workspaceId: 'ws-default',
    memoryKB: 1024,
    cpuPercent: 0,
    lastActiveAt: 1_700_000_000_000,
    isPrivate: false,
    zoomFactor: 1,
    ...overrides,
  };
}

describe('mediaUtils.buildLocalMediaSessions', () => {
  it('filters to audible, muted, or paused tabs and falls back empty title to url', () => {
    const tabs: Tab[] = [
      makeTab({ id: 'silent', title: 'Static Page', isAudible: false, isMuted: false }),
      makeTab({
        id: 'audible',
        title: 'Lo-Fi Radio',
        url: 'https://radio.example',
        favicon: 'https://radio.example/fav.ico',
        isAudible: true,
        workspaceId: 'ws-work',
      }),
      makeTab({
        id: 'muted-no-title',
        title: '',
        url: 'https://video.example/watch',
        isMuted: true,
        mediaPaused: true,
      }),
    ];

    const sessions = buildLocalMediaSessions(tabs);
    expect(sessions).toHaveLength(2);
    expect(sessions[0]).toEqual({
      tabId: 'audible',
      title: 'Lo-Fi Radio',
      url: 'https://radio.example',
      favicon: 'https://radio.example/fav.ico',
      isAudible: true,
      isMuted: false,
      isPaused: false,
      workspaceId: 'ws-work',
    });
    expect(sessions[1]).toEqual({
      tabId: 'muted-no-title',
      title: 'https://video.example/watch',
      url: 'https://video.example/watch',
      favicon: '',
      isAudible: false,
      isMuted: true,
      isPaused: true,
      workspaceId: 'ws-default',
    });
  });
});

describe('vaultUtils', () => {
  it('normalizes Unix seconds and milliseconds timestamps safely', () => {
    expect(normalizeTimestampMs(null)).toBe(0);
    expect(normalizeTimestampMs(undefined)).toBe(0);
    expect(normalizeTimestampMs(0)).toBe(0);
    expect(normalizeTimestampMs(Number.NaN)).toBe(0);
    expect(normalizeTimestampMs(Number.POSITIVE_INFINITY)).toBe(0);

    expect(normalizeTimestampMs(1_700_000_000)).toBe(1_700_000_000_000);
    expect(normalizeTimestampMs(1_700_000_000_123)).toBe(1_700_000_000_123);
  });

  it('scores password strength across empty, short, partial, and strong passwords', () => {
    expect(MIN_MASTER_PASSWORD_LENGTH).toBe(10);
    expect(scorePasswordStrength('')).toEqual({ level: 0, bits: 0 });

    const shortMixed = scorePasswordStrength('Ab1!xyz');
    expect(shortMixed.level).toBe(1);
    expect(shortMixed.bits).toBeGreaterThan(0);

    const tenLower = scorePasswordStrength('abcdefghij');
    expect(tenLower.level).toBe(1);

    const tenMixedWithDigit = scorePasswordStrength('Abcdefgh12');
    expect(tenMixedWithDigit.level).toBe(3);

    const strong = scorePasswordStrength('Correct!Horse99#Battery');
    expect(strong.level).toBe(4);
    expect(strong.bits).toBeGreaterThan(100);
  });

  it('formats 6-digit TOTP codes with midpoint space and strips whitespace', () => {
    expect(formatTotpDisplay('123456')).toBe('123 456');
    expect(formatTotpDisplay(' 65 43 21 ')).toBe('654 321');
    expect(formatTotpDisplay('12345678')).toBe('12345678');
  });
});

describe('downloadIcons.renderDownloadFileIcon', () => {
  it('renders distinct badge and bare icon variants across all 7 file categories', () => {
    const cases: Array<{ filename: string; mime: string; expectedClass: string }> = [
      { filename: 'photo.webp', mime: 'image/webp', expectedClass: 'var(--aether-info-' },
      { filename: 'clip.mkv', mime: 'video/x-matroska', expectedClass: 'text-accent' },
      { filename: 'track.flac', mime: 'audio/flac', expectedClass: 'var(--aether-success-' },
      { filename: 'bundle.7z', mime: 'application/x-7z-compressed', expectedClass: 'var(--aether-warning-' },
      { filename: 'main.rs', mime: 'text/plain', expectedClass: 'text-accent' },
      { filename: 'report.pdf', mime: 'application/pdf', expectedClass: 'text-chrome-secondary' },
      { filename: 'installer.exe', mime: 'application/octet-stream', expectedClass: 'text-chrome-muted' },
    ];

    for (const c of cases) {
      const badgeHtml = renderToStaticMarkup(
        React.createElement(React.Fragment, null, renderDownloadFileIcon(c.filename, c.mime))
      );
      expect(badgeHtml).toContain('rounded-xl');
      expect(badgeHtml).toContain('<svg');
      expect(badgeHtml).toContain(c.expectedClass);

      const iconHtml = renderToStaticMarkup(
        React.createElement(
          React.Fragment,
          null,
          renderDownloadFileIcon(c.filename, c.mime, 'icon')
        )
      );
      expect(iconHtml).not.toContain('rounded-xl');
      expect(iconHtml).toContain('<svg');
      expect(iconHtml).toContain(c.expectedClass);
    }
  });
});

describe('Regression fixes: notesUtils, clipboard, ntpTypes', () => {
  it('notesUtils.parseNotesPayload returns an empty note when V2 envelope has 0 valid entries', () => {
    const emptyV2 = JSON.stringify({
      __aetherNotesV2: true,
      notes: [
        { id: '__proto__', title: 'Bad', content: 'x', updatedAt: 1 },
        { id: '', title: 'EmptyId', content: 'y', updatedAt: 2 },
      ],
    });
    const parsed = parseNotesPayload(emptyV2);
    expect(parsed.notes).toHaveLength(1);
    expect(parsed.notes[0]?.id).toBe('note-1');
    expect(parsed.notes[0]?.content).toBe('');
    expect(parsed.activeId).toBe('note-1');
  });

  it('notesUtils.createNotesSaveController serializes flushes and preserves pendingPayload on error', async () => {
    let shouldFail = true;
    const savedPayloads: string[] = [];
    const errors: unknown[] = [];
    let savedCount = 0;

    let releaseFirst!: () => void;
    const firstGate = new Promise<void>((resolve) => {
      releaseFirst = resolve;
    });
    let callNum = 0;

    const controller = createNotesSaveController(
      async (serialized) => {
        callNum += 1;
        if (callNum === 1) {
          await firstGate;
        }
        if (shouldFail) {
          throw new Error('disk busy');
        }
        savedPayloads.push(serialized);
      },
      () => {
        savedCount += 1;
      },
      (err) => {
        errors.push(err);
      }
    );

    controller.schedule('payload-1', 10_000);
    const flush1 = controller.flush();
    // Schedule a newer payload while flush1 is in flight
    controller.schedule('payload-2', 10_000);
    const flush2 = controller.flush();

    releaseFirst();
    await Promise.all([flush1, flush2]);

    // Both serialized flushes failed -> error captured twice, latest payload-2 preserved for retry
    expect(errors).toHaveLength(2);
    expect(savedCount).toBe(0);

    // Next flush with failing disabled succeeds
    shouldFail = false;
    await controller.flush();
    expect(savedPayloads).toEqual(['payload-2']);
    expect(savedCount).toBe(1);

    // Also verify single failed payload is retained across retry without overwriting
    shouldFail = true;
    controller.schedule('payload-3', 10_000);
    await controller.flush();
    expect(errors).toHaveLength(3);
    shouldFail = false;
    await controller.flush();
    expect(savedPayloads).toEqual(['payload-2', 'payload-3']);
    expect(savedCount).toBe(2);
  });

  it('clipboard.scrubClipboardIfUnchanged aborts safely when navigator.clipboard.readText is absent', async () => {
    registerNativeClipboardBridge(null);
    const origNavigator = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
    const writeText = vi.fn(async () => {});

    Object.defineProperty(globalThis, 'navigator', {
      configurable: true,
      value: { clipboard: { writeText } },
    });

    try {
      await scrubClipboardIfUnchanged('secret-pass');
      expect(writeText).not.toHaveBeenCalled();

      const readText = vi.fn(async () => 'different-text');
      Object.defineProperty(globalThis, 'navigator', {
        configurable: true,
        value: { clipboard: { readText, writeText } },
      });
      await scrubClipboardIfUnchanged('secret-pass');
      expect(writeText).not.toHaveBeenCalled();

      readText.mockResolvedValueOnce('secret-pass');
      await scrubClipboardIfUnchanged('secret-pass');
      expect(writeText).toHaveBeenCalledWith('');
    } finally {
      if (origNavigator) {
        Object.defineProperty(globalThis, 'navigator', origNavigator);
      } else {
        delete (globalThis as { navigator?: unknown }).navigator;
      }
    }
  });

  it('ntpTypes.isDirectUrlOrBang does not hijack !bangs or =calc expressions', () => {
    expect(isDirectUrlOrBang('!g rust')).toBe(false);
    expect(isDirectUrlOrBang('!yt music')).toBe(false);
    expect(isDirectUrlOrBang('= 2 + 2')).toBe(false);
    expect(isDirectUrlOrBang('https://example.com')).toBe(true);
    expect(isDirectUrlOrBang('aether://vault')).toBe(true);
    expect(isDirectUrlOrBang('localhost:3000')).toBe(true);
    expect(isDirectUrlOrBang('example.org/docs')).toBe(true);
  });
});
