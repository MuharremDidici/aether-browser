import * as React from 'react';
import { useEffect, useRef, type RefObject } from 'react';

const hasLayoutEffect =
  typeof window !== 'undefined' &&
  Object.keys(React).includes('useLayoutEffect') &&
  typeof React.useLayoutEffect === 'function';

const useIsomorphicLayoutEffect = hasLayoutEffect ? React.useLayoutEffect : useEffect;

/**
 * React 19 concurrent-safe ref that stays synchronized with `value` in a layout effect
 * instead of mutating `ref.current` during render.
 */
export function useLatestRef<T>(value: T): RefObject<T> {
  const ref = useRef<T>(value);
  useIsomorphicLayoutEffect(() => {
    ref.current = value;
  }, [value]);
  return ref;
}
