export function normalizeDomainInput(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return '';
  try {
    const withScheme = /^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//.test(trimmed)
      ? trimmed
      : `https://${trimmed}`;
    return new URL(withScheme).hostname.replace(/\.+$/, '').toLowerCase();
  } catch {
    const hostPart =
      (trimmed.replace(/^https?:\/\//i, '').split('/')[0] ?? '').split(':')[0] ?? '';
    return hostPart.replace(/\.+$/, '').toLowerCase();
  }
}

export function isValidHttpsUrl(raw: string): boolean {
  const trimmed = raw.trim();
  if (!/^https:\/\//i.test(trimmed)) return false;
  try {
    const u = new URL(trimmed);
    return u.protocol === 'https:' && u.hostname.length > 0;
  } catch {
    return false;
  }
}
