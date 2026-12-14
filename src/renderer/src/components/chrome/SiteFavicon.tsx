import React, { useEffect, useState } from 'react';
import { Globe } from 'lucide-react';
import { isSafeChromeImageSrc } from '../../utils/format';

export interface SiteFaviconProps {
  src?: string;
  className?: string;
  fallback?: React.ReactNode;
}

/**
 * Renders a validated chrome favicon image with automatic error-state reset and fallback rendering.
 */
export const SiteFavicon: React.FC<SiteFaviconProps> = ({
  src,
  className = 'w-3.5 h-3.5 rounded-sm object-contain shrink-0',
  fallback,
}) => {
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [src]);

  if (isSafeChromeImageSrc(src) && !failed) {
    return (
      <img
        src={src}
        alt=""
        className={className}
        loading="lazy"
        onError={() => setFailed(true)}
      />
    );
  }

  return <>{fallback ?? <Globe className="w-3.5 h-3.5 text-chrome-muted shrink-0" />}</>;
};
