import type { SiteBoostConfig } from '@shared/types';

export const DEFAULT_BOOST_CONFIG: SiteBoostConfig = {
  enabled: true,
  forceDark: false,
  fontScale: 100,
  sepiaTint: false,
  grayscale: false,
  hideImages: false,
  readerTint: 'none',
  customCss: '',
};

/** Compiles a `SiteBoostConfig` into an injected CSS stylesheet string. */
export function compileBoostCss(cfg: SiteBoostConfig): string {
  if (cfg.enabled === false) return '';
  const rules: string[] = [];
  const filters: string[] = [];
  if (cfg.forceDark) filters.push('invert(0.92) hue-rotate(180deg)');
  if (cfg.sepiaTint || cfg.readerTint === 'sepia') filters.push('sepia(0.28) contrast(0.96)');
  if (cfg.grayscale || cfg.readerTint === 'grayscale') filters.push('grayscale(1)');
  if (filters.length > 0) {
    rules.push(`html { filter: ${filters.join(' ')} !important; }`);
  }
  if (cfg.forceDark) {
    rules.push(
      `img, video, picture, canvas, svg, [style*="background-image"] { filter: invert(1) hue-rotate(180deg) !important; }`
    );
  }
  if (cfg.fontScale && cfg.fontScale !== 100 && cfg.fontScale !== 1) {
    const pct = cfg.fontScale <= 4 ? Math.round(cfg.fontScale * 100) : cfg.fontScale;
    if (pct !== 100) {
      rules.push(`html { font-size: ${pct}% !important; }`);
    }
  }
  if (cfg.hideImages) {
    rules.push(`img, picture, svg, video { opacity: 0.04 !important; }`);
  }
  if (cfg.customCss && cfg.customCss.trim()) {
    rules.push(cfg.customCss.trim());
  }
  return rules.join('\n');
}

/** Returns true if any visual/CSS override is active on the given boost config. */
export function isBoostActive(cfg?: SiteBoostConfig | null): boolean {
  if (!cfg || cfg.enabled === false) return false;
  return (
    cfg.forceDark ||
    cfg.fontScale !== 100 ||
    cfg.sepiaTint ||
    cfg.grayscale ||
    cfg.hideImages ||
    Boolean(cfg.customCss && cfg.customCss.trim().length > 0)
  );
}

/** Normalizes legacy/partial site boost configs into canonical `SiteBoostConfig`. */
export function normalizeBoostConfig(
  origin: string,
  raw?: Partial<SiteBoostConfig> | null
): SiteBoostConfig {
  const { css: legacyCss, ...rest } = raw ?? {};
  const customCss =
    typeof rest.customCss === 'string' && rest.customCss.length > 0
      ? rest.customCss
      : typeof legacyCss === 'string'
        ? legacyCss
        : '';
  const sepiaTint = Boolean(rest.sepiaTint ?? rest.readerTint === 'sepia');
  const grayscale = Boolean(rest.grayscale ?? rest.readerTint === 'grayscale');
  const readerTint =
    rest.readerTint ?? (sepiaTint ? 'sepia' : grayscale ? 'grayscale' : 'none');
  const rawScale = typeof rest.fontScale === 'number' && Number.isFinite(rest.fontScale) && rest.fontScale > 0
    ? rest.fontScale
    : DEFAULT_BOOST_CONFIG.fontScale;
  const fontScale = rawScale <= 4 ? Math.round(rawScale * 100) : Math.round(rawScale);

  return {
    ...DEFAULT_BOOST_CONFIG,
    ...rest,
    host: rest.host || origin,
    enabled: rest.enabled ?? true,
    fontScale,
    sepiaTint,
    grayscale,
    hideImages: Boolean(rest.hideImages),
    readerTint,
    customCss,
  };
}
