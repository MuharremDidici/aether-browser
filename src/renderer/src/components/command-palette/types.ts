import type React from 'react';

export type PaletteFilterKind = 'all' | 'ai' | 'tabs' | 'actions';
export type PaletteScopePrefix = '>' | '@' | '#' | '!' | '/' | '?' | null;

export function parsePaletteQuery(raw: string): { scope: PaletteScopePrefix; term: string } {
  const trimmed = raw.trimStart();
  const first = trimmed.charAt(0);
  if (
    first === '>' ||
    first === '@' ||
    first === '#' ||
    first === '!' ||
    first === '/' ||
    first === '?'
  ) {
    return { scope: first, term: trimmed.slice(1).trim() };
  }
  return { scope: null, term: trimmed.trim() };
}

export interface PaletteAction {
  id: string;
  label: string;
  subtitle?: string;
  category: string;
  kind?: Exclude<PaletteFilterKind, 'all'>;
  shortcut?: string;
  icon: React.ReactNode;
  run: () => unknown;
}
