import React, { useState } from 'react';
import {
  Activity,
  AlertTriangle,
  Bookmark,
  Clock,
  Download,
  Globe,
  KeyRound,
  Loader2,
  Moon,
  Puzzle,
  Settings,
  Users,
} from 'lucide-react';
import { getHostname, isInternalUrl, isSafeChromeImageSrc } from '../../utils/format';

export type SiteFaviconSize = 'xs' | 'sm' | 'md' | 'lg';

export interface SiteFaviconProps {
  src?: string;
  url?: string;
  title?: string;
  size?: SiteFaviconSize;
  framed?: boolean;
  /** Render inside an already-framed tile without a second inner border box. */
  borderless?: boolean;
  isLoading?: boolean;
  isHibernated?: boolean;
  isSuspended?: boolean;
  reducedMotion?: boolean;
  className?: string;
  fallback?: React.ReactNode;
}

const ICON_SIZE_CLASS: Record<SiteFaviconSize, string> = {
  xs: 'w-3 h-3',
  sm: 'w-3.5 h-3.5',
  md: 'w-4 h-4',
  lg: 'w-5 h-5',
};

const FRAME_SIZE_CLASS: Record<SiteFaviconSize, string> = {
  xs: 'w-4 h-4',
  sm: 'w-[18px] h-[18px]',
  md: 'w-[22px] h-[22px]',
  lg: 'w-7 h-7',
};

const BADGE_SIZE_CLASS: Record<SiteFaviconSize, string> = {
  xs: 'w-3.5 h-3.5 rounded-ae-xs text-caption',
  sm: 'w-4 h-4 rounded-ae-sm text-caption',
  md: 'w-[18px] h-[18px] rounded-ae-sm text-caption',
  lg: 'w-6 h-6 rounded-ae-md text-caption',
};

/**
 * Refined geometric Aether prism/spark page mark (`currentColor`, balanced strokes at 12-20px).
 */
export const AetherPageMark: React.FC<{ className?: string }> = ({
  className = 'w-3.5 h-3.5 text-accent',
}) => (
  <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" className={className}>
    <path
      d="M8 1.8L2.9 13.4H5.35L6.5 10.65H9.5L10.65 13.4H13.1L8 1.8Z"
      stroke="currentColor"
      strokeWidth="1.45"
      strokeLinejoin="round"
    />
    <path
      d="M5.75 9.1H10.25"
      stroke="currentColor"
      strokeWidth="1.35"
      strokeLinecap="round"
    />
    <circle cx="8" cy="5.65" r="0.85" fill="currentColor" />
  </svg>
);

function getInternalPageHost(url: string): string {
  return (url.replace(/^aether:\/\//i, '').split(/[/?#]/)[0] ?? '').toLowerCase();
}

function replaceTextAccentWithDanger(className: string): string {
  const cleaned = className.replace(/\btext-accent\b/g, '').trim();
  return `${cleaned} text-[var(--aether-danger-fg)]`.trim();
}

/**
 * Renders distinct vector chrome icons for every `aether://` internal route.
 */
export function renderInternalPageIcon(
  url: string,
  className = 'w-3.5 h-3.5 text-accent'
): React.ReactNode {
  const host = getInternalPageHost(url);
  switch (host) {
    case 'error':
      return (
        <AlertTriangle
          aria-hidden="true"
          className={replaceTextAccentWithDanger(className)}
          strokeWidth={1.75}
        />
      );
    case 'settings':
      return <Settings aria-hidden="true" className={className} strokeWidth={1.75} />;
    case 'vault':
      return <KeyRound aria-hidden="true" className={className} strokeWidth={1.75} />;
    case 'downloads':
      return <Download aria-hidden="true" className={className} strokeWidth={1.75} />;
    case 'history':
      return <Clock aria-hidden="true" className={className} strokeWidth={1.75} />;
    case 'bookmarks':
      return <Bookmark aria-hidden="true" className={className} strokeWidth={1.75} />;
    case 'extensions':
      return <Puzzle aria-hidden="true" className={className} strokeWidth={1.75} />;
    case 'performance':
      return <Activity aria-hidden="true" className={className} strokeWidth={1.75} />;
    case 'profiles':
      return <Users aria-hidden="true" className={className} strokeWidth={1.75} />;
    default:
      return <AetherPageMark className={className} />;
  }
}

function extractCleanHost(url?: string): string {
  if (!url) return '';
  const host = getHostname(url).trim().toLowerCase();
  if (!host || host.startsWith('aether://') || host.startsWith('about:') || host === 'data:') {
    return '';
  }
  return host.replace(/^(www|m|mobile|web)\./, '');
}

function extractMonogramSeed(cleanHost: string, title?: string): {
  letters: string;
  hashSeed: string;
} | null {
  if (cleanHost) {
    const primary = cleanHost.split('.')[0]?.replace(/[^a-z0-9çğıöşü]/gi, '') ?? '';
    if (primary) {
      return {
        letters: primary.charAt(0).toUpperCase(),
        hashSeed: cleanHost,
      };
    }
  }
  const cleanTitle = (title ?? '').trim().replace(/^[^\p{L}\p{N}]+/u, '');
  if (cleanTitle) {
    return {
      letters: cleanTitle.charAt(0).toUpperCase(),
      hashSeed: cleanTitle.toLowerCase(),
    };
  }
  return null;
}

function hashToneIndex(seed: string): number {
  let hash = 0;
  for (let i = 0; i < seed.length; i++) {
    hash = (hash * 31 + seed.charCodeAt(i)) | 0;
  }
  return Math.abs(hash) % 8;
}

interface CuratedGlyphMatch {
  node: (iconClass: string) => React.ReactNode;
  isSelfBadged?: boolean;
}

function renderCuratedBrandGlyph(cleanHost: string): CuratedGlyphMatch | null {
  if (!cleanHost) return null;

  // YouTube (desktop, mobile, short links, Music)
  if (
    cleanHost === 'youtube.com' ||
    cleanHost.endsWith('.youtube.com') ||
    cleanHost === 'youtu.be'
  ) {
    return {
      isSelfBadged: true,
      node: (cls) => (
        <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" className={cls}>
          <rect x="0.75" y="2.6" width="14.5" height="10.8" rx="3.2" fill="#e11d2e" />
          <path d="M6.6 5.5L10.9 8L6.6 10.5V5.5Z" fill="#ffffff" />
        </svg>
      ),
    };
  }

  // GitHub
  if (cleanHost === 'github.com' || cleanHost.endsWith('.github.com')) {
    return {
      isSelfBadged: false,
      node: (cls) => (
        <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" className={cls}>
          <path
            fill="currentColor"
            fillRule="evenodd"
            clipRule="evenodd"
            d="M8 1.5a6.5 6.5 0 0 0-2.05 12.67c.32.06.44-.14.44-.31v-1.1c-1.81.39-2.19-.87-2.19-.87-.3-.75-.72-.95-.72-.95-.59-.4.04-.39.04-.39.65.05 1 .67 1 .67.58.99 1.52.71 1.89.54.06-.42.23-.71.41-.87-1.44-.16-2.96-.72-2.96-3.22 0-.71.25-1.29.67-1.75-.07-.16-.29-.82.06-1.72 0 0 .55-.17 1.79.67a6.2 6.2 0 0 1 3.26 0c1.24-.84 1.79-.67 1.79-.67.35.9.13 1.56.06 1.72.42.46.67 1.04.67 1.75 0 2.51-1.52 3.06-2.97 3.22.23.2.44.6.44 1.2v1.78c0 .17.12.37.44.31A6.5 6.5 0 0 0 8 1.5Z"
          />
        </svg>
      ),
    };
  }

  // X / Twitter
  if (cleanHost === 'x.com' || cleanHost === 'twitter.com' || cleanHost.endsWith('.twitter.com')) {
    return {
      isSelfBadged: false,
      node: (cls) => (
        <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" className={cls}>
          <path
            d="M3 2.5H5.7L8.4 6.3L11.7 2.5H13.2L9.1 7.25L13.5 13.5H10.8L7.75 9.15L4.05 13.5H2.55L7.05 8.2L3 2.5Z"
            fill="currentColor"
          />
        </svg>
      ),
    };
  }

  // Gmail / Mail
  if (
    cleanHost === 'mail.google.com' ||
    cleanHost.startsWith('outlook.') ||
    cleanHost === 'mail.proton.me' ||
    cleanHost === 'proton.me'
  ) {
    return {
      isSelfBadged: true,
      node: (cls) => (
        <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" className={cls}>
          <rect
            x="1.25"
            y="3"
            width="13.5"
            height="10"
            rx="2.2"
            fill="var(--aether-info-bg)"
            stroke="var(--aether-info-fg)"
            strokeWidth="1.25"
          />
          <path
            d="M2.2 4.5L8 8.75L13.8 4.5"
            stroke="var(--aether-info-fg)"
            strokeWidth="1.25"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      ),
    };
  }

  // Google Search
  if (cleanHost === 'google.com' || /^google\.[a-z.]{2,6}$/.test(cleanHost)) {
    return {
      isSelfBadged: true,
      node: (cls) => (
        <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" className={cls}>
          <path
            d="M13.5 8.15c0-.4-.03-.78-.1-1.15H8v2.2h3.1c-.13.7-.54 1.3-1.15 1.7v1.4h1.85c1.08-.99 1.7-2.46 1.7-4.15Z"
            fill="#4285f4"
          />
          <path
            d="M8 13.75c1.55 0 2.85-.51 3.8-1.39l-1.85-1.4c-.51.35-1.17.56-1.95.56-1.5 0-2.77-1.01-3.22-2.37H2.87v1.45A5.75 5.75 0 0 0 8 13.75Z"
            fill="#34a853"
          />
          <path
            d="M4.78 9.15a3.45 3.45 0 0 1 0-2.2V5.5H2.87a5.75 5.75 0 0 0 0 5.1l1.91-1.45Z"
            fill="#fbbc05"
          />
          <path
            d="M8 4.48c.84 0 1.6.29 2.2.86l1.64-1.64A5.53 5.53 0 0 0 8 2.25a5.75 5.75 0 0 0-5.13 3.25l1.91 1.45C5.23 5.59 6.5 4.48 8 4.48Z"
            fill="#ea4335"
          />
        </svg>
      ),
    };
  }

  // Google Docs / Notion
  if (
    cleanHost === 'docs.google.com' ||
    cleanHost === 'notion.so' ||
    cleanHost.endsWith('.notion.so') ||
    cleanHost.endsWith('.notion.site')
  ) {
    return {
      isSelfBadged: false,
      node: (cls) => (
        <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" className={cls}>
          <rect
            x="2.5"
            y="1.75"
            width="11"
            height="12.5"
            rx="2"
            stroke="currentColor"
            strokeWidth="1.35"
          />
          <path
            d="M5.25 5.5H10.75M5.25 8H10.75M5.25 10.5H8.5"
            stroke="currentColor"
            strokeWidth="1.3"
            strokeLinecap="round"
          />
        </svg>
      ),
    };
  }

  // Reddit
  if (cleanHost === 'reddit.com' || cleanHost.endsWith('.reddit.com')) {
    return {
      isSelfBadged: true,
      node: (cls) => (
        <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" className={cls}>
          <circle cx="8" cy="8" r="6.75" fill="#ea580c" />
          <circle cx="8" cy="8.9" r="3.4" fill="#ffffff" />
          <circle cx="6.7" cy="8.65" r="0.65" fill="#ea580c" />
          <circle cx="9.3" cy="8.65" r="0.65" fill="#ea580c" />
          <path
            d="M8.5 5.5L9.35 3.65L11.1 4.1"
            stroke="#ffffff"
            strokeWidth="1.1"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      ),
    };
  }

  // Spotify
  if (cleanHost === 'spotify.com' || cleanHost.endsWith('.spotify.com')) {
    return {
      isSelfBadged: true,
      node: (cls) => (
        <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" className={cls}>
          <circle cx="8" cy="8" r="6.75" fill="#16a34a" />
          <path
            d="M4.8 6.4c2.1-.6 4.7-.45 6.6.6M5.35 8.6c1.75-.45 3.8-.32 5.35.5M5.9 10.7c1.3-.3 2.85-.2 4 .42"
            stroke="#ffffff"
            strokeWidth="1.25"
            strokeLinecap="round"
          />
        </svg>
      ),
    };
  }

  // Discord
  if (cleanHost === 'discord.com' || cleanHost.endsWith('.discord.com')) {
    return {
      isSelfBadged: true,
      node: (cls) => (
        <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" className={cls}>
          <rect x="1.25" y="1.25" width="13.5" height="13.5" rx="3.5" fill="#5865f2" />
          <path
            d="M4.8 10.6c1 .75 2.1.95 3.2.95s2.2-.2 3.2-.95c.4-1.85.15-3.6-.55-4.9a6.4 6.4 0 0 0-1.9-.6l-.3.65a5.5 5.5 0 0 0-.9 0l-.3-.65a6.4 6.4 0 0 0-1.9.6c-.7 1.3-.95 3.05-.55 4.9Z"
            fill="#ffffff"
          />
          <circle cx="6.55" cy="8.55" r="0.7" fill="#5865f2" />
          <circle cx="9.45" cy="8.55" r="0.7" fill="#5865f2" />
        </svg>
      ),
    };
  }

  // Stack Overflow
  if (cleanHost === 'stackoverflow.com' || cleanHost.endsWith('.stackoverflow.com')) {
    return {
      isSelfBadged: false,
      node: (cls) => (
        <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" className={cls}>
          <path
            d="M3.25 9.75V13.25H12.25V9.75"
            stroke="currentColor"
            strokeWidth="1.4"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
          <path
            d="M5.25 11H10.25M5.45 8.55L10.35 9.45M6.1 6.1L10.55 8.05M7.35 3.9L11.05 6.85"
            stroke="#ea580c"
            strokeWidth="1.3"
            strokeLinecap="round"
          />
        </svg>
      ),
    };
  }

  // Figma
  if (cleanHost === 'figma.com' || cleanHost.endsWith('.figma.com')) {
    return {
      isSelfBadged: true,
      node: (cls) => (
        <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" className={cls}>
          <rect x="4" y="1.5" width="4" height="4" rx="2" fill="#f24e1e" />
          <rect x="8" y="1.5" width="4" height="4" rx="2" fill="#ff7262" />
          <rect x="4" y="5.5" width="4" height="4" rx="2" fill="#a259ff" />
          <circle cx="10" cy="7.5" r="2" fill="#1abcfe" />
          <path d="M4 11.5a2 2 0 0 1 2-2h2v2a2 2 0 1 1-4 0Z" fill="#0acf83" />
        </svg>
      ),
    };
  }

  // Linear (filled indigo-violet circle with crisp lower-left diagonal white bands)
  if (cleanHost === 'linear.app' || cleanHost.endsWith('.linear.app')) {
    return {
      isSelfBadged: true,
      node: (cls) => (
        <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" className={cls}>
          <circle cx="8" cy="8" r="6.75" fill="#5e6ad2" />
          <path
            d="M3.15 9.15L6.85 12.85M2.65 6.8L9.2 13.35M4.55 5.1L10.9 11.45"
            stroke="#ffffff"
            strokeWidth="1.2"
            strokeLinecap="round"
          />
        </svg>
      ),
    };
  }

  // Wikipedia
  if (cleanHost.endsWith('wikipedia.org')) {
    return {
      isSelfBadged: false,
      node: (cls) => (
        <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" className={cls}>
          <path
            d="M2.2 4.2L4.95 12L7.35 6.3L9.75 12L12.5 4.2"
            stroke="currentColor"
            strokeWidth="1.35"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
          <path
            d="M1.4 4.2H3.6M6.35 4.2H8.35M11.15 4.2H13.3"
            stroke="currentColor"
            strokeWidth="1.15"
            strokeLinecap="round"
          />
        </svg>
      ),
    };
  }

  // Rust / Crates.io
  if (
    cleanHost === 'rust-lang.org' ||
    cleanHost.endsWith('.rust-lang.org') ||
    cleanHost === 'crates.io'
  ) {
    return {
      isSelfBadged: false,
      node: (cls) => (
        <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" className={cls}>
          <path
            d="M8 1.9L13.1 4.85V10.75L8 13.7L2.9 10.75V4.85L8 1.9Z"
            stroke="#c2410c"
            strokeWidth="1.35"
            strokeLinejoin="round"
          />
          <circle cx="8" cy="7.8" r="2.2" stroke="currentColor" strokeWidth="1.3" />
        </svg>
      ),
    };
  }

  // npm
  if (cleanHost === 'npmjs.com' || cleanHost.endsWith('.npmjs.com')) {
    return {
      isSelfBadged: true,
      node: (cls) => (
        <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" className={cls}>
          <rect x="1.5" y="1.5" width="13" height="13" rx="2.2" fill="#cb3837" />
          <path d="M4.2 12V4.5H11.8V12H9.6V6.6H8V12H4.2Z" fill="#ffffff" />
        </svg>
      ),
    };
  }

  // Twitch
  if (cleanHost === 'twitch.tv' || cleanHost.endsWith('.twitch.tv')) {
    return {
      isSelfBadged: true,
      node: (cls) => (
        <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" className={cls}>
          <path d="M3 1.75H13.5V9.4L10.3 12.6H7.6L5.5 14.25V12.6H3V1.75Z" fill="#9146ff" />
          <rect x="6.5" y="4.75" width="1.35" height="3.8" rx="0.4" fill="#ffffff" />
          <rect x="9.75" y="4.75" width="1.35" height="3.8" rx="0.4" fill="#ffffff" />
        </svg>
      ),
    };
  }

  // MDN Web Docs
  if (cleanHost === 'developer.mozilla.org') {
    return {
      isSelfBadged: false,
      node: (cls) => (
        <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" className={cls}>
          <path
            d="M5.2 4.5L2 8L5.2 11.5M10.8 4.5L14 8L10.8 11.5M9.1 3.5L6.9 12.5"
            stroke="currentColor"
            strokeWidth="1.35"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      ),
    };
  }

  return null;
}

/**
 * Unified, CSP-safe chrome favicon renderer with:
 * - Zero-flicker `failedSrc` tracking (never stuck after navigation/cache hydration)
 * - Strict `isSafeChromeImageSrc` validation for all `<img>` URLs
 * - Full `aether://` internal page support (including distinct `error` alert icon)
 * - Optional optical luminance-safe micro-frame (`framed`) for dark/pale brand logos
 * - Curated geometric brand marks & dual-polarity soft-tinted squircle monograms
 */
export const SiteFavicon: React.FC<SiteFaviconProps> = ({
  src,
  url,
  title,
  size = 'sm',
  framed = false,
  borderless = false,
  isLoading = false,
  isHibernated = false,
  isSuspended = false,
  reducedMotion = false,
  className,
  fallback,
}) => {
  const [failedSrc, setFailedSrc] = useState<string | null>(null);

  const iconSizeClass = ICON_SIZE_CLASS[size];
  const frameSizeClass = FRAME_SIZE_CLASS[size];
  const badgeSizeClass = BADGE_SIZE_CLASS[size];
  const suspendedImgOpacity = isSuspended && !isHibernated ? 'opacity-70' : '';

  const wrapOpticalFrame = (
    content: React.ReactNode,
    toneClass = ''
  ): React.ReactNode => {
    if (!framed) return content;
    const effectiveTone = borderless ? 'aether-favicon-frame-bare' : toneClass;
    return (
      <span
        className={`aether-favicon-frame ${frameSizeClass} ${
          isSuspended && !isHibernated ? 'aether-favicon-suspended' : ''
        } ${effectiveTone} ${className ?? ''}`.trim()}
      >
        {content}
        {isSuspended && !isHibernated && (
          <Moon
            aria-hidden="true"
            className="absolute -bottom-0.5 -end-0.5 w-2.5 h-2.5 text-chrome-muted bg-chrome-surface rounded-full p-[0.5px]"
            strokeWidth={1.75}
          />
        )}
      </span>
    );
  };

  // 1. Loading spinner
  if (isLoading) {
    const spinner = (
      <Loader2
        aria-hidden="true"
        className={`${framed ? iconSizeClass : (className ?? iconSizeClass)} text-accent shrink-0 ${
          reducedMotion ? '' : 'animate-spin motion-reduce:animate-none'
        }`.trim()}
        strokeWidth={1.75}
      />
    );
    return wrapOpticalFrame(spinner);
  }

  // 2. Hibernated moon state
  if (isHibernated) {
    const moon = (
      <Moon
        aria-hidden="true"
        className={`${framed ? iconSizeClass : (className ?? iconSizeClass)} text-[var(--aether-warning-fg)] shrink-0`.trim()}
        strokeWidth={1.75}
      />
    );
    return wrapOpticalFrame(moon, 'aether-favicon-frame-hibernated');
  }

  // 3. Internal aether:// routes (including error, newtab, settings, vault, ...)
  if (url && isInternalUrl(url)) {
    const internalHost = getInternalPageHost(url);
    const isError = internalHost === 'error';
    const internalClass = framed
      ? `${iconSizeClass} shrink-0 ${isError ? 'text-[var(--aether-danger-fg)]' : 'text-accent'}`
      : `${className ?? `${iconSizeClass} shrink-0`} ${
          isError ? 'text-[var(--aether-danger-fg)]' : 'text-accent'
        }`.trim();
    return wrapOpticalFrame(
      renderInternalPageIcon(url, internalClass),
      isError ? 'aether-favicon-frame-error' : 'aether-favicon-frame-internal'
    );
  }

  // 4. Validated real favicon image (zero lazy-load stall, zero sticky error state)
  if (isSafeChromeImageSrc(src) && failedSrc !== src) {
    const imgClass = framed
      ? `${iconSizeClass} rounded-ae-xs object-contain shrink-0 ${suspendedImgOpacity}`.trim()
      : `${className ?? `${iconSizeClass} rounded-ae-sm object-contain shrink-0`} ${suspendedImgOpacity}`.trim();
    return wrapOpticalFrame(
      <img
        src={src}
        alt=""
        decoding="async"
        draggable={false}
        className={imgClass}
        onError={() => setFailedSrc(src)}
      />,
      'aether-favicon-frame-image'
    );
  }

  // 5. Curated geometric brand glyphs & dual-polarity soft-tinted squircle monograms
  const cleanHost = extractCleanHost(url);
  const curated = renderCuratedBrandGlyph(cleanHost);
  if (curated) {
    const glyphNode = curated.node(
      framed
        ? `${iconSizeClass} shrink-0 ${suspendedImgOpacity}`.trim()
        : `${className ?? `${iconSizeClass} shrink-0`} ${suspendedImgOpacity}`.trim()
    );
    return wrapOpticalFrame(
      glyphNode,
      curated.isSelfBadged ? 'aether-favicon-frame-bare' : ''
    );
  }

  const seed = extractMonogramSeed(cleanHost, title);
  if (seed) {
    const toneIdx = hashToneIndex(seed.hashSeed);
    const badge = (
      <span
        aria-hidden="true"
        className={`aether-favicon-badge aether-favicon-tone-${toneIdx} ${
          framed ? badgeSizeClass : `${badgeSizeClass} ${className ?? ''}`
        } ${suspendedImgOpacity}`.trim()}
      >
        <span className="aether-favicon-monogram">{seed.letters}</span>
      </span>
    );
    return framed ? (
      <span
        className={`relative inline-flex items-center justify-center shrink-0 ${frameSizeClass} ${
          borderless ? 'aether-favicon-frame aether-favicon-frame-bare' : ''
        } ${
          isSuspended && !isHibernated ? 'aether-favicon-suspended' : ''
        } ${className ?? ''}`.trim()}
      >
        {badge}
        {isSuspended && !isHibernated && (
          <Moon
            aria-hidden="true"
            className="absolute -bottom-0.5 -end-0.5 w-2.5 h-2.5 text-chrome-muted bg-chrome-surface rounded-full p-[0.5px]"
            strokeWidth={1.75}
          />
        )}
      </span>
    ) : (
      badge
    );
  }

  // 6. Explicit caller fallback or minimal globe
  if (fallback !== undefined) {
    return <>{fallback}</>;
  }

  return wrapOpticalFrame(
    <Globe
      aria-hidden="true"
      className={`${framed ? iconSizeClass : (className ?? iconSizeClass)} text-chrome-muted shrink-0 ${suspendedImgOpacity}`.trim()}
      strokeWidth={1.75}
    />
  );
};

SiteFavicon.displayName = 'SiteFavicon';
