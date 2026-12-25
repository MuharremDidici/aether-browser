import { useEffect, type RefObject } from 'react';

/**
 * Shared DOM ref-count attribute coordinated with `ModalShell` and `AnchoredPopover`
 * so overlapping modals/popovers safely nest `inert` background suppression.
 */
export const INERT_DEPTH_ATTR = 'data-aether-inert-depth';

/**
 * Marks all non-utility sibling subtrees above `activeNode` (up to `document.body`)
 * as `inert` using a ref-counted DOM attribute, returning a cleanup callback.
 */
export function markBackgroundInert(activeNode: HTMLElement): () => void {
  if (typeof document === 'undefined' || !document.body) {
    return () => {};
  }
  const marked: HTMLElement[] = [];
  let cursor: HTMLElement | null = activeNode;
  while (cursor && cursor !== document.body && cursor.parentElement) {
    const parent: HTMLElement = cursor.parentElement;
    for (const child of Array.from(parent.children)) {
      if (!(child instanceof HTMLElement)) continue;
      if (child === cursor) continue;
      const tag = child.tagName;
      if (tag === 'SCRIPT' || tag === 'STYLE' || tag === 'LINK') continue;
      const depth = Number(child.getAttribute(INERT_DEPTH_ATTR) ?? '0');
      child.setAttribute(INERT_DEPTH_ATTR, String(depth + 1));
      if (depth === 0) {
        child.setAttribute('inert', '');
      }
      marked.push(child);
    }
    cursor = parent;
  }
  return () => {
    for (const el of marked) {
      const depth = Number(el.getAttribute(INERT_DEPTH_ATTR) ?? '1') - 1;
      if (depth <= 0) {
        el.removeAttribute(INERT_DEPTH_ATTR);
        el.removeAttribute('inert');
      } else {
        el.setAttribute(INERT_DEPTH_ATTR, String(depth));
      }
    }
  };
}

/**
 * Ref-counted hook that marks background DOM subtrees `inert` while `active` is true.
 */
export function useModalInert(active: boolean, rootRef: RefObject<HTMLElement | null>): void {
  useEffect(() => {
    if (!active || typeof window === 'undefined') return;
    const node = rootRef.current;
    if (!node) return;
    return markBackgroundInert(node);
  }, [active, rootRef]);
}
