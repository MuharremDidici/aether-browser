export function getProfileMonogram(name: string, fallback = ''): string {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  if (parts.length >= 2) {
    return `${parts[0]!.charAt(0)}${parts[1]!.charAt(0)}`.toUpperCase();
  }
  const word = parts[0] ?? fallback;
  return word.slice(0, 2).toUpperCase();
}
