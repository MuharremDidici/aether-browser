import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { IPC_EVENTS, IPC_INVOKE } from '../src/shared/ipc';
import {
  createEmptyNote,
  createNotesSaveController,
  getDisplayNoteTitle,
  parseNotesPayload,
  serializeNotesPayload,
  updateActiveNoteContent,
} from '../src/renderer/src/utils/notesUtils';
import {
  clipboardAutoClear,
  registerNativeClipboardBridge,
  scheduleClipboardAutoClear,
} from '../src/renderer/src/utils/clipboard';
import { cancelClipboardAutoClear } from './helpers/clipboard';
import { getGroupColorHex } from '../src/renderer/src/utils/theme';
import {
  compileBoostCss,
  normalizeBoostConfig,
} from '../src/renderer/src/services/boostUtils';
import {
  createNativeRustAPI,
  getChannelTimeoutMs,
  resetNativeTransportRefs,
  type NativeIpcWindow,
} from '../src/renderer/src/services/nativeTransport';
import { ErrorBoundary } from '../src/renderer/src/components/ErrorBoundary';
import { Checkbox } from '../src/renderer/src/components/Checkbox';
import { TAB_GROUP_COLORS } from '../src/shared/constants';

describe('Wave 1 Frontend Contracts: IPC Registry & Timeouts', () => {
  it('registers VAULT_STATUS and new invoke channels while excluding removed ghost events', () => {
    expect(IPC_EVENTS.VAULT_STATUS).toBe('event:vault-status');
    expect('OVERLAY_BACKDROP' in IPC_EVENTS).toBe(false);
    expect('PAGE_CONTEXT_MENU' in IPC_EVENTS).toBe(false);

    expect(IPC_INVOKE.TABS_CLOSE_MANY).toBe('tabs:close-many');
    expect(IPC_INVOKE.BOOKMARKS_REORDER).toBe('bookmarks:reorder');
    expect(IPC_INVOKE.BOOKMARKS_RENAME_FOLDER).toBe('bookmarks:rename-folder');
    expect(IPC_INVOKE.BOOKMARKS_DELETE_FOLDER).toBe('bookmarks:delete-folder');
    expect(IPC_INVOKE.ZOOM_SET).toBe('zoom:set');
    expect(IPC_INVOKE.ZOOM_GET).toBe('zoom:get');
    expect(IPC_INVOKE.TAB_VIEW_SOURCE).toBe('tab:view-source');
  });

  it('assigns per-channel timeouts (0 for folder picker, 120s for long operations, 30s default)', () => {
    expect(getChannelTimeoutMs(IPC_INVOKE.DIALOG_PICK_FOLDER)).toBe(0);
    expect(getChannelTimeoutMs(IPC_INVOKE.AI_CHAT)).toBe(120_000);
    expect(getChannelTimeoutMs(IPC_INVOKE.AI_SUMMARIZE_TAB)).toBe(120_000);
    expect(getChannelTimeoutMs(IPC_INVOKE.VAULT_CHECK_BREACHES)).toBe(120_000);
    expect(getChannelTimeoutMs(IPC_INVOKE.SHIELD_UPDATE_FILTER_LISTS)).toBe(120_000);
    expect(getChannelTimeoutMs(IPC_INVOKE.IMPORTER_RUN)).toBe(120_000);
    expect(getChannelTimeoutMs(IPC_INVOKE.TAB_TRANSLATE)).toBe(120_000);
    expect(getChannelTimeoutMs(IPC_INVOKE.TAB_TRANSLATE_IN_PLACE)).toBe(120_000);
    expect(getChannelTimeoutMs(IPC_INVOKE.TAB_CREATE)).toBe(30_000);
  });

  it('logs listener errors in nativeTransport emitEvent without breaking subsequent listeners', () => {
    const mockWin: NativeIpcWindow = {};
    const api = createNativeRustAPI(
      { postMessage: () => {} },
      mockWin
    );
    const errSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    const received: unknown[] = [];

    try {
      const unsub1 = api.on.vaultStatus(() => {
        throw new Error('listener boom');
      });
      const unsub2 = api.on.vaultStatus((payload) => {
        received.push(payload);
      });

      mockWin.__aetherEmit?.('event:vault-status', { unlocked: true });
      expect(errSpy).toHaveBeenCalledTimes(1);
      expect(received).toEqual([{ unlocked: true }]);

      unsub1();
      unsub2();
    } finally {
      errSpy.mockRestore();
      resetNativeTransportRefs();
    }
  });
});

describe('Wave 1 Frontend Contracts: Shared Notes & Flush Controller', () => {
  beforeEach(() => {
    registerNativeClipboardBridge(null);
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('updateActiveNoteContent preserves sibling notes in V2 JSON envelope', () => {
    const initial = serializeNotesPayload(
      [
        { id: 'n1', title: 'Alpha', content: 'First body', updatedAt: 10 },
        { id: 'n2', title: 'Beta', content: 'Second body', updatedAt: 20 },
      ],
      'n2'
    );

    const updated = updateActiveNoteContent(initial, { content: 'Updated second body' });
    expect(updated.activeId).toBe('n2');
    expect(updated.notes).toHaveLength(2);
    expect(updated.notes[0]!.content).toBe('First body');
    expect(updated.notes[1]!.content).toBe('Updated second body');

    const reparsed = parseNotesPayload(updated.serialized);
    expect(reparsed.activeId).toBe('n2');
    expect(reparsed.notes.map((n) => n.content)).toEqual(['First body', 'Updated second body']);
  });

  it('createEmptyNote and getDisplayNoteTitle handle empty and markdown headings', () => {
    const empty = createEmptyNote('custom-1');
    expect(empty.id).toBe('custom-1');
    expect(getDisplayNoteTitle(empty, 'Untitled')).toBe('Untitled');
    expect(
      getDisplayNoteTitle({ id: 'n', title: '', content: '\n## Project Plan\nDetails', updatedAt: 1 }, 'Untitled')
    ).toBe('Project Plan');
  });

  it('createNotesSaveController flushes pending saves immediately and avoids duplicate writes', async () => {
    const saved: string[] = [];
    let onSavedCount = 0;
    const controller = createNotesSaveController(
      async (payload) => {
        saved.push(payload);
      },
      () => {
        onSavedCount += 1;
      }
    );

    controller.schedule('payload-1', 300);
    controller.schedule('payload-2', 300);
    await controller.flush();

    expect(saved).toEqual(['payload-2']);
    expect(onSavedCount).toBe(1);

    // Flushing again with nothing pending is a no-op
    await controller.flush();
    expect(saved).toEqual(['payload-2']);

    // Cancel drops pending payload
    controller.schedule('payload-3', 300);
    controller.cancel();
    await vi.advanceTimersByTimeAsync(500);
    expect(saved).toEqual(['payload-2']);
  });
});

describe('Wave 1 Frontend Contracts: Clipboard Auto-Clear', () => {
  const origNavigator = globalThis.navigator;
  const origDocument = globalThis.document;

  beforeEach(() => {
    registerNativeClipboardBridge(null);
    vi.useFakeTimers();
  });

  afterEach(() => {
    registerNativeClipboardBridge(null);
    cancelClipboardAutoClear();
    vi.useRealTimers();
    Object.defineProperty(globalThis, 'navigator', { value: origNavigator, configurable: true });
    Object.defineProperty(globalThis, 'document', { value: origDocument, configurable: true });
  });

  it('clears clipboard after delay only when focused and value is unchanged', async () => {
    let currentClip = '';
    const writeText = vi.fn(async (txt: string) => {
      currentClip = txt;
    });
    const readText = vi.fn(async () => currentClip);

    Object.defineProperty(globalThis, 'navigator', {
      value: { clipboard: { writeText, readText } },
      configurable: true,
    });
    Object.defineProperty(globalThis, 'document', {
      value: { hasFocus: () => true },
      configurable: true,
    });

    const ok = await clipboardAutoClear('secret-totp-123', 1000);
    expect(ok).toBe(true);
    expect(currentClip).toBe('secret-totp-123');

    await vi.advanceTimersByTimeAsync(1000);
    expect(currentClip).toBe('');

    // If user copied something else before timer fires, do not overwrite it
    await clipboardAutoClear('secret-pass-456', 1000);
    currentClip = 'unrelated-user-copy';
    await vi.advanceTimersByTimeAsync(1000);
    expect(currentClip).toBe('unrelated-user-copy');
  });

  it('skips clipboard read/write when document is blurred so no phantom NotAllowedError occurs', async () => {
    const writeText = vi.fn(async () => {});
    const readText = vi.fn(async () => 'secret');

    Object.defineProperty(globalThis, 'navigator', {
      value: { clipboard: { writeText, readText } },
      configurable: true,
    });
    Object.defineProperty(globalThis, 'document', {
      value: { hasFocus: () => false },
      configurable: true,
    });

    scheduleClipboardAutoClear('secret', 500);
    await vi.advanceTimersByTimeAsync(500);
    expect(readText).not.toHaveBeenCalled();
    expect(writeText).not.toHaveBeenCalled();
  });

  it('scrubs via native bridge while blurred without DOM clipboard-read and falls back if bridge write fails', async () => {
    let domClip = '';
    const writeText = vi.fn(async (txt: string) => {
      domClip = txt;
    });
    const readText = vi.fn(async () => domClip);

    Object.defineProperty(globalThis, 'navigator', {
      value: { clipboard: { writeText, readText } },
      configurable: true,
    });
    Object.defineProperty(globalThis, 'document', {
      value: { hasFocus: () => false },
      configurable: true,
    });

    const writeSensitive = vi.fn(async () => false);
    const clearIfMatches = vi.fn(async () => true);
    registerNativeClipboardBridge({ writeSensitive, clearIfMatches });

    // SEC-37: Native write returns false -> fail closed (do NOT fall back to unprotected DOM clipboard)
    const ok = await clipboardAutoClear('fallback-secret', 500);
    expect(ok).toBe(false);
    expect(writeSensitive).toHaveBeenCalledWith('fallback-secret');
    expect(writeText).not.toHaveBeenCalled();
    expect(domClip).toBe('');

    // Without a native bridge (non-native web preview), DOM clipboard fallback still works + schedules clear
    registerNativeClipboardBridge(null);
    const previewOk = await clipboardAutoClear('preview-secret', 500);
    expect(previewOk).toBe(true);
    expect(writeText).toHaveBeenCalledWith('preview-secret');
    expect(domClip).toBe('preview-secret');

    // Re-registering the native bridge clears via native clearIfMatches without DOM readText while blurred
    registerNativeClipboardBridge({ writeSensitive, clearIfMatches });
    scheduleClipboardAutoClear('native-pending', 500);
    await vi.advanceTimersByTimeAsync(500);
    expect(clearIfMatches).toHaveBeenCalledWith('native-pending');
    expect(readText).not.toHaveBeenCalled();
  });
});

describe('Wave 1 Frontend Contracts: Theme, Boost Migration & Primitives', () => {
  it('getGroupColorHex maps all TAB_GROUP_COLORS and falls back safely to #6366f1', () => {
    for (const [key, entry] of Object.entries(TAB_GROUP_COLORS)) {
      expect(getGroupColorHex(key)).toBe(entry.hex);
    }
    expect(getGroupColorHex('nonexistent-color')).toBe('#6366f1');
    expect(getGroupColorHex(null)).toBe('#6366f1');
    expect(getGroupColorHex(undefined)).toBe('#6366f1');
  });

  it('normalizeBoostConfig migrates legacy <=4 multipliers to percentage scale', () => {
    const legacy = normalizeBoostConfig('https://example.com', { fontScale: 1.25 });
    expect(legacy.fontScale).toBe(125);
    expect(compileBoostCss(legacy)).toContain('font-size: 125%');

    const modern = normalizeBoostConfig('https://example.com', { fontScale: 150 });
    expect(modern.fontScale).toBe(150);

    const defaulted = normalizeBoostConfig('https://example.com', {});
    expect(defaulted.fontScale).toBe(100);
  });

  it('ErrorBoundary renders children normally and converts thrown errors into fallback alert state', () => {
    const okHtml = renderToStaticMarkup(
      React.createElement(ErrorBoundary, null, React.createElement('span', null, 'Healthy UI'))
    );
    expect(okHtml).toContain('Healthy UI');

    const derived = ErrorBoundary.getDerivedStateFromError(new Error('Boom in chrome'));
    expect(derived).toEqual({ hasError: true, errorMessage: 'Boom in chrome' });

    const boundary = new ErrorBoundary({
      children: React.createElement('span', null, 'Child'),
      title: 'UI Crash',
      reloadLabel: 'Reload Now',
    });
    boundary.state = derived;
    const fallbackHtml = renderToStaticMarkup(boundary.render() as React.ReactElement);
    expect(fallbackHtml).toContain('role="alert"');
    expect(fallbackHtml).toContain('UI Crash');
    expect(fallbackHtml).toContain('Boom in chrome');
    expect(fallbackHtml).toContain('Reload Now');
  });

  it('Checkbox renders accessible role="checkbox", aria-checked, and mixed indeterminate state', () => {
    const uncheckedHtml = renderToStaticMarkup(
      React.createElement(Checkbox, {
        checked: false,
        onChange: () => {},
        label: 'Enable Shield',
      })
    );
    expect(uncheckedHtml).toContain('role="checkbox"');
    expect(uncheckedHtml).toContain('aria-checked="false"');
    expect(uncheckedHtml).toContain('Enable Shield');

    const mixedHtml = renderToStaticMarkup(
      React.createElement(Checkbox, {
        checked: false,
        indeterminate: true,
        onChange: () => {},
        ariaLabel: 'Select all',
      })
    );
    expect(mixedHtml).toContain('aria-checked="mixed"');
    expect(mixedHtml).toContain('aria-label="Select all"');
  });
});
