import React from 'react';
import { createPortal } from 'react-dom';

/**
 * Portals cutout-aware floating overlays into `#aether-floating-layer` when present,
 * falling back to inline rendering in headless/SSR test environments.
 */
export const FloatingLayerPortal: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  if (typeof document === 'undefined') return <>{children}</>;
  const host = document.getElementById('aether-floating-layer');
  return host ? createPortal(children, host) : <>{children}</>;
};
