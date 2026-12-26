export type BentoWidgetId = 'focus' | 'tasks' | 'privacy' | 'brief' | 'continue';

export interface BentoPrefs {
  hiddenIds: BentoWidgetId[];
}

export interface QuickTaskItem {
  id: string;
  text: string;
  done: boolean;
}

export const BENTO_PREFS_KEY = 'aether.ntpBento.v1';
export const BENTO_TASKS_KEY = 'aether.ntpTasks.v1';
export const MAX_TASKS = 20;

export const DEFAULT_HIDDEN_WIDGET_IDS: BentoWidgetId[] = ['brief', 'continue'];

const VALID_WIDGET_IDS: readonly BentoWidgetId[] = [
  'focus',
  'tasks',
  'privacy',
  'brief',
  'continue',
];

export function loadBentoPrefs(): BentoPrefs {
  try {
    const raw = localStorage.getItem(BENTO_PREFS_KEY);
    if (!raw) return { hiddenIds: [...DEFAULT_HIDDEN_WIDGET_IDS] };
    const parsed = JSON.parse(raw) as Partial<BentoPrefs> | null;
    if (!parsed || !Array.isArray(parsed.hiddenIds)) {
      return { hiddenIds: [...DEFAULT_HIDDEN_WIDGET_IDS] };
    }
    return {
      hiddenIds: parsed.hiddenIds.filter((id): id is BentoWidgetId =>
        VALID_WIDGET_IDS.includes(id as BentoWidgetId)
      ),
    };
  } catch {
    return { hiddenIds: [...DEFAULT_HIDDEN_WIDGET_IDS] };
  }
}

export function saveBentoPrefs(prefs: BentoPrefs): void {
  try {
    localStorage.setItem(BENTO_PREFS_KEY, JSON.stringify(prefs));
  } catch {
    // ignore storage quota errors
  }
}

export function loadTasks(): QuickTaskItem[] {
  try {
    const raw = localStorage.getItem(BENTO_TASKS_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter(
        (item): item is QuickTaskItem =>
          Boolean(item) &&
          typeof item === 'object' &&
          typeof (item as Record<string, unknown>).id === 'string' &&
          typeof (item as Record<string, unknown>).text === 'string' &&
          typeof (item as Record<string, unknown>).done === 'boolean'
      )
      .slice(0, MAX_TASKS);
  } catch {
    return [];
  }
}

export function saveTasks(tasks: QuickTaskItem[]): void {
  try {
    localStorage.setItem(BENTO_TASKS_KEY, JSON.stringify(tasks.slice(0, MAX_TASKS)));
  } catch {
    // ignore storage quota errors
  }
}
