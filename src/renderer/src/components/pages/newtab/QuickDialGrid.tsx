import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ChevronLeft,
  ChevronRight,
  Edit2,
  Globe,
  MoreHorizontal,
  Plus,
  RotateCcw,
  Trash2,
} from 'lucide-react';
import { useI18n } from '../../../i18n';
import { useBookmarks, useTabsCore, useToast } from '../../../store/useBrowserStore';
import { isSafeChromeImageSrc } from '../../../utils/format';
import { getContrastTextColor } from '../../../utils/theme';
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
  const { tabs } = useTabsCore();

  const [addingDial, setAddingDial] = useState(false);
  const [newTitle, setNewTitle] = useState('');
  const [newUrl, setNewUrl] = useState('');
  const [newColor, setNewColor] = useState<string>(DIAL_COLORS[0] ?? '#4f46e5');
  const [addUrlError, setAddUrlError] = useState('');

  const [editingDialId, setEditingDialId] = useState<string | null>(null);
  const [editTitle, setEditTitle] = useState('');
  const [editUrl, setEditUrl] = useState('');
  const [editColor, setEditColor] = useState<string>(DIAL_COLORS[0] ?? '#4f46e5');
  const [editUrlError, setEditUrlError] = useState('');

  const [openMenuId, setOpenMenuId] = useState<string | null>(null);
  const [failedFavicons, setFailedFavicons] = useState<Record<string, boolean>>({});
  const [deletedUndo, setDeletedUndo] = useState<{ dial: QuickDial; index: number } | null>(null);
  const undoTimerRef = useRef<number | null>(null);

  const [draggedDialId, setDraggedDialId] = useState<string | null>(null);
  const [dragOverDialId, setDragOverDialId] = useState<string | null>(null);
  const didDragRef = useRef(false);
  const dragCleanupRef = useRef<(() => void) | null>(null);
  const gridContainerRef = useRef<HTMLDivElement>(null);
  const menuTriggerRefs = useRef<Record<string, HTMLButtonElement | null>>({});

  useEffect(() => {
    return () => {
      dragCleanupRef.current?.();
      dragCleanupRef.current = null;
      if (undoTimerRef.current !== null) {
        window.clearTimeout(undoTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    if (!openMenuId) return;
    const onPointerDown = (e: MouseEvent) => {
      if (gridContainerRef.current && !gridContainerRef.current.contains(e.target as Node)) {
        setOpenMenuId(null);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setOpenMenuId(null);
      }
    };
    document.addEventListener('mousedown', onPointerDown);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('mousedown', onPointerDown);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [openMenuId]);

  const hostFaviconMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const tab of tabs) {
      if (isSafeChromeImageSrc(tab.favicon)) {
        const host = extractHostSafe(tab.url);
        if (host && !map.has(host)) map.set(host, tab.favicon);
      }
    }
    for (const bm of bookmarks) {
      if (isSafeChromeImageSrc(bm.favicon)) {
        const host = extractHostSafe(bm.url);
        if (host && !map.has(host)) map.set(host, bm.favicon);
      }
    }
    return map;
  }, [tabs, bookmarks]);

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
    setNewColor(DIAL_COLORS[(dials.length + 1) % DIAL_COLORS.length] ?? '#4f46e5');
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
    setEditColor(dial.color || DIAL_COLORS[0] || '#4f46e5');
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
          window.setTimeout(() => {
            didDragRef.current = false;
          }, 80);
        }
      };

      const onUp = () => {
        const dropTargetId = currentOverId;
        finish();
        if (active && dropTargetId && dropTargetId !== dial.id) {
          const fromIdx = dials.findIndex((d) => d.id === dial.id);
          const toIdx = dials.findIndex((d) => d.id === dropTargetId);
          if (fromIdx !== -1 && toIdx !== -1 && fromIdx !== toIdx) {
            const copy = [...dials];
            const [moved] = copy.splice(fromIdx, 1);
            if (!moved) return;
            copy.splice(toIdx, 0, moved);
            onChangeDials(copy);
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
    [dials, onChangeDials]
  );

  return (
    <div ref={gridContainerRef} className="max-w-2xl mx-auto space-y-4">
      {addingDial && (
        <form
          noValidate
          onSubmit={handleAddDial}
          className="surface-specular p-3.5 rounded-2xl bg-chrome-surface border border-accent space-y-3"
        >
          <div className="flex flex-wrap sm:flex-nowrap items-center gap-2">
            <input
              autoFocus
              required
              aria-label={t('newtab.siteNamePlaceholder')}
              value={newTitle}
              onChange={(e) => {
                setNewTitle(e.target.value);
                if (addUrlError) setAddUrlError('');
              }}
              placeholder={t('newtab.siteNamePlaceholder')}
              className="flex-1 min-w-[110px] px-3 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
            />
            <input
              required
              aria-label="URL"
              value={newUrl}
              onChange={(e) => {
                setNewUrl(e.target.value);
                if (addUrlError) setAddUrlError('');
              }}
              placeholder="https://example.com"
              className="flex-[1.4] min-w-[140px] px-3 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
            />
            <div className="flex items-center gap-1.5 shrink-0 ml-auto">
              <button
                type="submit"
                className="px-3.5 py-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold whitespace-nowrap hover:opacity-90"
              >
                {t('newtab.pin')}
              </button>
              <button
                type="button"
                onClick={() => {
                  setAddingDial(false);
                  setNewTitle('');
                  setNewUrl('');
                  setAddUrlError('');
                }}
                className="px-2.5 py-1.5 rounded-xl bg-chrome-elevated text-[12px] text-chrome-muted hover:text-chrome whitespace-nowrap"
              >
                {t('common.cancel')}
              </button>
            </div>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-1.5">
              <span className="text-[11px] text-chrome-muted">{t('newtab.colorLabel')}:</span>
              {DIAL_COLORS.map((hex) => (
                <button
                  key={hex}
                  type="button"
                  aria-label={`${t('newtab.colorLabel')} ${hex}`}
                  aria-pressed={newColor === hex}
                  onClick={() => setNewColor(hex)}
                  className={`w-4 h-4 rounded-full border transition-transform ${
                    newColor === hex
                      ? 'ring-2 ring-offset-1 ring-offset-[var(--aether-surface)] ring-[var(--aether-text)] scale-110'
                      : 'border-white/20 opacity-80 hover:opacity-100'
                  }`}
                  style={{ backgroundColor: hex }}
                />
              ))}
            </div>
            {addUrlError && (
              <span className="text-[11px] text-[var(--aether-danger-fg)]">{addUrlError}</span>
            )}
          </div>
        </form>
      )}

      {editingDialId && (
        <form
          noValidate
          onSubmit={handleSaveEditDial}
          className="surface-specular p-3.5 rounded-2xl bg-chrome-surface border border-accent space-y-3"
        >
          <div className="flex flex-wrap sm:flex-nowrap items-center gap-2">
            <span className="text-[11px] font-semibold text-accent px-1 shrink-0 whitespace-nowrap">
              {t('newtab.editShortcut')}
            </span>
            <input
              autoFocus
              required
              aria-label={t('newtab.siteNamePlaceholder')}
              value={editTitle}
              onChange={(e) => {
                setEditTitle(e.target.value);
                if (editUrlError) setEditUrlError('');
              }}
              placeholder={t('newtab.siteNamePlaceholder')}
              className="flex-1 min-w-[100px] px-3 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
            />
            <input
              required
              aria-label="URL"
              value={editUrl}
              onChange={(e) => {
                setEditUrl(e.target.value);
                if (editUrlError) setEditUrlError('');
              }}
              placeholder="https://example.com"
              className="flex-[1.4] min-w-[130px] px-3 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
            />
            <div className="flex items-center gap-1.5 shrink-0 ml-auto">
              <button
                type="submit"
                className="px-3.5 py-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold whitespace-nowrap hover:opacity-90"
              >
                {t('common.save')}
              </button>
              <button
                type="button"
                onClick={() => {
                  setEditingDialId(null);
                  setEditUrlError('');
                }}
                className="px-2.5 py-1.5 rounded-xl bg-chrome-elevated text-[12px] text-chrome-muted hover:text-chrome whitespace-nowrap"
              >
                {t('common.cancel')}
              </button>
            </div>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-1.5">
              <span className="text-[11px] text-chrome-muted">{t('newtab.colorLabel')}:</span>
              {DIAL_COLORS.map((hex) => (
                <button
                  key={hex}
                  type="button"
                  aria-label={`${t('newtab.colorLabel')} ${hex}`}
                  aria-pressed={editColor === hex}
                  onClick={() => setEditColor(hex)}
                  className={`w-4 h-4 rounded-full border transition-transform ${
                    editColor === hex
                      ? 'ring-2 ring-offset-1 ring-offset-[var(--aether-surface)] ring-[var(--aether-text)] scale-110'
                      : 'border-white/20 opacity-80 hover:opacity-100'
                  }`}
                  style={{ backgroundColor: hex }}
                />
              ))}
            </div>
            {editUrlError && (
              <span className="text-[11px] text-[var(--aether-danger-fg)]">{editUrlError}</span>
            )}
          </div>
        </form>
      )}

      {deletedUndo && (
        <div className="max-w-md mx-auto flex items-center justify-between gap-3 px-3.5 py-2 rounded-xl bg-chrome-surface border border-chrome text-[12px]">
          <span className="text-chrome-muted truncate">
            {t('common.delete')}: <strong className="text-chrome">{deletedUndo.dial.title}</strong>
          </span>
          <button
            type="button"
            onClick={handleUndoDelete}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-accent-soft text-accent font-semibold hover:opacity-90 shrink-0"
          >
            <RotateCcw className="w-3 h-3" />
            {t('newtab.undo')}
          </button>
        </div>
      )}

      <div className="grid grid-cols-3 sm:grid-cols-4 md:grid-cols-5 gap-3 max-w-2xl mx-auto">
        {dials.map((dial, index) => {
          const faviconSrc = resolveDialFavicon(dial);
          const showFavicon = Boolean(faviconSrc) && !failedFavicons[dial.id];
          const menuOpen = openMenuId === dial.id;
          const hostLabel = extractHostSafe(dial.url);

          return (
            <div
              key={dial.id}
              data-dial-id={dial.id}
              onPointerDown={(e) => startPointerDrag(e, dial)}
              className={`aether-card group relative flex flex-col items-center justify-center rounded-2xl transition-[transform,opacity,background-color,border-color,box-shadow] duration-150 select-none hover:-translate-y-0.5 ${
                menuOpen ? 'z-40 relative' : ''
              } ${
                dragOverDialId === dial.id && draggedDialId !== dial.id
                  ? 'border-accent ring-2 ring-[var(--aether-accent-soft)] bg-accent-soft scale-[1.03]'
                  : ''
              } ${draggedDialId === dial.id ? 'opacity-45 scale-95' : ''}`}
            >
              <button
                type="button"
                onClick={() => {
                  if (didDragRef.current) return;
                  setOpenMenuId(null);
                  onOpenUrl(dial.url);
                }}
                className="w-full flex flex-col items-center justify-center gap-2 px-2.5 py-3.5 cursor-pointer rounded-2xl focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent-ring)]"
              >
                <div
                  className="flex items-center justify-center w-11 h-11 rounded-xl border transition-transform duration-150 group-hover:scale-105"
                  style={{
                    backgroundImage: `linear-gradient(150deg, ${dial.color}28, ${dial.color}0d)`,
                    borderColor: `${dial.color}42`,
                  }}
                >
                  {showFavicon && faviconSrc ? (
                    <img
                      src={faviconSrc}
                      alt=""
                      onError={() =>
                        setFailedFavicons((prev) => ({ ...prev, [dial.id]: true }))
                      }
                      className="w-6 h-6 rounded-md object-contain"
                    />
                  ) : (
                    <span
                      className="flex items-center justify-center w-8 h-8 rounded-lg font-semibold text-[12.5px] tracking-tight shadow-sm border border-white/15"
                      style={{
                        backgroundColor: dial.color,
                        color: getContrastTextColor(dial.color),
                      }}
                    >
                      {dial.badge || dial.title.charAt(0).toUpperCase() || (
                        <Globe className="w-4 h-4" />
                      )}
                    </span>
                  )}
                </div>

                <div className="w-full text-center space-y-0.5 min-w-0">
                  <div className="text-[12px] font-semibold text-chrome truncate leading-tight">
                    {dial.title}
                  </div>
                  {hostLabel && (
                    <div className="text-[10px] text-chrome-muted truncate leading-tight opacity-75">
                      {hostLabel}
                    </div>
                  )}
                </div>
              </button>

              <button
                ref={(el) => {
                  menuTriggerRefs.current[dial.id] = el;
                }}
                type="button"
                aria-label={`${t('newtab.shortcutActions')}: ${dial.title}`}
                aria-haspopup="menu"
                aria-expanded={menuOpen}
                title={t('newtab.shortcutActions')}
                onClick={(e) => {
                  e.stopPropagation();
                  setOpenMenuId((prev) => (prev === dial.id ? null : dial.id));
                }}
                className={`absolute top-1.5 right-1.5 w-6 h-6 rounded-lg bg-chrome-surface/95 border border-chrome flex items-center justify-center transition-opacity hover:text-accent hover:border-accent ${
                  menuOpen
                    ? 'opacity-100 text-accent'
                    : 'opacity-70 sm:opacity-0 sm:group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 text-chrome-muted'
                }`}
              >
                <MoreHorizontal className="w-3.5 h-3.5" />
              </button>

              {menuOpen && (
                <div
                  role="menu"
                  data-dial-menu="true"
                  onClick={(e) => e.stopPropagation()}
                  className="surface-popover aether-pop-in absolute top-8 right-1.5 z-30 w-36 rounded-xl bg-chrome-surface border border-chrome py-1 text-[11.5px]"
                >
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => startEditDial(dial)}
                    className="w-full flex items-center gap-2 px-2.5 py-1.5 text-left hover:bg-chrome-hover text-chrome"
                  >
                    <Edit2 className="w-3 h-3 text-chrome-muted" />
                    <span>{t('common.edit')}</span>
                  </button>
                  {index > 0 && (
                    <button
                      type="button"
                      role="menuitem"
                      onClick={() => reorderDials(index, index - 1)}
                      className="w-full flex items-center gap-2 px-2.5 py-1.5 text-left hover:bg-chrome-hover text-chrome"
                    >
                      <ChevronLeft className="w-3 h-3 text-chrome-muted" />
                      <span>{t('newtab.moveLeft')}</span>
                    </button>
                  )}
                  {index < dials.length - 1 && (
                    <button
                      type="button"
                      role="menuitem"
                      onClick={() => reorderDials(index, index + 1)}
                      className="w-full flex items-center gap-2 px-2.5 py-1.5 text-left hover:bg-chrome-hover text-chrome"
                    >
                      <ChevronRight className="w-3 h-3 text-chrome-muted" />
                      <span>{t('newtab.moveRight')}</span>
                    </button>
                  )}
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => handleRemoveDial(dial.id, dial.title)}
                    className="w-full flex items-center gap-2 px-2.5 py-1.5 text-left hover:bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]"
                  >
                    <Trash2 className="w-3 h-3" />
                    <span>{t('common.delete')}</span>
                  </button>
                </div>
              )}
            </div>
          );
        })}

        <button
          type="button"
          onClick={() => {
            setOpenMenuId(null);
            setEditingDialId(null);
            setNewTitle('');
            setNewUrl('');
            setAddUrlError('');
            setNewColor(DIAL_COLORS[dials.length % DIAL_COLORS.length] ?? '#4f46e5');
            setAddingDial((v) => !v);
          }}
          className="group flex flex-col items-center justify-center gap-2 px-2.5 py-3.5 rounded-2xl border border-dashed border-[var(--aether-border-strong)] bg-chrome-surface/40 hover:bg-accent-soft/60 hover:border-accent hover:-translate-y-0.5 transition-[transform,background-color,border-color]"
        >
          <div className="flex items-center justify-center w-11 h-11 rounded-xl bg-chrome-surface border border-chrome group-hover:border-accent group-hover:text-accent text-chrome-muted transition-colors">
            <Plus className="w-5 h-5" />
          </div>
          <div className="text-center space-y-0.5">
            <div className="text-[12px] font-medium text-chrome-muted group-hover:text-chrome transition-colors">
              {t('common.add')}
            </div>
            <div className="text-[10px] text-chrome-muted/60 truncate">
              {t('newtab.addShortcut')}
            </div>
          </div>
        </button>
      </div>
    </div>
  );
});
QuickDialGrid.displayName = 'QuickDialGrid';
