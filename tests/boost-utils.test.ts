import React, { useRef } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import {
  DEFAULT_BOOST_CONFIG,
  compileBoostCss,
  isBoostActive,
  normalizeBoostConfig,
} from '../src/renderer/src/services/boostUtils';
import { useFocusTrap } from '../src/renderer/src/hooks/useFocusTrap';

describe('boostUtils', () => {
  it('detects active boost flags and respects enabled=false', () => {
    expect(isBoostActive(null)).toBe(false);
    expect(isBoostActive(undefined)).toBe(false);
    expect(isBoostActive(DEFAULT_BOOST_CONFIG)).toBe(false);
    expect(isBoostActive({ ...DEFAULT_BOOST_CONFIG, grayscale: true })).toBe(true);
    expect(isBoostActive({ ...DEFAULT_BOOST_CONFIG, hideImages: true })).toBe(true);
    expect(isBoostActive({ ...DEFAULT_BOOST_CONFIG, fontScale: 115 })).toBe(true);
    expect(isBoostActive({ ...DEFAULT_BOOST_CONFIG, customCss: '  body {}  ' })).toBe(true);
    expect(isBoostActive({ ...DEFAULT_BOOST_CONFIG, customCss: '   ' })).toBe(false);
    expect(isBoostActive({ ...DEFAULT_BOOST_CONFIG, enabled: false, forceDark: true })).toBe(false);
  });

  it('compiles grayscale, hideImages, readerTint, and skips no-op fontScale=1 or 100', () => {
    expect(compileBoostCss(DEFAULT_BOOST_CONFIG)).toBe('');
    expect(compileBoostCss({ ...DEFAULT_BOOST_CONFIG, fontScale: 1 })).toBe('');

    const css = compileBoostCss({
      ...DEFAULT_BOOST_CONFIG,
      grayscale: true,
      hideImages: true,
      fontScale: 1.5,
      customCss: 'p { margin: 0; }',
    });
    expect(css).toContain('grayscale(1)');
    expect(css).toContain('img, picture, svg, video { opacity: 0.04 !important; }');
    expect(css).toContain('font-size: 150% !important');
    expect(css).toContain('p { margin: 0; }');

    const sepiaViaTint = compileBoostCss({
      ...DEFAULT_BOOST_CONFIG,
      readerTint: 'sepia',
    });
    expect(sepiaViaTint).toContain('sepia(0.28) contrast(0.96)');
  });

  it('normalizes partial and readerTint-only configs cleanly', () => {
    const normalized = normalizeBoostConfig('https://docs.example', {
      readerTint: 'grayscale',
      hideImages: true,
    });
    expect(normalized.host).toBe('https://docs.example');
    expect(normalized.grayscale).toBe(true);
    expect(normalized.sepiaTint).toBe(false);
    expect(normalized.hideImages).toBe(true);
    expect(normalized.enabled).toBe(true);
  });
});

describe('useFocusTrap', () => {
  it('renders cleanly in SSR without window/document errors when open or closed', () => {
    function TrapProbe({ open }: { open: boolean }) {
      const ref = useRef<HTMLDivElement>(null);
      useFocusTrap(open, ref, { onEscape: () => {} });
      return React.createElement('div', { ref }, React.createElement('button', null, 'OK'));
    }

    expect(renderToStaticMarkup(React.createElement(TrapProbe, { open: false }))).toContain('OK');
    expect(renderToStaticMarkup(React.createElement(TrapProbe, { open: true }))).toContain('OK');
  });
});
