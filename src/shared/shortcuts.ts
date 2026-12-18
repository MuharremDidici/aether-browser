export type ShortcutActionId =
  | 'tab.new'
  | 'tab.close'
  | 'tab.reopen'
  | 'tab.next'
  | 'tab.prev'
  | 'tab.search'
  | 'tab.hibernateAll'
  | 'tab.visual-switcher'
  | 'tab.mute'
  | 'tab.pinEssential'
  | 'tab.select-1'
  | 'tab.select-2'
  | 'tab.select-3'
  | 'tab.select-4'
  | 'tab.select-5'
  | 'tab.select-6'
  | 'tab.select-7'
  | 'tab.select-8'
  | 'tab.select-9'
  | 'nav.focusOmnibox'
  | 'nav.focusSearch'
  | 'nav.reload'
  | 'nav.hardReload'
  | 'nav.back'
  | 'nav.forward'
  | 'nav.home'
  | 'nav.copy-clean-url'
  | 'view.commandPalette'
  | 'view.splitView'
  | 'view.splitCycleLayout'
  | 'view.sidebar'
  | 'view.compactSidebar'
  | 'view.glance'
  | 'view.bookmarksBar'
  | 'view.verticalTabs'
  | 'view.readerMode'
  | 'ui.toggle-zen-mode'
  | 'view.zoomIn'
  | 'view.zoomOut'
  | 'view.zoomReset'
  | 'window.new'
  | 'window.fullscreen'
  | 'app.settings'
  | 'tools.findInPage'
  | 'tools.findNext'
  | 'tools.findPrev'
  | 'tools.devTools'
  | 'tools.downloads'
  | 'tools.history'
  | 'tools.bookmarks'
  | 'tools.bookmark'
  | 'tools.print'
  | 'tools.screenshot'
  | 'tools.viewSource'
  | 'tools.globalLauncher'
  | 'privacy.privateTab'
  | 'privacy.shieldPanel'
  | 'privacy.clear-data'
  | 'workspace.select-1'
  | 'workspace.select-2'
  | 'workspace.select-3'
  | 'workspace.select-4'
  | 'workspace.select-5'
  | 'workspace.select-6'
  | 'workspace.select-7'
  | 'workspace.select-8'
  | 'workspace.select-9'
  | 'workspace.next'
  | 'workspace.prev'
  | 'workspace.lock';

export const DEFAULT_SHORTCUT_BINDINGS: Record<ShortcutActionId, string> = {
  'tab.new': 'Ctrl+T',
  'tab.close': 'Ctrl+W',
  'tab.reopen': 'Ctrl+Shift+T',
  'tab.next': 'Ctrl+Tab',
  'tab.prev': 'Ctrl+Shift+Tab',
  'tab.search': 'Ctrl+Shift+A',
  'tab.hibernateAll': 'Ctrl+Shift+E',
  'tab.visual-switcher': 'Ctrl+Shift+Y',
  'tab.mute': 'Ctrl+M',
  'tab.pinEssential': 'Alt+Shift+P',
  'tab.select-1': 'Ctrl+1',
  'tab.select-2': 'Ctrl+2',
  'tab.select-3': 'Ctrl+3',
  'tab.select-4': 'Ctrl+4',
  'tab.select-5': 'Ctrl+5',
  'tab.select-6': 'Ctrl+6',
  'tab.select-7': 'Ctrl+7',
  'tab.select-8': 'Ctrl+8',
  'tab.select-9': 'Ctrl+9',
  'nav.focusOmnibox': 'Ctrl+L',
  'nav.focusSearch': 'Ctrl+E',
  'nav.reload': 'Ctrl+R',
  'nav.hardReload': 'Ctrl+Shift+R',
  'nav.back': 'Alt+Left',
  'nav.forward': 'Alt+Right',
  'nav.home': 'Alt+Home',
  'nav.copy-clean-url': 'Ctrl+Shift+C',
  'view.commandPalette': 'Ctrl+K',
  'view.splitView': 'Ctrl+\\',
  'view.splitCycleLayout': 'Ctrl+Alt+\\',
  'view.sidebar': 'Ctrl+B',
  'view.compactSidebar': 'Alt+S',
  'view.glance': 'Alt+G',
  'view.bookmarksBar': 'Ctrl+Shift+B',
  'view.verticalTabs': 'Alt+Shift+V',
  'view.readerMode': 'Ctrl+Alt+R',
  'ui.toggle-zen-mode': 'Alt+Z',
  'view.zoomIn': 'Ctrl+=',
  'view.zoomOut': 'Ctrl+-',
  'view.zoomReset': 'Ctrl+0',
  'window.new': 'Ctrl+N',
  'window.fullscreen': 'F11',
  'app.settings': 'Ctrl+,',
  'tools.findInPage': 'Ctrl+F',
  'tools.findNext': 'Ctrl+G',
  'tools.findPrev': 'Ctrl+Shift+G',
  'tools.devTools': 'F12',
  'tools.downloads': 'Ctrl+J',
  'tools.history': 'Ctrl+H',
  'tools.bookmarks': 'Ctrl+Shift+O',
  'tools.bookmark': 'Ctrl+D',
  'tools.print': 'Ctrl+P',
  'tools.screenshot': 'Ctrl+Shift+S',
  'tools.viewSource': 'Ctrl+U',
  'tools.globalLauncher': 'Ctrl+Shift+Space',
  'privacy.privateTab': 'Ctrl+Shift+N',
  'privacy.shieldPanel': 'Ctrl+Shift+U',
  'privacy.clear-data': 'Ctrl+Shift+Delete',
  'workspace.select-1': 'Alt+1',
  'workspace.select-2': 'Alt+2',
  'workspace.select-3': 'Alt+3',
  'workspace.select-4': 'Alt+4',
  'workspace.select-5': 'Alt+5',
  'workspace.select-6': 'Alt+6',
  'workspace.select-7': 'Alt+7',
  'workspace.select-8': 'Alt+8',
  'workspace.select-9': 'Alt+9',
  'workspace.next': 'Alt+Down',
  'workspace.prev': 'Alt+Up',
  'workspace.lock': 'Alt+L',
};

const MODIFIER_KEYS = new Set([
  'control',
  'ctrl',
  'meta',
  'cmd',
  'command',
  'commandorcontrol',
  'alt',
  'option',
  'shift',
  'dead',
  'unidentified',
]);

function normalizeMainKey(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return '';
  const low = trimmed.toLowerCase();
  if (MODIFIER_KEYS.has(low)) return '';

  switch (low) {
    case ' ':
    case 'space':
    case 'spacebar':
      return 'Space';
    case 'esc':
    case 'escape':
      return 'Escape';
    case 'del':
    case 'delete':
      return 'Delete';
    case 'arrowleft':
    case 'left':
      return 'Left';
    case 'arrowright':
    case 'right':
      return 'Right';
    case 'arrowup':
    case 'up':
      return 'Up';
    case 'arrowdown':
    case 'down':
      return 'Down';
    case 'pageup':
    case 'pgup':
      return 'PageUp';
    case 'pagedown':
    case 'pgdn':
      return 'PageDown';
    case 'home':
      return 'Home';
    case 'end':
      return 'End';
    case 'tab':
      return 'Tab';
    case 'enter':
    case 'return':
      return 'Enter';
    case 'backspace':
      return 'Backspace';
    case 'insert':
      return 'Insert';
    case 'plus':
      return '+';
    default:
      break;
  }

  if (/^f([1-9]|1[0-9]|2[0-4])$/i.test(trimmed)) {
    return trimmed.toUpperCase();
  }
  if (trimmed.length === 1) {
    return /^[a-z]$/i.test(trimmed) ? trimmed.toUpperCase() : trimmed;
  }
  return (trimmed[0]?.toUpperCase() ?? '') + trimmed.slice(1);
}

/**
 * Normalizes a keyboard shortcut combo string into canonical modifier order (`Ctrl+Alt+Shift+Key`).
 * Returns `''` if the input does not specify a valid non-modifier key.
 */
export function normalizeKeyCombo(combo: string): string {
  const raw = combo.trim();
  if (!raw) return '';

  let ctrl = false;
  let alt = false;
  let shift = false;
  let mainKey = '';

  // Support trailing literal '+' such as "Ctrl++"
  let working = raw;
  if (working.endsWith('++')) {
    mainKey = '+';
    working = working.slice(0, -1);
  } else if (working === '+') {
    return '+';
  }

  const parts = working.split('+');
  for (let i = 0; i < parts.length; i++) {
    const token = (parts[i] ?? '').trim();
    if (!token) continue;
    const low = token.toLowerCase();
    if (low === 'ctrl' || low === 'control' || low === 'cmd' || low === 'meta' || low === 'command' || low === 'commandorcontrol') {
      ctrl = true;
    } else if (low === 'alt' || low === 'option') {
      alt = true;
    } else if (low === 'shift') {
      shift = true;
    } else {
      mainKey = normalizeMainKey(token);
    }
  }

  if (!mainKey) return '';

  const out: string[] = [];
  if (ctrl) out.push('Ctrl');
  if (alt) out.push('Alt');
  if (shift) out.push('Shift');
  out.push(mainKey);
  return out.join('+');
}

/**
 * Converts a DOM KeyboardEvent (or compatible key descriptor) into a normalized shortcut combo,
 * or returns `null` when only modifier keys were pressed.
 */
function fallbackMainKeyFromCode(code?: string): string {
  if (!code) return '';
  if (/^Key([A-Z])$/.test(code)) return code.slice(3);
  if (/^Digit([0-9])$/.test(code)) return code.slice(5);
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(code)) return code;
  switch (code) {
    case 'Space':
      return 'Space';
    case 'Tab':
      return 'Tab';
    case 'Enter':
    case 'NumpadEnter':
      return 'Enter';
    case 'Backspace':
      return 'Backspace';
    case 'Delete':
      return 'Delete';
    case 'Escape':
      return 'Escape';
    case 'Insert':
      return 'Insert';
    case 'Home':
      return 'Home';
    case 'End':
      return 'End';
    case 'PageUp':
      return 'PageUp';
    case 'PageDown':
      return 'PageDown';
    case 'ArrowLeft':
      return 'Left';
    case 'ArrowRight':
      return 'Right';
    case 'ArrowUp':
      return 'Up';
    case 'ArrowDown':
      return 'Down';
    case 'Comma':
      return ',';
    case 'Period':
      return '.';
    case 'Minus':
    case 'NumpadSubtract':
      return '-';
    case 'Equal':
    case 'NumpadEqual':
      return '=';
    case 'Backslash':
      return '\\';
    case 'Slash':
    case 'NumpadDivide':
      return '/';
    case 'BracketLeft':
      return '[';
    case 'BracketRight':
      return ']';
    case 'Semicolon':
      return ';';
    case 'Quote':
      return "'";
    case 'Backquote':
      return '`';
    default:
      return '';
  }
}

export function eventToKeyCombo(
  event: Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey'> & {
    code?: string;
  }
): string | null {
  let mainKey = normalizeMainKey(event.key);
  const hasModifier = event.ctrlKey || event.metaKey || event.altKey;
  const isNonAsciiSingleChar = mainKey.length === 1 && !/^[\x20-\x7E]$/.test(mainKey);
  if (!mainKey || (hasModifier && isNonAsciiSingleChar)) {
    const rawLow = (event.key ?? '').trim().toLowerCase();
    const isModifierOnly =
      rawLow === 'control' ||
      rawLow === 'ctrl' ||
      rawLow === 'shift' ||
      rawLow === 'alt' ||
      rawLow === 'meta' ||
      rawLow === 'os' ||
      rawLow === 'altgraph';
    if (!isModifierOnly) {
      const codeFallback = fallbackMainKeyFromCode(event.code);
      if (codeFallback) mainKey = codeFallback;
    }
  }
  if (!mainKey) return null;

  const out: string[] = [];
  if (event.ctrlKey || event.metaKey) out.push('Ctrl');
  if (event.altKey) out.push('Alt');
  if (event.shiftKey) out.push('Shift');
  out.push(mainKey);
  return out.join('+');
}

/**
 * Merges user `shortcutOverrides` on top of `DEFAULT_SHORTCUT_BINDINGS`, normalizing combos.
 */
export function resolveEffectiveShortcuts(
  overrides?: Record<string, string> | null
): Record<ShortcutActionId, string> {
  const resolved: Record<ShortcutActionId, string> = { ...DEFAULT_SHORTCUT_BINDINGS };
  if (!overrides) return resolved;

  for (const [actionId, rawCombo] of Object.entries(overrides)) {
    if (!Object.prototype.hasOwnProperty.call(DEFAULT_SHORTCUT_BINDINGS, actionId)) {
      continue;
    }
    if (typeof rawCombo !== 'string') continue;
    if (rawCombo.trim() === '') {
      resolved[actionId as ShortcutActionId] = '';
      continue;
    }
    const normalized = normalizeKeyCombo(rawCombo);
    if (normalized) {
      resolved[actionId as ShortcutActionId] = normalized;
    }
  }
  return resolved;
}

/**
 * Finds another action already bound to `combo`, or returns `null` if there is no conflict.
 */
export function findShortcutConflict(
  combo: string,
  targetActionId: ShortcutActionId,
  bindings: Record<string, string>
): ShortcutActionId | null {
  const normalizedTarget = normalizeKeyCombo(combo);
  if (!normalizedTarget) return null;

  for (const [actionId, assignedCombo] of Object.entries(bindings)) {
    if (actionId === targetActionId) continue;
    if (normalizeKeyCombo(assignedCombo) === normalizedTarget) {
      return actionId as ShortcutActionId;
    }
  }
  return null;
}
