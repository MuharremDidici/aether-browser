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
          'surface-2': 'rgb(var(--aether-surface-2-rgb) / <alpha-value>)',
          input: 'rgb(var(--aether-input-rgb) / <alpha-value>)',
          elevated: 'rgb(var(--aether-elevated-rgb) / <alpha-value>)',
          hover: 'rgb(var(--aether-hover-rgb) / <alpha-value>)',
          muted: 'rgb(var(--aether-text-muted-rgb) / <alpha-value>)',
        },
        accent: {
          DEFAULT: 'rgb(var(--aether-accent-rgb) / <alpha-value>)',
          hover: 'var(--aether-accent-hover)',
          fg: 'var(--aether-accent-fg)',
          text: 'var(--aether-accent-text)',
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
          'indigo-fg': 'var(--aether-tonal-indigo-fg)',
          'on-indigo': 'var(--aether-tonal-on-indigo)',
          teal: 'var(--aether-tonal-teal)',
          'teal-soft': 'var(--aether-tonal-teal-soft)',
          'on-teal-soft': 'var(--aether-tonal-on-teal-soft)',
        },
      },
      textColor: {
        accent: {
          DEFAULT: 'var(--aether-accent-text, var(--aether-accent))',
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
      borderRadius: {
        'r-xs': 'var(--r-xs, 4px)',
        'r-sm': 'var(--r-sm, 6px)',
        'r-md': 'var(--r-md, 8px)',
        'r-lg': 'var(--r-lg, 12px)',
        'r-xl': 'var(--r-xl, 16px)',
        'r-2xl': 'var(--r-2xl, 18px)',
      },
      zIndex: {
        popover: 'var(--z-popover, 40)',
        modal: 'var(--z-modal, 50)',
        omnibox: 'var(--z-omnibox, 55)',
        toast: 'var(--z-toast, 60)',
      },
    },
  },
  plugins: [],
};
