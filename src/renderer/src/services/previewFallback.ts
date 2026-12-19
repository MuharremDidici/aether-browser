import type { AetherAPI } from '@shared/ipc';
import { createAiDomain } from './previewFallback/ai';
import { createDataDomain } from './previewFallback/data';
import { createSecurityDomain } from './previewFallback/security';
import { createShieldDomain } from './previewFallback/shield';
import { createInitialPreviewState } from './previewFallback/state';
import { createSystemDomain } from './previewFallback/system';
import { createTabsDomain } from './previewFallback/tabs';
import { createVaultDomain } from './previewFallback/vault';
import { createWorkspacesDomain } from './previewFallback/workspaces';

/**
 * In-memory dev/test preview fallback used only when running outside the native Rust WebView2 host
 * (e.g. `pnpm dev` in a standard browser or Vitest unit tests).
 */
export function createPreviewFallbackAPI(): AetherAPI {
  const state = createInitialPreviewState();
  return {
    ...createSystemDomain(state),
    ...createTabsDomain(state),
    ...createWorkspacesDomain(state),
    ...createDataDomain(state),
    ...createShieldDomain(state),
    ...createVaultDomain(state),
    ...createSecurityDomain(state),
    ...createAiDomain(state),
  };
}
