import { resolve } from 'path';
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

/** Shared `@shared` / `@renderer` path aliases reused by `vitest.config.ts`. */
export const SHARED_ALIASES = {
  '@shared': resolve(__dirname, 'src/shared'),
  '@renderer': resolve(__dirname, 'src/renderer'),
};

export default defineConfig({
  root: resolve(__dirname, 'src/renderer'),
  base: './',
  plugins: [react()],
  resolve: {
    alias: SHARED_ALIASES,
  },
  build: {
    outDir: resolve(__dirname, 'out/renderer'),
    emptyOutDir: true,
    target: 'es2022',
    minify: 'esbuild',
    sourcemap: 'hidden',
    rollupOptions: {
      input: resolve(__dirname, 'src/renderer/index.html'),
      output: {
        manualChunks(id) {
          const normalized = id.replace(/\\/g, '/');
          if (
            normalized.includes('node_modules/react') ||
            normalized.includes('node_modules/react-dom') ||
            normalized.includes('node_modules/scheduler/')
          ) {
            return 'react-vendor';
          }
          if (normalized.includes('node_modules/lucide-react/')) {
            return 'icons-vendor';
          }
          const localeMatch = normalized.match(/i18n\/locales\/(en|tr|de|fr|es|ar|he|fa)(?:\.ts)?$/);
          if (localeMatch) {
            return `i18n-${localeMatch[1]}`;
          }
          return undefined;
        },
      },
    },
  },
  server: {
    port: 5173,
    strictPort: true,
  },
});
