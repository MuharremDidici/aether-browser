import React, { useCallback, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Columns2, Globe, Layers, Moon, Sparkles, Volume2, X } from 'lucide-react';
import { useOverlay, useSettings, useTabsCore } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { formatKB, getHostname, isInternalUrl, isSafeChromeImageSrc } from '../utils/format';
import { getContrastTextColor, getGroupColorHex } from '../utils/theme';

const SwitcherCardIcon: React.FC<{
  url: string;
  title: string;
  favicon?: string;
  wsColor: string;
}> = ({ url, title, favicon, wsColor }) => {
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    setFailed(false);
  }, [favicon]);

  const host = getHostname(url);

  if (isInternalUrl(url)) {
    return (
      <div className="flex items-center justify-center w-8 h-8 rounded-xl bg-accent-soft text-accent shrink-0">
        <Sparkles className="w-4 h-4" />
      </div>
    );
  }

  if (isSafeChromeImageSrc(favicon) && !failed) {
    return (
      <div className="flex items-center justify-center w-8 h-8 rounded-xl bg-chrome-surface border border-chrome shrink-0">
        <img
          src={favicon}
          alt=""
          className="w-4 h-4 rounded-sm object-contain"
          onError={() => setFailed(true)}
        />
      </div>
    );
  }

  return (
    <div
      className="flex items-center justify-center w-8 h-8 rounded-xl text-[12px] font-bold shrink-0"
      style={{ backgroundColor: wsColor, color: getContrastTextColor(wsColor) }}
    >
      {(title || host || 'A').charAt(0).toUpperCase() || <Globe className="w-4 h-4" />}
    </div>
  );
};

export const VisualTabSwitcher: React.FC = () => {
  const { api } = useSettings();
  const { tabs, activeTabId, workspaces } = useTabsCore();
  const { visualSwitcherOpen, setVisualSwitcherOpen } = useOverlay();
  const { t } = useI18n();
  const [selectedIdx, setSelectedIdx] = useState(0);
  const dialogRef = useRef<HTMLDivElement>(null);
  const gridRef = useRef<HTMLDivElement>(null);
  const cardRefs = useRef<(HTMLDivElement | null)[]>([]);
  const tabsRef = useRef(tabs);
  tabsRef.current = tabs;
  const activeTabIdRef = useRef(activeTabId);
  activeTabIdRef.current = activeTabId;

  useFocusTrap(visualSwitcherOpen, dialogRef, {
    onEscape: () => setVisualSwitcherOpen(false),
  });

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

  // Initialize selection ONLY when switcher opens — never reset on telemetry ticks!
  useEffect(() => {
    if (!visualSwitcherOpen) return;
    const idx = Math.max(0, tabsRef.current.findIndex((tab) => tab.id === activeTabIdRef.current));
    setSelectedIdx(idx);
    const raf = window.requestAnimationFrame(() => {
      cardRefs.current[idx]?.focus();
    });
    return () => window.cancelAnimationFrame(raf);
  }, [visualSwitcherOpen]);

  useEffect(() => {
    if (!visualSwitcherOpen || tabs.length === 0) return;
    if (selectedIdx >= tabs.length) {
      setSelectedIdx(tabs.length - 1);
    }
  }, [visualSwitcherOpen, tabs.length, selectedIdx]);

  useEffect(() => {
    if (!visualSwitcherOpen) return;
    cardRefs.current[selectedIdx]?.scrollIntoView({ block: 'nearest' });
  }, [visualSwitcherOpen, selectedIdx]);

  useEffect(() => {
    if (!visualSwitcherOpen) return;
    const moveSelection = (nextIdx: number) => {
      setSelectedIdx(nextIdx);
      cardRefs.current[nextIdx]?.focus();
    };
    const onKey = (e: KeyboardEvent) => {
      const currentTabs = tabsRef.current;
      if (currentTabs.length === 0) return;
      if (e.key === 'ArrowRight') {
        e.preventDefault();
        moveSelection((selectedIdx + 1) % currentTabs.length);
      } else if (e.key === 'ArrowLeft') {
        e.preventDefault();
        moveSelection((selectedIdx - 1 + currentTabs.length) % currentTabs.length);
      } else if (e.key === 'ArrowDown') {
        e.preventDefault();
        const cols = getGridCols();
        moveSelection(Math.min(currentTabs.length - 1, selectedIdx + cols));
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        const cols = getGridCols();
        moveSelection(Math.max(0, selectedIdx - cols));
      } else if (e.key === 'Enter' && currentTabs[selectedIdx]) {
        const activeEl = document.activeElement;
        if (activeEl?.tagName === 'BUTTON' || activeEl?.getAttribute('role') === 'button') return;
        e.preventDefault();
        void api.tabs.activate(currentTabs[selectedIdx].id);
        setVisualSwitcherOpen(false);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [visualSwitcherOpen, selectedIdx, api, setVisualSwitcherOpen, getGridCols]);

  if (!visualSwitcherOpen) return null;

  const modalNode = (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-6 bg-black/45"
      onClick={() => setVisualSwitcherOpen(false)}
    >
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('switcher.title')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover aether-pop-in w-full max-w-4xl max-h-[80vh] flex flex-col rounded-2xl bg-chrome-surface border border-chrome-strong overflow-hidden"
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
            const wsColor = ws ? getGroupColorHex(ws.color) : '#6366f1';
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
                  void api.tabs.activate(tab.id);
                  setVisualSwitcherOpen(false);
                }}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' || e.key === ' ') {
                    if (e.target !== e.currentTarget) return;
                    e.preventDefault();
                    e.stopPropagation();
                    void api.tabs.activate(tab.id);
                    setVisualSwitcherOpen(false);
                  }
                }}
                className={`surface-specular group flex flex-col justify-between p-3.5 rounded-2xl border cursor-pointer transition-all ${
                  selected
                    ? 'bg-accent-soft border-accent shadow-sm'
                    : 'bg-chrome-bg border-chrome hover:border-chrome-strong hover:bg-chrome-elevated/60'
                } ${tab.isHibernated ? 'opacity-70' : ''}`}
              >
                <div className="flex items-start gap-2.5">
                  <SwitcherCardIcon
                    url={tab.url}
                    title={tab.title}
                    favicon={tab.favicon}
                    wsColor={wsColor}
                  />
                  <div className="min-w-0 flex-1">
                    <div className="text-[13px] font-semibold truncate">
                      {tab.title || tab.url}
                    </div>
                    <div className="text-[11px] text-chrome-muted truncate">{host}</div>
                  </div>
                  {tab.isAudible && <Volume2 className="w-3.5 h-3.5 text-[var(--aether-success-fg)] shrink-0" />}
                  {tab.isHibernated && <Moon className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0" />}
                </div>

                <div className="flex items-center justify-between mt-3 pt-2 border-t border-chrome text-[10px] text-chrome-muted">
                  <div className="flex items-center gap-1.5">
                    <span className="w-2 h-2 rounded-full" style={{ backgroundColor: wsColor }} />
                    <span>{ws?.name ?? t('containers.personal')}</span>
                    <span>·</span>
                    <span className="tabular-nums">
                      {tab.isHibernated ? t('tabs.hibernated') : formatKB(tab.memoryKB)}
                    </span>
                  </div>

                  <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus-within:opacity-100">
                    <button
                      type="button"
                      tabIndex={-1}
                      aria-label={tab.isHibernated ? t('tabs.wake') : t('tabs.hibernate')}
                      title={tab.isHibernated ? t('tabs.wake') : t('tabs.hibernate')}
                      onClick={(e) => {
                        e.stopPropagation();
                        if (tab.isHibernated) void api.tabs.wake(tab.id);
                        else void api.tabs.hibernate(tab.id);
                      }}
                      className="p-1 rounded hover:bg-chrome-surface text-[var(--aether-warning-fg)]"
                    >
                      <Moon className="w-3 h-3" />
                    </button>
                    <button
                      type="button"
                      tabIndex={-1}
                      aria-label={t('tabs.openSplit')}
                      title={t('tabs.openSplit')}
                      onClick={(e) => {
                        e.stopPropagation();
                        void api.splitView.enable(undefined, tab.id);
                        setVisualSwitcherOpen(false);
                      }}
                      className="p-1 rounded hover:bg-chrome-surface text-accent"
                    >
                      <Columns2 className="w-3 h-3" />
                    </button>
                    {!tab.isPinned && (
                      <button
                        type="button"
                        tabIndex={-1}
                        aria-label={t('tabs.closeTab')}
                        title={t('tabs.closeTab')}
                        onClick={(e) => {
                          e.stopPropagation();
                          void api.tabs.close(tab.id);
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

  if (typeof document !== 'undefined') {
    const host = document.getElementById('aether-floating-layer');
    if (host) return createPortal(modalNode, host);
  }
  return modalNode;
};
