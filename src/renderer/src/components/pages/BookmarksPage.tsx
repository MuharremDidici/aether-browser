import React, { useMemo, useRef, useState } from 'react';
import {
  Bookmark as BookmarkIcon,
  Download,
  Edit2,
  Folder,
  Plus,
  Search,
  Trash2,
  Upload,
} from 'lucide-react';
import type { Bookmark } from '@shared/types';
import { useBrowser } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';

export const BookmarksPage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const { api, activeTabId, bookmarks, refreshBookmarks, showToast } = useBrowser();
  const { t } = useI18n();
  const [search, setSearch] = useState('');
  const [selectedFolder, setSelectedFolder] = useState<string>('ALL');
  const [editing, setEditing] = useState<Bookmark | null>(null);
  const [adding, setAdding] = useState(false);
  const [formTitle, setFormTitle] = useState('');
  const [formUrl, setFormUrl] = useState('');
  const [formFolder, setFormFolder] = useState('Bookmarks Bar');
  const fileInputRef = useRef<HTMLInputElement>(null);

  const folders = useMemo(() => {
    const set = new Set<string>(['Bookmarks Bar']);
    bookmarks.forEach((b) => set.add(b.folder || 'Bookmarks Bar'));
    return Array.from(set);
  }, [bookmarks]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return bookmarks.filter((b) => {
      if (selectedFolder !== 'ALL' && (b.folder || 'Bookmarks Bar') !== selectedFolder) return false;
      if (!q) return true;
      return b.title.toLowerCase().includes(q) || b.url.toLowerCase().includes(q);
    });
  }, [bookmarks, search, selectedFolder]);

  const openBookmark = (url: string) => {
    if (activeTabId) api.tabs.navigate(activeTabId, url);
    else api.tabs.create({ url, activate: true });
  };

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!formTitle.trim() || !formUrl.trim()) return;
    if (editing) {
      await api.bookmarks.update(editing.id, {
        title: formTitle.trim(),
        url: formUrl.trim(),
        folder: formFolder.trim() || 'Bookmarks Bar',
      });
      showToast('Bookmark updated');
    } else {
      await api.bookmarks.add({
        title: formTitle.trim(),
        url: formUrl.trim(),
        folder: formFolder.trim() || 'Bookmarks Bar',
      });
      showToast('Bookmark added');
    }
    setEditing(null);
    setAdding(false);
    setFormTitle('');
    setFormUrl('');
    await refreshBookmarks();
  };

  const handleExport = async () => {
    const html = await api.bookmarks.exportHtml();
    const blob = new Blob([html], { type: 'text/html' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = 'aether-bookmarks.html';
    a.click();
    URL.revokeObjectURL(url);
    showToast('Exported bookmarks HTML');
  };

  const handleImportFile = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const text = await file.text();
    const count = await api.bookmarks.importHtml(text);
    await refreshBookmarks();
    showToast(`Imported ${count} bookmark(s)`);
    e.target.value = '';
  };

  return (
    <div className={`h-full flex flex-col bg-chrome-bg text-chrome ${compact ? 'p-3' : 'p-8'}`}>
      <div className={`${compact ? 'w-full' : 'max-w-5xl mx-auto w-full'} flex flex-col h-full gap-4`}>
        {/* Header */}
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h1 className="text-lg font-bold flex items-center gap-2">
            <BookmarkIcon className="w-5 h-5 text-amber-400" />
            {t('bookmarks.title')}
          </h1>
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={() => {
                setEditing(null);
                setFormTitle('');
                setFormUrl('https://');
                setFormFolder('Bookmarks Bar');
                setAdding(true);
              }}
              className="flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-accent text-white text-[12px] font-medium"
            >
              <Plus className="w-3.5 h-3.5" /> {t('common.add')}
            </button>
            <button
              type="button"
              onClick={handleExport}
              title={t('bookmarks.exportHtml')}
              className="p-1.5 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover"
            >
              <Download className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={() => fileInputRef.current?.click()}
              title={t('bookmarks.importHtml')}
              className="p-1.5 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover"
            >
              <Upload className="w-3.5 h-3.5" />
            </button>
            <input
              ref={fileInputRef}
              type="file"
              accept=".html,.htm"
              onChange={handleImportFile}
              className="hidden"
            />
          </div>
        </div>

        {/* Search & Folder Pills */}
        <div className="flex flex-wrap items-center gap-2">
          <div className="flex items-center gap-2 flex-1 min-w-[180px] h-9 px-3 rounded-xl bg-chrome-surface border border-chrome">
            <Search className="w-4 h-4 text-chrome-muted" />
            <input
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={t('bookmarks.searchPlaceholder')}
              className="flex-1 bg-transparent text-[13px] outline-none placeholder:text-chrome-muted"
            />
          </div>
          <div className="flex items-center gap-1 overflow-x-auto no-scrollbar">
            <button
              type="button"
              onClick={() => setSelectedFolder('ALL')}
              className={`px-2.5 py-1 rounded-lg text-[11px] font-medium ${
                selectedFolder === 'ALL'
                  ? 'bg-accent text-white'
                  : 'bg-chrome-surface border border-chrome text-chrome-muted hover:text-chrome'
              }`}
            >
              {t('common.all')} ({bookmarks.length})
            </button>
            {folders.map((f) => (
              <button
                key={f}
                type="button"
                onClick={() => setSelectedFolder(f)}
                className={`flex items-center gap-1 px-2.5 py-1 rounded-lg text-[11px] font-medium ${
                  selectedFolder === f
                    ? 'bg-accent text-white'
                    : 'bg-chrome-surface border border-chrome text-chrome-muted hover:text-chrome'
                }`}
              >
                <Folder className="w-3 h-3" /> {f}
              </button>
            ))}
          </div>
        </div>

        {/* Add / Edit Form */}
        {(adding || editing) && (
          <form
            onSubmit={handleSave}
            className="p-3.5 rounded-xl bg-chrome-surface border border-accent space-y-2.5"
          >
            <div className="text-[12px] font-semibold">
              {editing ? 'Edit Bookmark' : 'New Bookmark'}
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
              <input
                required
                value={formTitle}
                onChange={(e) => setFormTitle(e.target.value)}
                placeholder="Title"
                className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
              />
              <input
                required
                value={formUrl}
                onChange={(e) => setFormUrl(e.target.value)}
                placeholder="https://example.com"
                className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
              />
              <input
                value={formFolder}
                onChange={(e) => setFormFolder(e.target.value)}
                placeholder="Folder"
                className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
              />
            </div>
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => {
                  setAdding(false);
                  setEditing(null);
                }}
                className="px-3 py-1 rounded-lg bg-chrome-elevated text-[12px]"
              >
                Cancel
              </button>
              <button
                type="submit"
                className="px-3 py-1 rounded-lg bg-accent text-white text-[12px] font-medium"
              >
                Save
              </button>
            </div>
          </form>
        )}

        {/* List */}
        <div className="flex-1 overflow-y-auto space-y-1.5">
          {filtered.length === 0 ? (
            <div className="text-center py-12 text-chrome-muted text-[13px]">
              No bookmarks found.
            </div>
          ) : (
            filtered.map((bm) => (
              <div
                key={bm.id}
                className="group flex items-center gap-3 px-3 py-2.5 rounded-xl bg-chrome-surface border border-chrome hover:border-accent/60 cursor-pointer"
                onClick={() => openBookmark(bm.url)}
              >
                <BookmarkIcon className="w-4 h-4 text-amber-400 shrink-0" />
                <div className="flex-1 min-w-0">
                  <div className="text-[13px] font-medium truncate">{bm.title}</div>
                  <div className="text-[11px] text-chrome-muted truncate">{bm.url}</div>
                </div>
                <span className="text-[10px] px-2 py-0.5 rounded bg-chrome-elevated text-chrome-muted shrink-0">
                  {bm.folder}
                </span>
                <div className="flex items-center gap-1 opacity-0 group-hover:opacity-100">
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      setEditing(bm);
                      setAdding(false);
                      setFormTitle(bm.title);
                      setFormUrl(bm.url);
                      setFormFolder(bm.folder);
                    }}
                    className="p-1 rounded hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                  >
                    <Edit2 className="w-3.5 h-3.5" />
                  </button>
                  <button
                    type="button"
                    onClick={async (e) => {
                      e.stopPropagation();
                      await api.bookmarks.remove(bm.id);
                      await refreshBookmarks();
                    }}
                    className="p-1 rounded hover:bg-rose-500/20 text-chrome-muted hover:text-rose-400"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  );
};
