import React from 'react';
import ReactDOM from 'react-dom/client';
import type { ThemeMode } from '@shared/types';
import { App } from './App';
import {
  applyThemeToDocument,
  getSavedAccentId,
  getSavedCustomAccentHex,
} from './utils/theme';
import './index.css';

const VALID_THEMES = new Set<ThemeMode>([
  'dark',
  'light',
  'midnight',
  'system',
  'nord',
  'rose-pine',
  'forest',
  'paper',
]);

function applyInitialTheme(): void {
  try {
    const storedTheme = localStorage.getItem('aether.theme');
    const theme: ThemeMode =
      storedTheme && VALID_THEMES.has(storedTheme as ThemeMode)
        ? (storedTheme as ThemeMode)
        : 'system';
    applyThemeToDocument(theme, getSavedAccentId(), false, getSavedCustomAccentHex());
  } catch {
    if (window.matchMedia?.('(prefers-color-scheme: dark)').matches) {
      document.documentElement.classList.add('dark');
    }
  }
}

applyInitialTheme();

ReactDOM.createRoot(document.getElementById('root') as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>
);
