export const MIN_MASTER_PASSWORD_LENGTH = 10;

export function normalizeTimestampMs(ts?: number | null): number {
  if (!ts || !Number.isFinite(ts)) return 0;
  // Handle either Unix seconds or milliseconds
  return ts < 1_000_000_000_000 ? ts * 1000 : ts;
}

export function scorePasswordStrength(pwd: string): {
  level: 0 | 1 | 2 | 3 | 4;
  bits: number;
} {
  if (!pwd) return { level: 0, bits: 0 };
  let pool = 0;
  const hasLower = /[a-z]/.test(pwd);
  const hasUpper = /[A-Z]/.test(pwd);
  const hasDigits = /[0-9]/.test(pwd);
  const hasSymbols = /[^A-Za-z0-9]/.test(pwd);
  if (hasLower) pool += 26;
  if (hasUpper) pool += 26;
  if (hasDigits) pool += 10;
  if (hasSymbols) pool += 24;
  const bits = pool > 0 ? Math.round(pwd.length * Math.log2(pool)) : 0;

  let score = 0;
  if (pwd.length >= MIN_MASTER_PASSWORD_LENGTH) score++;
  if (pwd.length >= 14) score++;
  if (hasLower && hasUpper) score++;
  if (hasDigits && hasSymbols) score++;
  else if ((hasDigits || hasSymbols) && pwd.length >= MIN_MASTER_PASSWORD_LENGTH) score++;

  const level = Math.min(4, Math.max(1, score)) as 1 | 2 | 3 | 4;
  return {
    level: pwd.length < MIN_MASTER_PASSWORD_LENGTH ? (Math.min(level, 1) as 1) : level,
    bits,
  };
}

export function formatTotpDisplay(code: string): string {
  const clean = code.replace(/\s+/g, '');
  if (clean.length === 6) return `${clean.slice(0, 3)} ${clean.slice(3)}`;
  return clean;
}
