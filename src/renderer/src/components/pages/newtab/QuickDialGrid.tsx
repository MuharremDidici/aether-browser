import React, { useState } from 'react';
import { ChevronLeft, ChevronRight, Edit2, Globe, Plus, X } from 'lucide-react';
import { useI18n } from '../../../i18n';
import { useToast } from '../../../store/useBrowserStore';
import { getContrastTextColor } from '../../../utils/theme';
import { DIAL_COLORS, type QuickDial } from './ntpTypes';

interface QuickDialGridProps {
  dials: QuickDial[];
  onChangeDials: (next: QuickDial[]) => void;
  onOpenUrl: (url: string) => void;
}

export const QuickDialGrid: React.FC<QuickDialGridProps> = ({
  dials,
  onChangeDials,
  onOpenUrl,
}) => {
  const { t } = useI18n();
  const { showToast } = useToast();

  const [addingDial, setAddingDial] = useState(false);
  const [newTitle, setNewTitle] = useState('');
  const [newUrl, setNewUrl] = useState('');
  const [editingDialId, setEditingDialId] = useState<string | null>(null);
  const [editTitle, setEditTitle] = useState('');
  const [editUrl, setEditUrl] = useState('');
  const [draggedDialId, setDraggedDialId] = useState<string | null>(null);
  const [dragOverDialId, setDragOverDialId] = useState<string | null>(null);

  const handleAddDial = (e: React.FormEvent) => {
    e.preventDefault();
    const title = newTitle.trim();
    let url = newUrl.trim();
    if (!title || !url) return;
    if (!/^https?:\/\//i.test(url) && !/^aether:\/\//i.test(url)) {
      url = `https://${url}`;
    }
    const created: QuickDial = {
      id: `d-${Date.now()}`,
      title,
      url,
      color: DIAL_COLORS[dials.length % DIAL_COLORS.length],
    };
    onChangeDials([...dials, created]);
    setNewTitle('');
    setNewUrl('');
    setAddingDial(false);
    showToast(`${t('newtab.addShortcut')}: ${title}`, 'success');
  };

  const handleRemoveDial = (id: string, title: string) => {
    onChangeDials(dials.filter((d) => d.id !== id));
    if (editingDialId === id) {
      setEditingDialId(null);
    }
    showToast(`${t('common.delete')}: ${title}`, 'info');
  };

  const startEditDial = (dial: QuickDial) => {
    setAddingDial(false);
    setEditingDialId(dial.id);
    setEditTitle(dial.title);
    setEditUrl(dial.url);
  };

  const handleSaveEditDial = (e: React.FormEvent) => {
    e.preventDefault();
    if (!editingDialId) return;
    const title = editTitle.trim();
    let url = editUrl.trim();
    if (!title || !url) return;
    if (!/^https?:\/\//i.test(url) && !/^aether:\/\//i.test(url)) {
      url = `https://${url}`;
    }
    onChangeDials(
      dials.map((d) =>
        d.id === editingDialId
          ? {
              ...d,
              title,
              url,
              badge: title.slice(0, 2).toUpperCase(),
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
    next.splice(toIndex, 0, moved);
    onChangeDials(next);
  };

  const handleDropDial = (targetId: string) => {
    if (!draggedDialId || draggedDialId === targetId) {
      setDraggedDialId(null);
      setDragOverDialId(null);
      return;
    }
    const fromIdx = dials.findIndex((d) => d.id === draggedDialId);
    const toIdx = dials.findIndex((d) => d.id === targetId);
    reorderDials(fromIdx, toIdx);
    setDraggedDialId(null);
    setDragOverDialId(null);
  };

  return (
    <div className="max-w-2xl mx-auto space-y-4">
      {addingDial && (
        <form
          onSubmit={handleAddDial}
          className="surface-specular flex flex-wrap sm:flex-nowrap items-center gap-2 p-2.5 rounded-2xl bg-chrome-surface border border-accent"
        >
          <input
            autoFocus
            required
            value={newTitle}
            onChange={(e) => setNewTitle(e.target.value)}
            placeholder={t('newtab.siteNamePlaceholder')}
            className="flex-1 min-w-[110px] px-2.5 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
          />
          <input
            required
            value={newUrl}
            onChange={(e) => setNewUrl(e.target.value)}
            placeholder="https://example.com"
            className="flex-[1.4] min-w-[140px] px-2.5 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
          />
          <div className="flex items-center gap-1.5 shrink-0 ml-auto">
            <button
              type="submit"
              className="px-3 py-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold whitespace-nowrap"
            >
              {t('newtab.pin')}
            </button>
            <button
              type="button"
              onClick={() => setAddingDial(false)}
              className="px-2.5 py-1.5 rounded-xl bg-chrome-elevated text-[12px] text-chrome-muted hover:text-chrome whitespace-nowrap"
            >
              {t('common.cancel')}
            </button>
          </div>
        </form>
      )}

      {editingDialId && (
        <form
          onSubmit={handleSaveEditDial}
          className="surface-specular flex flex-wrap sm:flex-nowrap items-center gap-2 p-2.5 rounded-2xl bg-chrome-surface border border-accent"
        >
          <span className="text-[11px] font-semibold text-accent px-1 shrink-0 whitespace-nowrap">
            {t('newtab.editShortcut')}
          </span>
          <input
            autoFocus
            required
            value={editTitle}
            onChange={(e) => setEditTitle(e.target.value)}
            placeholder={t('newtab.siteNamePlaceholder')}
            className="flex-1 min-w-[100px] px-2.5 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
          />
          <input
            required
            value={editUrl}
            onChange={(e) => setEditUrl(e.target.value)}
            placeholder="https://example.com"
            className="flex-[1.4] min-w-[130px] px-2.5 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
          />
          <div className="flex items-center gap-1.5 shrink-0 ml-auto">
            <button
              type="submit"
              className="px-3 py-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold whitespace-nowrap"
            >
              {t('common.save')}
            </button>
            <button
              type="button"
              onClick={() => setEditingDialId(null)}
              className="px-2.5 py-1.5 rounded-xl bg-chrome-elevated text-[12px] text-chrome-muted hover:text-chrome whitespace-nowrap"
            >
              {t('common.cancel')}
            </button>
          </div>
        </form>
      )}

      <div className="flex flex-wrap items-start justify-center gap-x-6 gap-y-5">
        {dials.map((dial, index) => (
          <div
            key={dial.id}
            role="button"
            tabIndex={0}
            draggable
            onClick={() => onOpenUrl(dial.url)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' || e.key === ' ') {
                if (e.target !== e.currentTarget) return;
                e.preventDefault();
                onOpenUrl(dial.url);
              }
            }}
            onDragStart={(e) => {
              e.dataTransfer.effectAllowed = 'move';
              e.dataTransfer.setData('text/plain', dial.id);
              setDraggedDialId(dial.id);
            }}
            onDragOver={(e) => {
              e.preventDefault();
              e.dataTransfer.dropEffect = 'move';
              if (dragOverDialId !== dial.id) setDragOverDialId(dial.id);
            }}
            onDrop={(e) => {
              e.preventDefault();
              handleDropDial(dial.id);
            }}
            onDragEnd={() => {
              setDraggedDialId(null);
              setDragOverDialId(null);
            }}
            className={`group relative flex flex-col items-center gap-2 w-[72px] cursor-pointer rounded-xl ${
              dragOverDialId === dial.id && draggedDialId !== dial.id
                ? 'ring-2 ring-[var(--aether-accent)]'
                : ''
            } ${draggedDialId === dial.id ? 'opacity-50' : ''}`}
          >
            <div
              className="surface-specular flex items-center justify-center w-14 h-14 rounded-2xl font-semibold text-[15px] tracking-tight border border-chrome group-hover:-translate-y-0.5 transition-transform"
              style={{
                backgroundColor: dial.color,
                color: getContrastTextColor(dial.color),
              }}
            >
              {dial.badge || dial.title.charAt(0).toUpperCase() || <Globe className="w-5 h-5" />}
            </div>
            <span className="text-[12px] text-chrome-muted group-hover:text-chrome truncate max-w-full text-center transition-colors">
              {dial.title}
            </span>
            <button
              type="button"
              aria-label={`${t('newtab.editShortcut')}: ${dial.title}`}
              title={t('newtab.editShortcut')}
              onClick={(e) => {
                e.stopPropagation();
                startEditDial(dial);
              }}
              className="absolute -top-1.5 left-0.5 w-5 h-5 rounded-full bg-chrome-surface border border-chrome flex items-center justify-center opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 hover:text-accent transition-opacity"
            >
              <Edit2 className="w-2.5 h-2.5" />
            </button>
            <button
              type="button"
              aria-label={`${t('common.delete')} ${dial.title}`}
              title={t('common.delete')}
              onClick={(e) => {
                e.stopPropagation();
                handleRemoveDial(dial.id, dial.title);
              }}
              className="absolute -top-1.5 right-0.5 w-5 h-5 rounded-full bg-chrome-surface border border-chrome flex items-center justify-center opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 hover:text-[var(--aether-danger-fg)] transition-opacity"
            >
              <X className="w-3 h-3" />
            </button>
            {index > 0 && (
              <button
                type="button"
                aria-label={`${t('newtab.moveLeft')}: ${dial.title}`}
                title={t('newtab.moveLeft')}
                onClick={(e) => {
                  e.stopPropagation();
                  reorderDials(index, index - 1);
                }}
                className="absolute top-11 -left-2 w-4 h-4 rounded-full bg-chrome-surface border border-chrome flex items-center justify-center opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 hover:text-accent transition-opacity"
              >
                <ChevronLeft className="w-2.5 h-2.5" />
              </button>
            )}
            {index < dials.length - 1 && (
              <button
                type="button"
                aria-label={`${t('newtab.moveRight')}: ${dial.title}`}
                title={t('newtab.moveRight')}
                onClick={(e) => {
                  e.stopPropagation();
                  reorderDials(index, index + 1);
                }}
                className="absolute top-11 -right-2 w-4 h-4 rounded-full bg-chrome-surface border border-chrome flex items-center justify-center opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 hover:text-accent transition-opacity"
              >
                <ChevronRight className="w-2.5 h-2.5" />
              </button>
            )}
          </div>
        ))}

        <button
          type="button"
          onClick={() => {
            setEditingDialId(null);
            setAddingDial((v) => !v);
          }}
          className="group flex flex-col items-center gap-2 w-[72px]"
        >
          <div className="flex items-center justify-center w-14 h-14 rounded-2xl bg-chrome-surface border border-dashed border-chrome group-hover:border-accent group-hover:-translate-y-0.5 transition-transform text-chrome-muted group-hover:text-accent">
            <Plus className="w-5 h-5" />
          </div>
          <span className="text-[12px] text-chrome-muted group-hover:text-chrome truncate max-w-full">
            {t('common.add')}
          </span>
        </button>
      </div>
    </div>
  );
};
