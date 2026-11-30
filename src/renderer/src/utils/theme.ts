import type { ThemeMode } from '@shared/types';

export interface AccentPreset {
  id: string;
  label: string;
  hex: string;
  hover: string;
  soft: string;
}

export const ACCENT_PRESETS: AccentPreset[] = [
  { id: 'indigo', label: 'Indigo', hex: '#6366f1', hover: '#818cf8', soft: 'rgba(99, 102, 241, 0.18)' },
  { id: 'emerald', label: 'Emerald', hex: '#10b981', hover: '#34d399', soft: 'rgba(16, 185, 129, 0.18)' },
  { id: 'cyan', label: 'Cyan', hex: '#06b6d4', hover: '#22d3ee', soft: 'rgba(6, 182, 212, 0.18)' },
  { id: 'violet', label: 'Violet', hex: '#8b5cf6', hover: '#a78bfa', soft: 'rgba(139, 92, 246, 0.18)' },
  { id: 'rose', label: 'Rose', hex: '#f43f5e', hover: '#fb7185', soft: 'rgba(244, 63, 94, 0.18)' },
  { id: 'amber', label: 'Amber', hex: '#f59e0b', hover: '#fbbf24', soft: 'rgba(245, 158, 11, 0.18)' },
];

const ACCENT_STORAGE_KEY = 'aether.accent';

export function getSavedAccentId(): string {
  try {
    return localStorage.getItem(ACCENT_STORAGE_KEY) || 'indigo';
  } catch {
    return 'indigo';
  }
}

export function saveAccentId(id: string): void {
  try {
    localStorage.setItem(ACCENT_STORAGE_KEY, id);
  } catch {
    // ignore storage errors
  }
}

export function applyThemeToDocument(theme: ThemeMode, accentId: string, ecoReducedMotion: boolean): void {
  const root = document.documentElement;
  const prefersDark =
    typeof window !== 'undefined' &&
    window.matchMedia &&
    window.matchMedia('(prefers-color-scheme: dark)').matches;

  const effective = theme === 'system' ? (prefersDark ? 'dark' : 'light') : theme;

  root.classList.remove('dark', 'theme-midnight');
  if (effective === 'dark') {
    root.classList.add('dark');
  } else if (effective === 'midnight') {
    root.classList.add('dark', 'theme-midnight');
  }

  const preset = ACCENT_PRESETS.find((p) => p.id === accentId) ?? ACCENT_PRESETS[0];
  root.style.setProperty('--aether-accent', preset.hex);
  root.style.setProperty('--aether-accent-hover', preset.hover);
  root.style.setProperty('--aether-accent-soft', preset.soft);

  if (ecoReducedMotion) {
    root.classList.add('eco-reduced-motion');
  } else {
    root.classList.remove('eco-reduced-motion');
  }
}
