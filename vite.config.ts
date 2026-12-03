import { resolve } from 'path';
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

export default defineConfig({
  root: resolve(__dirname, 'src/renderer'),
  base: './',
  plugins: [react()],
  resolve: {
    alias: {
      '@shared': resolve(__dirname, 'src/shared'),
      '@renderer': resolve(__dirname, 'src/renderer'),
    },
  },
  build: {
    outDir: resolve(__dirname, 'out/renderer'),
    emptyOutDir: true,
    target: 'es2022',
    minify: 'esbuild',
    sourcemap: false,
    rollupOptions: {
      input: resolve(__dirname, 'src/renderer/index.html'),
      output: {
        manualChunks(id) {
          const normalized = id.replace(/\\/g, '/');
          if (normalized.includes('node_modules/react') || normalized.includes('node_modules/react-dom')) {
            return 'react-vendor';
          }
          if (normalized.includes('node_modules/lucide-react')) {
            return 'icons';
          }
          const localeMatch = normalized.match(/i18n\/locales\/(en|tr|de|fr|es)(?:\.ts)?$/);
          if (localeMatch) {
            return `i18n-${localeMatch[1]}`;
          }
          if (normalized.includes('i18n/translations')) {
            return 'i18n';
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
