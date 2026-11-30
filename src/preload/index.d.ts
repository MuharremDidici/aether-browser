import type { AetherAPI } from '../shared/ipc';

declare global {
  interface Window {
    aether: AetherAPI;
  }
}

export {};
