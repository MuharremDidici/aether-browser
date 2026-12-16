/**
 * Temporarily pins `globalThis.navigator.language` inside deterministic locale tests
 * so CI runners with `en-US` system locales render the expected locale dictionary.
 */
export function pinNavigatorLanguage(lang: string): () => void {
  const original = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  const baseNavigator =
    typeof globalThis.navigator === 'object' && globalThis.navigator !== null
      ? globalThis.navigator
      : {};
  Object.defineProperty(globalThis, 'navigator', {
    configurable: true,
    writable: true,
    value: { ...baseNavigator, language: lang },
  });
  return () => {
    if (original) {
      Object.defineProperty(globalThis, 'navigator', original);
    } else {
      delete (globalThis as Record<string, unknown>).navigator;
    }
  };
}
