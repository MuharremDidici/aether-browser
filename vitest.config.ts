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
    // Optional coverage requires installing @vitest/coverage-v8 in devDependencies.
  },
});
