import React, { useCallback, useMemo, useState } from 'react';
import { ArrowDown, ArrowUp, Search, X } from 'lucide-react';
import { useApi, useMetrics, useTabsCore } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { useVirtualList } from '../../../hooks/useVirtualList';
import { CoreProcessRow, TabTaskRow } from './TaskManagerRows';
import type { SortColumn, SortDirection, TaskFilter } from './perfUtils';

const TASK_ROW_HEIGHT = 44;

export const LiveTaskManager: React.FC<{
  compact: boolean;
  runPerfIpc: (action: () => Promise<unknown>) => Promise<void>;
  onKillTabProcess: (tabId: string, title: string) => Promise<void>;
}> = React.memo(({ compact, runPerfIpc, onKillTabProcess }) => {
  const api = useApi();
  const { metrics } = useMetrics();
  const { tabs } = useTabsCore();
  const { t } = useI18n();

  const [taskSearch, setTaskSearch] = useState('');
  const [taskFilter, setTaskFilter] = useState<TaskFilter>('all');
  const [sortCol, setSortCol] = useState<SortColumn>('memory');
  const [sortDir, setSortDir] = useState<SortDirection>('desc');
  const [confirmKillTabId, setConfirmKillTabId] = useState<string | null>(null);

  const handleActivateTab = useCallback(
    (tabId: string) => {
      void runPerfIpc(() => api.tabs.activate(tabId));
    },
    [api, runPerfIpc]
  );
  const handleToggleHibernate = useCallback(
    (tabId: string, isHibernated: boolean) => {
      void runPerfIpc(() => (isHibernated ? api.tabs.wake(tabId) : api.tabs.hibernate(tabId)));
    },
    [api, runPerfIpc]
  );
  const handleRequestKill = useCallback((tabId: string) => setConfirmKillTabId(tabId), []);
  const handleCancelKill = useCallback(() => setConfirmKillTabId(null), []);
  const handleConfirmKill = useCallback(
    (tabId: string, title: string) => {
      setConfirmKillTabId(null);
      void onKillTabProcess(tabId, title);
    },
    [onKillTabProcess]
  );
  const handleCloseTab = useCallback(
    (tabId: string) => {
      setConfirmKillTabId((prev) => (prev === tabId ? null : prev));
      void runPerfIpc(() => api.tabs.close(tabId));
    },
    [api, runPerfIpc]
  );

  const processByTabId = useMemo(
    () => new Map((metrics?.processes ?? []).filter((p) => p.tabId).map((p) => [p.tabId!, p])),
    [metrics?.processes]
  );

  const toggleSort = (col: SortColumn) => {
    if (sortCol === col) {
      setSortDir((prev) => (prev === 'desc' ? 'asc' : 'desc'));
    } else {
      setSortCol(col);
      setSortDir(col === 'name' ? 'asc' : 'desc');
    }
  };

  const sortedCoreProcesses = useMemo(() => {
    if (taskFilter === 'active' || taskFilter === 'hibernated') return [];
    const q = taskSearch.trim().toLowerCase();
    const list = (metrics?.processes ?? []).filter((p) => {
      if (p.tabId) return false;
      if (!q) return true;
      return (
        p.name.toLowerCase().includes(q) ||
        p.type.toLowerCase().includes(q) ||
        String(p.pid).includes(q)
      );
    });
    return [...list].sort((a, b) => {
      const mult = sortDir === 'asc' ? 1 : -1;
      if (sortCol === 'name') return a.name.localeCompare(b.name) * mult;
      if (sortCol === 'cpu') return (a.cpuPercent - b.cpuPercent) * mult;
      return (a.memoryKB - b.memoryKB) * mult;
    });
  }, [metrics?.processes, taskSearch, taskFilter, sortCol, sortDir]);

  const sortedTabs = useMemo(() => {
    if (taskFilter === 'core') return [];
    const q = taskSearch.trim().toLowerCase();
    const mapped = tabs
      .map((tab) => {
        const proc = processByTabId.get(tab.id);
        const cpuVal = tab.isHibernated ? 0 : proc?.cpuPercent ?? tab.cpuPercent ?? 0;
        const memKB = tab.isHibernated ? 0 : proc?.memoryKB ?? tab.memoryKB ?? 0;
        const tabLabel = tab.title || tab.url;
        return { tab, proc, cpuVal, memKB, tabLabel };
      })
      .filter((item) => {
        if (taskFilter === 'active' && item.tab.isHibernated) return false;
        if (taskFilter === 'hibernated' && !item.tab.isHibernated) return false;
        if (!q) return true;
        return (
          item.tabLabel.toLowerCase().includes(q) ||
          item.tab.url.toLowerCase().includes(q) ||
          (item.proc ? String(item.proc.pid).includes(q) : false)
        );
      });

    return mapped.sort((a, b) => {
      const mult = sortDir === 'asc' ? 1 : -1;
      if (sortCol === 'name') return a.tabLabel.localeCompare(b.tabLabel) * mult;
      if (sortCol === 'cpu') return (a.cpuVal - b.cpuVal) * mult;
      return (a.memKB - b.memKB) * mult;
    });
  }, [tabs, processByTabId, taskSearch, taskFilter, sortCol, sortDir]);

  const maxTaskMemKB = useMemo(() => {
    let maxVal = 64 * 1024;
    for (const p of sortedCoreProcesses) {
      if (p.memoryKB > maxVal) maxVal = p.memoryKB;
    }
    for (const item of sortedTabs) {
      if (item.memKB > maxVal) maxVal = item.memKB;
    }
    return maxVal;
  }, [sortedCoreProcesses, sortedTabs]);

  const renderSortIcon = (col: SortColumn) => {
    if (sortCol !== col) return null;
    return sortDir === 'asc' ? (
      <ArrowUp className="w-3 h-3 inline ms-1" />
    ) : (
      <ArrowDown className="w-3 h-3 inline ms-1" />
    );
  };

  const getAriaSort = (col: SortColumn): 'ascending' | 'descending' | 'none' => {
    if (sortCol !== col) return 'none';
    return sortDir === 'asc' ? 'ascending' : 'descending';
  };

  const taskRows = useMemo(
    () => [
      ...sortedCoreProcesses.map((proc) => ({
        kind: 'core' as const,
        key: `proc-${proc.pid}`,
        proc,
      })),
      ...sortedTabs.map((item) => ({
        kind: 'tab' as const,
        key: item.tab.id,
        item,
      })),
    ],
    [sortedCoreProcesses, sortedTabs]
  );

  const taskVirtual = useVirtualList({
    items: taskRows,
    itemHeight: TASK_ROW_HEIGHT,
    overscan: 6,
  });
  const topSpacerHeight = taskVirtual.offsetY;
  const bottomSpacerHeight = Math.max(
    0,
    taskVirtual.totalHeight - taskVirtual.offsetY - taskVirtual.visibleItems.length * TASK_ROW_HEIGHT
  );

  return (
    <div className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] overflow-hidden">
      <div className="px-5 py-4 border-b border-[var(--aether-border)] space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
            {t('perf.tasksTitle')}
          </h2>
          <div className="flex flex-wrap items-center gap-2">
            <div className="flex items-center gap-1.5 h-8 px-3 rounded-r-lg bg-tonal-tile border border-transparent focus-within:border-accent focus-within:ring-2 focus-within:ring-accent/50 shadow-[var(--aether-shadow-rest)]">
              <Search className="w-3 h-3 text-chrome-muted shrink-0" />
              <input
                value={taskSearch}
                onChange={(e) => setTaskSearch(e.target.value)}
                placeholder={t('perf.filterTasks')}
                aria-label={t('perf.filterTasks')}
                className="w-36 sm:w-44 bg-transparent text-[11.5px] outline-none placeholder:text-chrome-muted"
              />
              {taskSearch && (
                <button
                  type="button"
                  aria-label={t('common.clear')}
                  onClick={() => setTaskSearch('')}
                  className="text-chrome-muted hover:text-chrome"
                >
                  <X className="w-3 h-3" />
                </button>
              )}
            </div>
            <span className="font-mono text-[11px] text-chrome-muted tabular-nums">
              {metrics?.processes.length ?? 0} {t('perf.processesUnit')} •{' '}
              {t('workspace.tabsCount', { count: tabs.length })}
            </span>
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-1.5">
          {(
            [
              { id: 'all', label: t('common.all') },
              { id: 'active', label: t('perf.activeTab') },
              { id: 'hibernated', label: t('tabs.hibernated') },
              { id: 'core', label: t('perf.core') },
            ] as Array<{ id: TaskFilter; label: string }>
          ).map((pill) => (
            <button
              key={pill.id}
              type="button"
              aria-pressed={taskFilter === pill.id}
              onClick={() => setTaskFilter(pill.id)}
              className={`h-7 px-3 rounded-full text-[11px] font-medium transition-colors ${
                taskFilter === pill.id
                  ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-semibold'
                  : 'bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-chrome-muted hover:text-chrome'
              }`}
            >
              {pill.label}
            </button>
          ))}
        </div>
      </div>
      <div
        ref={taskVirtual.containerRef}
        onScroll={taskVirtual.onScroll}
        className="overflow-x-auto overflow-y-auto max-h-[420px]"
      >
        <table className="w-full text-start text-[12px]">
          <thead className="bg-[var(--aether-tonal-surface)] text-chrome-muted font-mono text-[11px] uppercase sticky top-0 z-10">
            <tr>
              <th aria-sort={getAriaSort('name')} className="px-4 py-2">
                <button
                  type="button"
                  onClick={() => toggleSort('name')}
                  className="inline-flex items-center font-semibold hover:text-chrome uppercase"
                >
                  {t('perf.colTask')}
                  {renderSortIcon('name')}
                </button>
              </th>
              {!compact && <th className="px-3 py-2">{t('perf.colType')}</th>}
              <th aria-sort={getAriaSort('cpu')} className="px-3 py-2 text-end">
                <button
                  type="button"
                  onClick={() => toggleSort('cpu')}
                  className="inline-flex items-center justify-end font-semibold hover:text-chrome uppercase"
                >
                  {t('perf.colCpu')}
                  {renderSortIcon('cpu')}
                </button>
              </th>
              <th aria-sort={getAriaSort('memory')} className="px-3 py-2 text-end">
                <button
                  type="button"
                  onClick={() => toggleSort('memory')}
                  className="inline-flex items-center justify-end font-semibold hover:text-chrome uppercase"
                >
                  {t('perf.colMemory')}
                  {renderSortIcon('memory')}
                </button>
              </th>
              <th className="px-4 py-2 text-end">{t('perf.colActions')}</th>
            </tr>
          </thead>
          <tbody className="divide-y divide-[var(--aether-border)]">
            {taskRows.length === 0 ? (
              <tr>
                <td
                  colSpan={compact ? 4 : 5}
                  className="px-4 py-8 text-center text-[12px] text-chrome-muted"
                >
                  {t('perf.noMatchingTasks')}
                </td>
              </tr>
            ) : (
              <>
                {topSpacerHeight > 0 && (
                  <tr aria-hidden="true">
                    <td
                      colSpan={compact ? 4 : 5}
                      style={{ height: topSpacerHeight, padding: 0, border: 0 }}
                    />
                  </tr>
                )}
                {taskVirtual.visibleItems.map(({ item: row }) => {
                  if (row.kind === 'core') {
                    return <CoreProcessRow key={row.key} proc={row.proc} compact={compact} />;
                  }
                  const { tab, proc, cpuVal, memKB, tabLabel } = row.item;
                  return (
                    <TabTaskRow
                      key={row.key}
                      tabId={tab.id}
                      isHibernated={Boolean(tab.isHibernated)}
                      isSuspended={Boolean(tab.isSuspended)}
                      isPinned={Boolean(tab.isPinned)}
                      pid={proc?.pid}
                      cpuVal={cpuVal}
                      memKB={memKB}
                      maxTaskMemKB={maxTaskMemKB}
                      tabLabel={tabLabel}
                      compact={compact}
                      confirmingKill={confirmKillTabId === tab.id}
                      onActivate={handleActivateTab}
                      onToggleHibernate={handleToggleHibernate}
                      onRequestKill={handleRequestKill}
                      onCancelKill={handleCancelKill}
                      onConfirmKill={handleConfirmKill}
                      onCloseTab={handleCloseTab}
                    />
                  );
                })}
                {bottomSpacerHeight > 0 && (
                  <tr aria-hidden="true">
                    <td
                      colSpan={compact ? 4 : 5}
                      style={{ height: bottomSpacerHeight, padding: 0, border: 0 }}
                    />
                  </tr>
                )}
              </>
            )}
          </tbody>
        </table>
      </div>
    </div>
  );
});
LiveTaskManager.displayName = 'LiveTaskManager';
