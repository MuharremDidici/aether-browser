import { BOOKMARKS_BAR_FOLDER_ID } from '@shared/constants';

export const CUSTOM_FOLDERS_STORAGE_KEY = 'aether.bookmarks.customFolders';
export const MAX_IMPORT_HTML_BYTES = 20 * 1024 * 1024;

export function loadCustomFolders(): string[] {
  try {
    const raw = localStorage.getItem(CUSTOM_FOLDERS_STORAGE_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return Array.from(
      new Set(
        parsed
          .filter((f): f is string => typeof f === 'string')
          .map((f) => f.trim())
          .filter((f) => Boolean(f) && f !== BOOKMARKS_BAR_FOLDER_ID)
      )
    );
  } catch {
    return [];
  }
}

export function saveCustomFolders(list: string[]): void {
  try {
    localStorage.setItem(CUSTOM_FOLDERS_STORAGE_KEY, JSON.stringify(list));
  } catch {
    // ignore storage errors
  }
}
