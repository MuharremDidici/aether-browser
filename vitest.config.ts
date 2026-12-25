import { defineConfig } from 'vitest/config';
import { SHARED_ALIASES } from './vite.config';

export default defineConfig({
  resolve: {
    alias: SHARED_ALIASES,
  },
  test: {
    globals: true,
    environment: 'node',
    include: ['tests/**/*.test.ts', 'tests/**/*.test.tsx'],
    exclude: ['node_modules', 'out', 'dist'],
    coverage: {
      provider: 'v8',
      reporter: ['text', 'lcov', 'json-summary'],
      reportsDirectory: 'coverage',
      include: ['src/renderer/src/**/*.{ts,tsx}', 'src/shared/**/*.ts'],
      exclude: ['src/shared/generatedTokens.ts', '**/*.d.ts'],
    },
  },
});
