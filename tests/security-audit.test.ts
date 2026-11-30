import * as fs from 'node:fs';
import * as path from 'node:path';
import { describe, it, expect, vi } from 'vitest';

vi.mock('electron', () => ({
  ipcMain: {
    handle: vi.fn(),
    removeHandler: vi.fn(),
  },
}));

import { isTrustedChromeSender } from '../src/main/ipc-handlers';
import { IPC_EVENTS, IPC_INVOKE } from '../src/shared/ipc';

const ROOT = path.resolve(__dirname, '..');

function readSrc(relPath: string): string {
  return fs.readFileSync(path.join(ROOT, relPath), 'utf8');
}

describe('Static & Runtime Security Audit', () => {
  it('enforces hardened Electron webPreferences in src/main/index.ts', () => {
    const mainIndex = readSrc('src/main/index.ts');

    expect(mainIndex).toMatch(/contextIsolation:\s*true/);
    expect(mainIndex).toMatch(/nodeIntegration:\s*false/);
    expect(mainIndex).toMatch(/sandbox:\s*true/);
    expect(mainIndex).toMatch(/webSecurity:\s*true/);
    expect(mainIndex).toMatch(/allowRunningInsecureContent:\s*false/);

    // Must never enable dangerous flags
    expect(mainIndex).not.toMatch(/nodeIntegration:\s*true/);
    expect(mainIndex).not.toMatch(/contextIsolation:\s*false/);
    expect(mainIndex).not.toMatch(/sandbox:\s*false/);
    expect(mainIndex).not.toMatch(/webSecurity:\s*false/);
  });

  it('enforces hardened Electron webPreferences in src/main/tab-manager.ts', () => {
    const tabManager = readSrc('src/main/tab-manager.ts');

    expect(tabManager).toMatch(/contextIsolation:\s*true/);
    expect(tabManager).toMatch(/nodeIntegration:\s*false/);
    expect(tabManager).toMatch(/sandbox:\s*true/);
    expect(tabManager).toMatch(/webSecurity:\s*true/);
    expect(tabManager).toMatch(/allowRunningInsecureContent:\s*false/);

    expect(tabManager).not.toMatch(/nodeIntegration:\s*true/);
    expect(tabManager).not.toMatch(/contextIsolation:\s*false/);
    expect(tabManager).not.toMatch(/sandbox:\s*false/);
    expect(tabManager).not.toMatch(/webSecurity:\s*false/);
  });

function stripComments(source: string): string {
  return source
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/^\s*\/\/.*$/gm, '');
}

  it('verifies src/preload/index.ts never exposes raw ipcRenderer to renderer', () => {
    const preloadIndex = stripComments(readSrc('src/preload/index.ts'));

    expect(preloadIndex).toContain("contextBridge.exposeInMainWorld('aether', Object.freeze(aetherApi))");
    // Check body after imports to ensure ipcRenderer is never exposed as a value or raw invoker
    const bodyWithoutImports = preloadIndex.replace(/^import\s+.*?;$/gm, '');
    expect(bodyWithoutImports).not.toMatch(/exposeInMainWorld\([^)]*ipcRenderer/);
    expect(bodyWithoutImports).not.toMatch(/:\s*ipcRenderer\b/);
    expect(bodyWithoutImports).not.toMatch(/ipcRenderer\.(send|sendSync)\(/);
    expect(bodyWithoutImports).not.toMatch(/ipcRenderer\.invoke\(\s*(?!IPC_INVOKE\.)/);
    // Must not forward raw IpcRendererEvent to renderer callbacks
    expect(preloadIndex).toMatch(/const listener = \(_event: IpcRendererEvent, payload: T\)/);
  });

  it('verifies src/preload/webview-preload.ts exposes zero Node or Electron APIs', () => {
    const webviewPreload = stripComments(readSrc('src/preload/webview-preload.ts'));

    expect(webviewPreload).not.toContain('contextBridge');
    expect(webviewPreload).not.toContain('ipcRenderer');
    expect(webviewPreload).not.toContain('require(');
    expect(webviewPreload).not.toMatch(/window\.aether\s*=/);
  });

  it('verifies src/main/ipc-handlers.ts validates trusted sender frames on every handler', () => {
    const ipcHandlers = readSrc('src/main/ipc-handlers.ts');

    expect(ipcHandlers).toContain('isTrustedChromeSender(event, mainWindow)');
    // All ipcMain.handle calls must go through the guarded `handle(...)` wrapper
    const directHandleCalls = ipcHandlers.match(/ipcMain\.handle\(/g) ?? [];
    expect(directHandleCalls).toHaveLength(1);

    // Runtime unit verification of isTrustedChromeSender
    const mainFrame = { routingId: 1 };
    const subFrame = { routingId: 2 };
    const fakeMainWindow = {
      isDestroyed: () => false,
      webContents: { id: 100, mainFrame },
    } as unknown as Electron.BrowserWindow;

    // Trusted top-level chrome window
    expect(
      isTrustedChromeSender(
        { sender: { id: 100 }, senderFrame: mainFrame } as unknown as Electron.IpcMainInvokeEvent,
        fakeMainWindow,
      ),
    ).toBe(true);

    // Untrusted web content tab (different webContents id)
    expect(
      isTrustedChromeSender(
        { sender: { id: 999 }, senderFrame: mainFrame } as unknown as Electron.IpcMainInvokeEvent,
        fakeMainWindow,
      ),
    ).toBe(false);

    // Untrusted iframe inside main window
    expect(
      isTrustedChromeSender(
        { sender: { id: 100 }, senderFrame: subFrame } as unknown as Electron.IpcMainInvokeEvent,
        fakeMainWindow,
      ),
    ).toBe(false);

    // Destroyed main window
    const destroyedWin = {
      isDestroyed: () => true,
      webContents: { id: 100, mainFrame },
    } as unknown as Electron.BrowserWindow;
    expect(
      isTrustedChromeSender(
        { sender: { id: 100 }, senderFrame: mainFrame } as unknown as Electron.IpcMainInvokeEvent,
        destroyedWin,
      ),
    ).toBe(false);
  });

  it('verifies 100% IPC channel parity between IPC_INVOKE, preload bridge, and main ipc-handlers', () => {
    const preloadIndex = readSrc('src/preload/index.ts');
    const ipcHandlers = readSrc('src/main/ipc-handlers.ts');

    const missingInPreload: string[] = [];
    const missingInHandlers: string[] = [];

    for (const key of Object.keys(IPC_INVOKE)) {
      if (!preloadIndex.includes(`IPC_INVOKE.${key}`)) {
        missingInPreload.push(key);
      }
      if (!ipcHandlers.includes(`IPC_INVOKE.${key}`)) {
        missingInHandlers.push(key);
      }
    }

    expect(missingInPreload).toEqual([]);
    expect(missingInHandlers).toEqual([]);

    const missingEventsInPreload: string[] = [];
    for (const key of Object.keys(IPC_EVENTS)) {
      if (!preloadIndex.includes(`IPC_EVENTS.${key}`)) {
        missingEventsInPreload.push(key);
      }
    }
    expect(missingEventsInPreload).toEqual([]);
  });
});
