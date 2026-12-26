import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Plus, RotateCcw } from 'lucide-react';
import { useI18n } from '../../../i18n';
import { useLatestRef } from '../../../hooks/useLatestRef';
import { useBookmarks, useHostFaviconMap, useToast } from '../../../store/useBrowserStore';
import { isSafeChromeImageSrc } from '../../../utils/format';
import { DEFAULT_DIAL_FALLBACK_COLOR } from '../../../utils/theme';
import { QuickDialForm } from './QuickDialForm';
import { QuickDialTile } from './QuickDialTile';
import { DIAL_COLORS, normalizeQuickDialUrl, type QuickDial } from './ntpTypes';

function extractHostSafe(rawUrl: string): string {
  try {
    return new URL(rawUrl).hostname.toLowerCase().replace(/^www\./, '');
  } catch {
    return '';
  }
}

interface QuickDialGridProps {
  dials: QuickDial[];
  onChangeDials: (next: QuickDial[]) => void;
  onOpenUrl: (url: string) => void;
}

export const QuickDialGrid: React.FC<QuickDialGridProps> = React.memo(({
  dials,
  onChangeDials,
  onOpenUrl,
}) => {
  const { t } = useI18n();
  const { showToast } = useToast();
  const { bookmarks } = useBookmarks();
  const tabHostFaviconMap = useHostFaviconMap();
  const dialsRef = useLatestRef(dials);
  const onChangeDialsRef = useLatestRef(onChangeDials);

  const [addingDial, setAddingDial] = useState(false);
  const [newTitle, setNewTitle] = useState('');
  const [newUrl, setNewUrl] = useState('');
  const [newColor, setNewColor] = useState<string>(DIAL_COLORS[0] ?? DEFAULT_DIAL_FALLBACK_COLOR);
  const [addUrlError, setAddUrlError] = useState('');

  const [editingDialId, setEditingDialId] = useState<string | null>(null);
  const [editTitle, setEditTitle] = useState('');
  const [editUrl, setEditUrl] = useState('');
  const [editColor, setEditColor] = useState<string>(DIAL_COLORS[0] ?? DEFAULT_DIAL_FALLBACK_COLOR);
  const [editUrlError, setEditUrlError] = useState('');

  const [openMenuId, setOpenMenuId] = useState<string | null>(null);
  const [failedFavicons, setFailedFavicons] = useState<Record<string, boolean>>({});
  const [deletedUndo, setDeletedUndo] = useState<{ dial: QuickDial; index: number } | null>(null);
  const undoTimerRef = useRef<number | null>(null);
  const didDragTimerRef = useRef<number | null>(null);

  const [draggedDialId, setDraggedDialId] = useState<string | null>(null);
  const [dragOverDialId, setDragOverDialId] = useState<string | null>(null);
  const didDragRef = useRef(false);
  const dragCleanupRef = useRef<(() => void) | null>(null);
  const gridContainerRef = useRef<HTMLDivElement>(null);
  const menuTriggerRefs = useRef<Record<string, HTMLButtonElement | null>>({});
  const menuRefs = useRef<Record<string, HTMLDivElement | null>>({});

  useEffect(() => {
    const validIds = new Set(dials.map((d) => d.id));
    for (const key of Object.keys(menuTriggerRefs.current)) {
      if (!validIds.has(key)) {
        delete menuTriggerRefs.current[key];
      }
    }
    for (const key of Object.keys(menuRefs.current)) {
      if (!validIds.has(key)) {
        delete menuRefs.current[key];
      }
    }
  }, [dials]);

  useEffect(() => {
    return () => {
      dragCleanupRef.current?.();
      dragCleanupRef.current = null;
      if (undoTimerRef.current !== null) {
        window.clearTimeout(undoTimerRef.current);
        undoTimerRef.current = null;
      }
      if (didDragTimerRef.current !== null) {
        window.clearTimeout(didDragTimerRef.current);
        didDragTimerRef.current = null;
      }
    };
  }, []);

  useEffect(() => {
    if (!openMenuId) return;
    const activeMenu = menuRefs.current[openMenuId];
    const firstItem = activeMenu?.querySelector<HTMLButtonElement>('[role="menuitem"]');
    firstItem?.focus();
    const onPointerDown = (e: MouseEvent) => {
      if (gridContainerRef.current && !gridContainerRef.current.contains(e.target as Node)) {
        setOpenMenuId(null);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        const trigger = menuTriggerRefs.current[openMenuId];
        setOpenMenuId(null);
        trigger?.focus();
      }
    };
    document.addEventListener('mousedown', onPointerDown);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('mousedown', onPointerDown);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [openMenuId]);

  const handleMenuKeyDown = useCallback((e: React.KeyboardEvent<HTMLDivElement>) => {
    const menuItems = Array.from(
      e.currentTarget.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not(:disabled)')
    );
    if (menuItems.length === 0) return;
    const currentIndex = menuItems.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      const nextIndex = currentIndex >= 0 ? (currentIndex + 1) % menuItems.length : 0;
      menuItems[nextIndex]?.focus();
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      const nextIndex =
        currentIndex >= 0
          ? (currentIndex - 1 + menuItems.length) % menuItems.length
          : menuItems.length - 1;
      menuItems[nextIndex]?.focus();
    } else if (e.key === 'Home') {
      e.preventDefault();
      menuItems[0]?.focus();
    } else if (e.key === 'End') {
      e.preventDefault();
      menuItems[menuItems.length - 1]?.focus();
    }
  }, []);

  const hostFaviconMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const [rawHost, fav] of Object.entries(tabHostFaviconMap)) {
      const host = rawHost.toLowerCase().replace(/^www\./, '');
      if (host && isSafeChromeImageSrc(fav) && !map.has(host)) {
        map.set(host, fav);
      }
    }
    for (const bm of bookmarks) {
      if (isSafeChromeImageSrc(bm.favicon)) {
        const host = extractHostSafe(bm.url);
        if (host && !map.has(host)) map.set(host, bm.favicon);
      }
    }
    return map;
  }, [tabHostFaviconMap, bookmarks]);

  const resolveDialFavicon = (dial: QuickDial): string | null => {
    if (isSafeChromeImageSrc(dial.favicon)) return dial.favicon;
    const host = extractHostSafe(dial.url);
    return host ? hostFaviconMap.get(host) ?? null : null;
  };

  const handleAddDial = (e: React.FormEvent) => {
    e.preventDefault();
    const title = newTitle.trim();
    const normalizedUrl = normalizeQuickDialUrl(newUrl);
    if (!title) {
      setAddUrlError(t('newtab.siteNamePlaceholder'));
      return;
    }
    if (!normalizedUrl) {
      setAddUrlError(t('newtab.invalidUrl'));
      return;
    }
    setAddUrlError('');
    const host = extractHostSafe(normalizedUrl);
    const created: QuickDial = {
      id: `d-${Date.now()}`,
      title,
      url: normalizedUrl,
      color: newColor,
      badge: title.slice(0, 2).toUpperCase(),
      favicon: host ? hostFaviconMap.get(host) : undefined,
    };
    onChangeDials([...dials, created]);
    setNewTitle('');
    setNewUrl('');
    setNewColor(DIAL_COLORS[(dials.length + 1) % DIAL_COLORS.length] ?? DEFAULT_DIAL_FALLBACK_COLOR);
    setAddingDial(false);
    showToast(`${t('newtab.addShortcut')}: ${title}`, 'success');
  };

  const handleRemoveDial = (id: string, title: string) => {
    const idx = dials.findIndex((d) => d.id === id);
    const removed = idx >= 0 ? dials[idx] : undefined;
    onChangeDials(dials.filter((d) => d.id !== id));
    setOpenMenuId(null);
    if (editingDialId === id) {
      setEditingDialId(null);
    }
    if (removed) {
      setDeletedUndo({ dial: removed, index: idx });
      if (undoTimerRef.current !== null) {
        window.clearTimeout(undoTimerRef.current);
      }
      undoTimerRef.current = window.setTimeout(() => {
        setDeletedUndo(null);
        undoTimerRef.current = null;
      }, 6000);
    }
    showToast(`${t('common.delete')}: ${title}`, 'info');
  };

  const handleUndoDelete = () => {
    if (!deletedUndo) return;
    if (undoTimerRef.current !== null) {
      window.clearTimeout(undoTimerRef.current);
      undoTimerRef.current = null;
    }
    const next = [...dials];
    const insertAt = Math.max(0, Math.min(deletedUndo.index, next.length));
    next.splice(insertAt, 0, deletedUndo.dial);
    onChangeDials(next);
    setDeletedUndo(null);
  };

  const startEditDial = (dial: QuickDial) => {
    setOpenMenuId(null);
    setAddingDial(false);
    setEditingDialId(dial.id);
    setEditTitle(dial.title);
    setEditUrl(dial.url);
    setEditColor(dial.color || DIAL_COLORS[0] || DEFAULT_DIAL_FALLBACK_COLOR);
    setEditUrlError('');
  };

  const handleSaveEditDial = (e: React.FormEvent) => {
    e.preventDefault();
    if (!editingDialId) return;
    const title = editTitle.trim();
    const normalizedUrl = normalizeQuickDialUrl(editUrl);
    if (!title) {
      setEditUrlError(t('newtab.siteNamePlaceholder'));
      return;
    }
    if (!normalizedUrl) {
      setEditUrlError(t('newtab.invalidUrl'));
      return;
    }
    setEditUrlError('');
    const host = extractHostSafe(normalizedUrl);
    const targetId = editingDialId;
    setFailedFavicons((prev) => {
      if (!prev[targetId]) return prev;
      const copy = { ...prev };
      delete copy[targetId];
      return copy;
    });
    onChangeDials(
      dials.map((d) =>
        d.id === targetId
          ? {
              ...d,
              title,
              url: normalizedUrl,
              color: editColor,
              badge: title.slice(0, 2).toUpperCase(),
              favicon: host ? hostFaviconMap.get(host) : undefined,
            }
          : d
      )
    );
    setEditingDialId(null);
    showToast(t('newtab.shortcutUpdated'), 'success');
  };

  const reorderDials = (fromIndex: number, toIndex: number) => {
    if (
      fromIndex === toIndex ||
      fromIndex < 0 ||
      toIndex < 0 ||
      fromIndex >= dials.length ||
      toIndex >= dials.length
    ) {
      return;
    }
    const next = [...dials];
    const [moved] = next.splice(fromIndex, 1);
    if (!moved) return;
    next.splice(toIndex, 0, moved);
    onChangeDials(next);
    setOpenMenuId(null);
    window.requestAnimationFrame(() => {
      menuTriggerRefs.current[moved.id]?.focus();
    });
  };

  const startPointerDrag = useCallback(
    (e: React.PointerEvent<HTMLElement>, dial: QuickDial) => {
      if (e.button !== 0) return;
      const targetEl = e.target as HTMLElement | null;
      if (targetEl?.closest('button, [data-dial-menu="true"]')) return;

      dragCleanupRef.current?.();
      const startX = e.clientX;
      const startY = e.clientY;
      let active = false;
      let currentOverId: string | null = dial.id;
      let prevUserSelect = '';
      let rafId: number | null = null;
      let lastX = e.clientX;
      let lastY = e.clientY;

      const updateHitTarget = () => {
        rafId = null;
        const hit = document
          .elementsFromPoint(lastX, lastY)
          .find((el): el is HTMLElement => el instanceof HTMLElement && Boolean(el.dataset.dialId));
        const overId = hit?.dataset.dialId ?? null;
        if (overId && overId !== currentOverId) {
          currentOverId = overId;
          setDragOverDialId(overId);
        }
      };

      const onMove = (ev: PointerEvent) => {
        const dx = ev.clientX - startX;
        const dy = ev.clientY - startY;
        lastX = ev.clientX;
        lastY = ev.clientY;
        if (!active) {
          if (Math.hypot(dx, dy) < 6) return;
          active = true;
          didDragRef.current = true;
          setOpenMenuId(null);
          prevUserSelect = document.body.style.userSelect;
          document.body.style.userSelect = 'none';
          setDraggedDialId(dial.id);
          setDragOverDialId(dial.id);
        }
        if (rafId === null) {
          rafId = window.requestAnimationFrame(updateHitTarget);
        }
      };

      const finish = () => {
        if (rafId !== null) {
          window.cancelAnimationFrame(rafId);
          rafId = null;
        }
        window.removeEventListener('pointermove', onMove, true);
        window.removeEventListener('pointerup', onUp, true);
        window.removeEventListener('pointercancel', onCancel, true);
        dragCleanupRef.current = null;
        if (active) {
          document.body.style.userSelect = prevUserSelect;
        }
        setDraggedDialId(null);
        setDragOverDialId(null);
        if (active) {
          if (didDragTimerRef.current !== null) {
            window.clearTimeout(didDragTimerRef.current);
          }
          didDragTimerRef.current = window.setTimeout(() => {
            didDragTimerRef.current = null;
            didDragRef.current = false;
          }, 80);
        }
      };

      const onUp = () => {
        if (active && rafId !== null) {
          window.cancelAnimationFrame(rafId);
          rafId = null;
          updateHitTarget();
        } else if (active) {
          updateHitTarget();
        }
        const dropTargetId = currentOverId;
        finish();
        if (active && dropTargetId && dropTargetId !== dial.id) {
          const currentDials = dialsRef.current;
          const fromIdx = currentDials.findIndex((d) => d.id === dial.id);
          const toIdx = currentDials.findIndex((d) => d.id === dropTargetId);
          if (fromIdx !== -1 && toIdx !== -1 && fromIdx !== toIdx) {
            const copy = [...currentDials];
            const [moved] = copy.splice(fromIdx, 1);
            if (!moved) return;
            copy.splice(toIdx, 0, moved);
            onChangeDialsRef.current(copy);
          }
        }
      };

      const onCancel = () => {
        finish();
      };

      dragCleanupRef.current = finish;
      window.addEventListener('pointermove', onMove, true);
      window.addEventListener('pointerup', onUp, true);
      window.addEventListener('pointercancel', onCancel, true);
    },
    [dialsRef, onChangeDialsRef]
  );

  const handleToggleMenu = useCallback((id: string) => {
    setOpenMenuId((prev) => (prev === id ? null : id));
  }, []);

  const handleCloseMenu = useCallback(() => {
    setOpenMenuId(null);
  }, []);

  const handleFaviconError = useCallback((id: string) => {
    setFailedFavicons((prev) => (prev[id] ? prev : { ...prev, [id]: true }));
  }, []);

  return (
    <div ref={gridContainerRef} className="w-full max-w-2xl mx-auto space-y-5">
      {addingDial && (
        <QuickDialForm
          mode="add"
          title={newTitle}
          url={newUrl}
          color={newColor}
          error={addUrlError}
          onTitleChange={(val) => {
            setNewTitle(val);
            if (addUrlError) setAddUrlError('');
          }}
          onUrlChange={(val) => {
            setNewUrl(val);
            if (addUrlError) setAddUrlError('');
          }}
          onColorChange={setNewColor}
          onSubmit={handleAddDial}
          onCancel={() => {
            setAddingDial(false);
            setNewTitle('');
            setNewUrl('');
            setAddUrlError('');
          }}
          t={t}
        />
      )}

      {editingDialId && (
        <QuickDialForm
          mode="edit"
          title={editTitle}
          url={editUrl}
          color={editColor}
          error={editUrlError}
          onTitleChange={(val) => {
            setEditTitle(val);
            if (editUrlError) setEditUrlError('');
          }}
          onUrlChange={(val) => {
            setEditUrl(val);
            if (editUrlError) setEditUrlError('');
          }}
          onColorChange={setEditColor}
          onSubmit={handleSaveEditDial}
          onCancel={() => {
            setEditingDialId(null);
            setEditUrlError('');
          }}
          t={t}
        />
      )}

      {deletedUndo && (
        <div className="max-w-md mx-auto flex items-center justify-between gap-3 px-3.5 py-2 rounded-ae-md bg-chrome-surface border border-chrome text-caption">
          <span className="text-chrome-muted truncate">
            {t('common.delete')}: <strong className="text-chrome">{deletedUndo.dial.title}</strong>
          </span>
          <button
            type="button"
            onClick={handleUndoDelete}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-ae-sm bg-accent-soft text-accent font-semibold hover:opacity-90 shrink-0"
          >
            <RotateCcw className="w-3 h-3" />
            {t('newtab.undo')}
          </button>
        </div>
      )}

      <div className="grid grid-cols-2 sm:grid-cols-4 gap-3 w-full">
        {dials.map((dial, index) => (
          <QuickDialTile
            key={dial.id}
            dial={dial}
            index={index}
            totalCount={dials.length}
            faviconSrc={resolveDialFavicon(dial)}
            faviconFailed={Boolean(failedFavicons[dial.id])}
            hostLabel={extractHostSafe(dial.url) || dial.url}
            menuOpen={openMenuId === dial.id}
            isDragged={draggedDialId === dial.id}
            isDragOver={dragOverDialId === dial.id}
            didDragRef={didDragRef}
            menuTriggerRef={(el) => {
              menuTriggerRefs.current[dial.id] = el;
            }}
            menuRef={(el) => {
              menuRefs.current[dial.id] = el;
            }}
            onPointerDown={startPointerDrag}
            onOpenUrl={onOpenUrl}
            onCloseMenu={handleCloseMenu}
            onToggleMenu={handleToggleMenu}
            onMenuKeyDown={handleMenuKeyDown}
            onFaviconError={handleFaviconError}
            onEdit={startEditDial}
            onReorder={reorderDials}
            onRemove={handleRemoveDial}
            t={t}
          />
        ))}

        <button
          type="button"
          onClick={() => {
            setOpenMenuId(null);
            setEditingDialId(null);
            setNewTitle('');
            setNewUrl('');
            setAddUrlError('');
            setNewColor(DIAL_COLORS[dials.length % DIAL_COLORS.length] ?? DEFAULT_DIAL_FALLBACK_COLOR);
            setAddingDial((v) => !v);
          }}
          className="group h-[64px] flex items-center gap-3 p-3 rounded-ae-lg border border-dashed border-chrome-strong hover:border-accent text-chrome-muted hover:text-chrome transition-colors text-start"
        >
          <div className="flex items-center justify-center w-10 h-10 rounded-ae-md bg-tonal-surface-low group-hover:bg-accent-soft group-hover:text-accent transition-colors shrink-0">
            <Plus className="w-4 h-4" />
          </div>
          <span className="text-body font-medium truncate">
            {t('common.add')}
          </span>
        </button>
      </div>
    </div>
  );
});
QuickDialGrid.displayName = 'QuickDialGrid';
