import type React from 'react';

export type ReaderTheme = 'dark' | 'light' | 'sepia';
export type ReaderFont = 'serif' | 'sans' | 'mono' | 'dyslexic';
export type ColumnWidth = 'narrow' | 'medium' | 'wide';

export type InlineNode =
  | { kind: 'text'; text: string }
  | { kind: 'strong'; children: InlineNode[] }
  | { kind: 'em'; children: InlineNode[] }
  | { kind: 'code'; text: string }
  | { kind: 'link'; href: string; children: InlineNode[] };

export type ReaderBlock =
  | { tag: 'h1' | 'h2' | 'h3' | 'p' | 'blockquote' | 'li'; nodes: InlineNode[]; plainText: string }
  | { tag: 'ul' | 'ol'; items: { nodes: InlineNode[]; plainText: string }[]; plainText: string }
  | { tag: 'pre'; plainText: string }
  | { tag: 'img'; src: string; alt: string; plainText: string };

export interface ReaderPrefs {
  fontSize?: number;
  lineHeight?: number;
  columnWidth?: ColumnWidth;
  fontFamily?: ReaderFont;
  theme?: ReaderTheme;
}

const READER_PREFS_STORAGE_KEY = 'aether.reader.prefs';

export function loadReaderPrefs(): ReaderPrefs {
  try {
    const raw = localStorage.getItem(READER_PREFS_STORAGE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as ReaderPrefs;
    return parsed && typeof parsed === 'object' ? parsed : {};
  } catch {
    return {};
  }
}

export function saveReaderPrefs(prefs: ReaderPrefs): void {
  try {
    localStorage.setItem(READER_PREFS_STORAGE_KEY, JSON.stringify(prefs));
  } catch {
    // ignore storage errors
  }
}

export function buildReaderThemeVars(
  highContrast: boolean
): Record<ReaderTheme, React.CSSProperties> {
  return {
    dark: highContrast
      ? ({
          '--reader-bg': '#000000',
          '--reader-fg': '#ffffff',
          '--reader-border': 'rgba(255,255,255,0.45)',
          '--reader-hover': '#1b1f2a',
          '--reader-pill': '#11131a',
          '--aether-accent': '#4f46e5',
          '--aether-accent-text': '#c7d2fe',
          '--aether-accent-fg': '#ffffff',
          '--aether-accent-ring': 'rgba(165, 180, 252, 0.45)',
          '--aether-warning-fg': '#fef08a',
          '--aether-success-fg': '#a7f3d0',
        } as React.CSSProperties)
      : ({
          '--reader-bg': '#0e1117',
          '--reader-fg': '#e5e7eb',
          '--reader-border': 'rgba(255,255,255,0.1)',
          '--reader-hover': '#1c212c',
          '--reader-pill': '#161b24',
          '--aether-accent': '#4f46e5',
          '--aether-accent-text': '#a5b4fc',
          '--aether-accent-fg': '#ffffff',
          '--aether-accent-ring': 'rgba(129, 140, 248, 0.36)',
          '--aether-warning-fg': '#fbbf24',
          '--aether-success-fg': '#34d399',
        } as React.CSSProperties),
    light: highContrast
      ? ({
          '--reader-bg': '#ffffff',
          '--reader-fg': '#000000',
          '--reader-border': '#0f172a',
          '--reader-hover': '#e2e8f0',
          '--reader-pill': '#f1f5f9',
          '--aether-accent': '#3730a3',
          '--aether-accent-text': '#312e81',
          '--aether-accent-fg': '#ffffff',
          '--aether-accent-ring': 'rgba(49, 46, 129, 0.35)',
          '--aether-warning-fg': '#713f12',
          '--aether-success-fg': '#064e3b',
        } as React.CSSProperties)
      : ({
          '--reader-bg': '#fafafa',
          '--reader-fg': '#18181b',
          '--reader-border': 'rgba(15,23,42,0.12)',
          '--reader-hover': '#eef1f6',
          '--reader-pill': '#f1f5f9',
          '--aether-accent': '#4338ca',
          '--aether-accent-text': '#3730a3',
          '--aether-accent-fg': '#ffffff',
          '--aether-accent-ring': 'rgba(67, 56, 202, 0.28)',
          '--aether-warning-fg': '#92400e',
          '--aether-success-fg': '#065f46',
        } as React.CSSProperties),
    sepia: highContrast
      ? ({
          '--reader-bg': '#faf4e8',
          '--reader-fg': '#1a140d',
          '--reader-border': 'rgba(26,20,13,0.45)',
          '--reader-hover': '#eadcc0',
          '--reader-pill': '#eee2c7',
          '--aether-accent': '#3730a3',
          '--aether-accent-text': '#312e81',
          '--aether-accent-fg': '#ffffff',
          '--aether-accent-ring': 'rgba(49, 46, 129, 0.35)',
          '--aether-warning-fg': '#78350f',
          '--aether-success-fg': '#064e3b',
        } as React.CSSProperties)
      : ({
          '--reader-bg': '#f5ecd7',
          '--reader-fg': '#3b2f20',
          '--reader-border': 'rgba(59,47,32,0.16)',
          '--reader-hover': '#eadcc0',
          '--reader-pill': '#eee2c7',
          '--aether-accent': '#4338ca',
          '--aether-accent-text': '#312e81',
          '--aether-accent-fg': '#ffffff',
          '--aether-accent-ring': 'rgba(67, 56, 202, 0.28)',
          '--aether-warning-fg': '#78350f',
          '--aether-success-fg': '#065f46',
        } as React.CSSProperties),
  };
}
