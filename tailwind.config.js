import fs from 'node:fs';
import { fileURLToPath } from 'node:url';

const tokensPath = fileURLToPath(new URL('./src/shared/design-tokens.json', import.meta.url));
const tokens = JSON.parse(fs.readFileSync(tokensPath, 'utf8'));

/** @type {import('tailwindcss').Config} */
export default {
  content: ['./src/renderer/**/*.{html,ts,tsx,js,jsx}'],
  darkMode: 'class',
  theme: {
    extend: {
      colors: {
        chrome: {
          DEFAULT: 'rgb(var(--aether-text-rgb) / <alpha-value>)',
          secondary: 'rgb(var(--aether-text-secondary-rgb) / <alpha-value>)',
          bg: 'rgb(var(--aether-bg-rgb) / <alpha-value>)',
          surface: 'rgb(var(--aether-surface-rgb) / <alpha-value>)',
          input: 'rgb(var(--aether-input-rgb) / <alpha-value>)',
          elevated: 'rgb(var(--aether-elevated-rgb) / <alpha-value>)',
          hover: 'rgb(var(--aether-hover-rgb) / <alpha-value>)',
          muted: 'rgb(var(--aether-text-muted-rgb) / <alpha-value>)',
          hibernated: 'rgb(var(--aether-text-hibernated-rgb) / <alpha-value>)',
          protocol: 'rgb(var(--aether-text-protocol-rgb) / <alpha-value>)',
          sidebar: 'var(--aether-sidebar-bg)',
        },
        accent: {
          DEFAULT: 'rgb(var(--aether-accent-rgb) / <alpha-value>)',
          hover: 'var(--aether-accent-hover)',
          fg: 'var(--aether-accent-fg)',
          text: 'rgb(var(--aether-accent-text-rgb) / <alpha-value>)',
        },
        tonal: {
          'surface-low': 'var(--aether-tonal-surface-low)',
          surface: 'var(--aether-tonal-surface)',
          'surface-high': 'var(--aether-tonal-surface-high)',
          'surface-highest': 'var(--aether-tonal-surface-highest)',
          'surface-lowest': 'var(--aether-tonal-surface-lowest)',
          tile: 'var(--aether-tonal-tile, var(--aether-tonal-surface-lowest))',
          indigo: 'var(--aether-tonal-indigo)',
          'indigo-hover': 'var(--aether-tonal-indigo-hover)',
          'on-indigo': 'var(--aether-tonal-on-indigo)',
          teal: 'var(--aether-tonal-teal)',
          'on-teal': 'var(--aether-tonal-on-teal)',
          'teal-soft': 'var(--aether-tonal-teal-soft)',
          'on-teal-soft': 'var(--aether-tonal-on-teal-soft)',
        },
        status: {
          'danger-fg': 'rgb(var(--aether-status-danger-fg-rgb) / <alpha-value>)',
          'danger-bg': 'var(--aether-danger-bg)',
          'danger-border': 'var(--aether-danger-border)',
          'warning-fg': 'rgb(var(--aether-status-warning-fg-rgb) / <alpha-value>)',
          'warning-bg': 'var(--aether-warning-bg)',
          'warning-border': 'var(--aether-warning-border)',
          'warning-dot': 'rgb(var(--aether-warning-dot-rgb) / <alpha-value>)',
          'success-fg': 'rgb(var(--aether-status-success-fg-rgb) / <alpha-value>)',
          'success-bg': 'var(--aether-success-bg)',
          // Reserved for symmetric status.*-border scale (currently raw var() asserted in tests/tunnel-security-and-ui.test.ts)
          'success-border': 'var(--aether-success-border)',
          'info-fg': 'rgb(var(--aether-status-info-fg-rgb) / <alpha-value>)',
          'info-bg': 'var(--aether-info-bg)',
          'info-border': 'var(--aether-info-border)',
          'private-fg': 'rgb(var(--aether-status-private-fg-rgb) / <alpha-value>)',
          'private-bg': 'var(--aether-private-bg)',
          'private-border': 'var(--aether-private-border)',
        },
      },
      textColor: {
        accent: {
          DEFAULT: 'rgb(var(--aether-accent-text-rgb) / <alpha-value>)',
          hover: 'var(--aether-accent-hover)',
          fg: 'var(--aether-accent-fg)',
          text: 'rgb(var(--aether-accent-text-rgb) / <alpha-value>)',
        },
      },
      borderColor: {
        chrome: {
          DEFAULT: 'var(--aether-border)',
          strong: 'var(--aether-border-strong)',
        },
      },
      fontFamily: {
        display: ['"Inter Variable"', '"Segoe UI Variable Display"', '"Segoe UI Variable"', '"Segoe UI"', 'system-ui', '-apple-system', 'sans-serif'],
        sans: ['"Inter Variable"', '"Segoe UI Variable Text"', '"Segoe UI Variable"', '"Segoe UI"', 'system-ui', '-apple-system', 'sans-serif'],
        mono: ['"JetBrains Mono Variable"', '"Cascadia Code"', 'Consolas', 'ui-monospace', 'monospace'],
      },
      fontSize: {
        micro: [tokens.typography.micro, { lineHeight: '1.35' }],
        caption: [tokens.typography.caption, { lineHeight: '1.4' }],
        body: [tokens.typography.body, { lineHeight: '1.45' }],
        subhead: [tokens.typography.subhead, { lineHeight: '1.35' }],
        title: [tokens.typography.title, { lineHeight: '1.25' }],
        heading: [tokens.typography.heading, { lineHeight: '1.2' }],
        display: [tokens.typography.display, { lineHeight: '1.15' }],
      },
      borderRadius: {
        'ae-xs': `var(--r-xs, ${tokens.radius.xs}px)`,
        'ae-sm': `var(--r-sm, ${tokens.radius.sm}px)`,
        'ae-md': `var(--r-md, ${tokens.radius.md}px)`,
        'ae-lg': `var(--r-lg, ${tokens.radius.lg}px)`,
        'ae-xl': `var(--r-xl, ${tokens.radius.xl}px)`,
        'ae-2xl': `var(--r-2xl, ${tokens.radius['2xl']}px)`,
        'ae-pill': `var(--r-pill, ${tokens.radius.pill}px)`,
      },
      boxShadow: {
        'ae-rest': 'var(--aether-shadow-rest)',
        'ae-raised': 'var(--aether-shadow-raised)',
        'ae-flyout': 'var(--aether-shadow-flyout)',
        'ae-modal': 'var(--aether-shadow-modal)',
        'ae-bento': 'var(--aether-shadow-bento)',
        'ae-focus': 'var(--aether-shadow-focus)',
      },
      transitionDuration: {
        'ae-instant': `var(--aether-dur-instant, ${tokens.motion.durInstant})`,
        'ae-micro': `var(--aether-dur-micro, ${tokens.motion.durMicro})`,
        'ae-state': `var(--aether-dur-state, ${tokens.motion.durState})`,
      },
      transitionTimingFunction: {
        'ae-out': `var(--aether-ease-out, ${tokens.motion.easeOut})`,
      },
      zIndex: {
        chromeOverlay: `var(--z-chrome-overlay, ${tokens.zIndex.chromeOverlay})`,
        popover: `var(--z-popover, ${tokens.zIndex.popover})`,
        modal: `var(--z-modal, ${tokens.zIndex.modal})`,
        omnibox: `var(--z-omnibox, ${tokens.zIndex.omnibox})`,
        toast: `var(--z-toast, ${tokens.zIndex.toast})`,
      },
    },
  },
  plugins: [],
};
