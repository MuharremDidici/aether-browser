import React, { useCallback, useEffect, useRef, useState } from 'react';
import { Columns2, Globe, Layers, Moon, Volume2, X } from 'lucide-react';
import { TAB_GROUP_COLORS } from '@shared/constants';
import { useOverlay, useSettings, useTabs } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { formatKB, getHostname } from '../utils/format';

export const VisualTabSwitcher: React.FC = () => {
  const { api } = useSettings();
  const { tabs, activeTabId, workspaces } = useTabs();
  const { visualSwitcherOpen, setVisualSwitcherOpen } = useOverlay();
  const { t } = useI18n();
  const [selectedIdx, setSelectedIdx] = useState(0);
  const gridRef = useRef<HTMLDivElement>(null);
  const cardRefs = useRef<(HTMLDivElement | null)[]>([]);

  const getGridCols = useCallback((): number => {
    if (gridRef.current) {
      const cols = getComputedStyle(gridRef.current)
        .gridTemplateColumns.split(' ')
        .filter((s) => s.trim().length > 0).length;
      if (cols > 0) return cols;
    }
    if (typeof window !== 'undefined') {
      if (window.innerWidth >= 768) return 3;
      if (window.innerWidth >= 640) return 2;
    }
    return 1;
  }, []);

  useEffect(() => {
    if (!visualSwitcherOpen) return;
    const idx = Math.max(0, tabs.findIndex((tab) => tab.id === activeTabId));
    setSelectedIdx(idx);
  }, [visualSwitcherOpen, tabs, activeTabId]);

  useEffect(() => {
    if (!visualSwitcherOpen) return;
    cardRefs.current[selectedIdx]?.scrollIntoView({ block: 'nearest' });
  }, [visualSwitcherOpen, selectedIdx]);

  useEffect(() => {
    if (!visualSwitcherOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        setVisualSwitcherOpen(false);
      } else if (e.key === 'ArrowRight') {
        e.preventDefault();
        setSelectedIdx((i) => (i + 1) % Math.max(1, tabs.length));
      } else if (e.key === 'ArrowLeft') {
        e.preventDefault();
        setSelectedIdx((i) => (i - 1 + Math.max(1, tabs.length)) % Math.max(1, tabs.length));
      } else if (e.key === 'ArrowDown') {
        e.preventDefault();
        const cols = getGridCols();
        setSelectedIdx((i) => Math.min(Math.max(0, tabs.length - 1), i + cols));
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        const cols = getGridCols();
        setSelectedIdx((i) => Math.max(0, i - cols));
      } else if (e.key === 'Enter' && tabs[selectedIdx]) {
        const activeTag = document.activeElement?.tagName;
        if (activeTag === 'BUTTON') return;
        e.preventDefault();
        api.tabs.activate(tabs[selectedIdx].id);
        setVisualSwitcherOpen(false);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [visualSwitcherOpen, tabs, selectedIdx, api, setVisualSwitcherOpen, getGridCols]);

  if (!visualSwitcherOpen) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-6"
      onClick={() => setVisualSwitcherOpen(false)}
    >
      <div
        role="dialog"
        aria-label={t('switcher.title')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover w-full max-w-4xl max-h-[80vh] flex flex-col rounded-2xl bg-chrome-surface border border-chrome overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between px-5 h-12 border-b border-chrome shrink-0">
          <div className="flex items-center gap-2">
            <Layers className="w-4 h-4 text-accent" />
            <span className="text-[14px] font-semibold">{t('switcher.title')}</span>
            <span className="text-[11px] text-chrome-muted">({tabs.length})</span>
          </div>
          <div className="flex items-center gap-3">
            <span className="hidden sm:inline text-[11px] text-chrome-muted">
              {t('switcher.hint')}
            </span>
            <button
              type="button"
              aria-label={t('common.close')}
              onClick={() => setVisualSwitcherOpen(false)}
              className="btn-ghost w-7 h-7"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        <div
          ref={gridRef}
          className="flex-1 overflow-y-auto p-4 grid grid-cols-1 sm:grid-cols-2 md:grid-cols-3 gap-3"
        >
          {tabs.map((tab, idx) => {
            const ws = workspaces.find((w) => w.id === tab.workspaceId);
            const wsColor = ws ? TAB_GROUP_COLORS[ws.color].hex : '#6366f1';
            const selected = idx === selectedIdx;
            const host = getHostname(tab.url);

            return (
              <div
                key={tab.id}
                ref={(el) => {
                  cardRefs.current[idx] = el;
                }}
                role="button"
                tabIndex={0}
                onFocus={() => setSelectedIdx(idx)}
                onMouseEnter={() => setSelectedIdx(idx)}
                onClick={() => {
                  api.tabs.activate(tab.id);
                  setVisualSwitcherOpen(false);
                }}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' || e.key === ' ') {
                    if (e.target !== e.currentTarget) return;
                    e.preventDefault();
                    api.tabs.activate(tab.id);
                    setVisualSwitcherOpen(false);
                  }
                }}
                className={`surface-specular group flex flex-col justify-between p-3.5 rounded-2xl border cursor-pointer transition-colors ${
                  selected
                    ? 'bg-accent-soft border-accent'
                    : 'bg-chrome-bg border-chrome hover:border-[var(--aether-border-strong)]'
                } ${tab.isHibernated ? 'opacity-70' : ''}`}
              >
                <div className="flex items-start gap-2.5">
                  <div
                    className="flex items-center justify-center w-8 h-8 rounded-xl text-white text-[12px] font-bold shrink-0"
                    style={{ backgroundColor: wsColor }}
                  >
                    {(tab.title || host || 'A').charAt(0).toUpperCase() || (
                      <Globe className="w-4 h-4" />
                    )}
                  </div>
                  <div className="min-w-0 flex-1">
                    <div className="text-[13px] font-semibold truncate">
                      {tab.title || tab.url}
                    </div>
                    <div className="text-[11px] text-chrome-muted truncate">{host}</div>
                  </div>
                  {tab.isAudible && <Volume2 className="w-3.5 h-3.5 text-emerald-400 shrink-0" />}
                  {tab.isHibernated && <Moon className="w-3.5 h-3.5 text-amber-400 shrink-0" />}
                </div>

                <div className="flex items-center justify-between mt-3 pt-2 border-t border-chrome text-[10px] text-chrome-muted">
                  <div className="flex items-center gap-1.5">
                    <span className="w-2 h-2 rounded-full" style={{ backgroundColor: wsColor }} />
                    <span>{ws?.name ?? 'Personal'}</span>
                    <span>·</span>
                    <span className="tabular-nums">
                      {tab.isHibernated ? t('tabs.hibernated') : formatKB(tab.memoryKB)}
                    </span>
                  </div>

                  <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus-within:opacity-100">
                    <button
                      type="button"
                      aria-label={tab.isHibernated ? t('tabs.wake') : t('tabs.hibernate')}
                      title={tab.isHibernated ? t('tabs.wake') : t('tabs.hibernate')}
                      onClick={(e) => {
                        e.stopPropagation();
                        if (tab.isHibernated) api.tabs.wake(tab.id);
                        else api.tabs.hibernate(tab.id);
                      }}
                      className="p-1 rounded hover:bg-chrome-surface text-amber-400"
                    >
                      <Moon className="w-3 h-3" />
                    </button>
                    <button
                      type="button"
                      aria-label={t('tabs.openSplit')}
                      title={t('tabs.openSplit')}
                      onClick={(e) => {
                        e.stopPropagation();
                        api.splitView.enable(undefined, tab.id);
                        setVisualSwitcherOpen(false);
                      }}
                      className="p-1 rounded hover:bg-chrome-surface text-accent"
                    >
                      <Columns2 className="w-3 h-3" />
                    </button>
                    {!tab.isPinned && (
                      <button
                        type="button"
                        aria-label={t('tabs.closeTab')}
                        title={t('tabs.closeTab')}
                        onClick={(e) => {
                          e.stopPropagation();
                          api.tabs.close(tab.id);
                        }}
                        className="p-1 rounded hover:bg-rose-500/20 text-[var(--aether-danger-fg)]"
                      >
                        <X className="w-3 h-3" />
                      </button>
                    )}
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
};
