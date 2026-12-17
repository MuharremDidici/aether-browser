import React from 'react';

export interface AetherMonogramProps {
  className?: string;
  size?: number;
}

/**
 * Crisp geometric Aether prism/feather monogram (`currentColor`, 1.5px strokes, zero glow).
 */
export const AetherMonogram: React.FC<AetherMonogramProps> = ({ className, size = 16 }) => (
  <svg
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    strokeWidth={1.5}
    strokeLinecap="round"
    strokeLinejoin="round"
    className={className}
    aria-hidden="true"
  >
    <path d="M12 3.25L4.5 20.25" />
    <path d="M12 3.25L19.5 20.25" />
    <path d="M7.75 14.5H16.25" />
    <path d="M12 3.25L15.1 11.1" />
  </svg>
);

export default AetherMonogram;
