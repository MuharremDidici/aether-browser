import React, { useEffect, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { TabMetricsDeltaMap } from '@shared/types';
import { TabMetricsContext, type TabMetricsMap, useApi } from '../contexts';
import { mergeTabMetricDeltas } from '../tabSharing';

export const TabMetricsProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const [tabMetrics, setTabMetrics] = useState<TabMetricsMap>({});

  useEffect(() => {
    const applyDeltas = (deltas: TabMetricsDeltaMap | unknown) => {
      setTabMetrics((prev) => mergeTabMetricDeltas(prev, deltas));
    };

    const unsubs: Array<() => void> = [];

    if (typeof api.on.tabMetricsUpdated === 'function') {
      unsubs.push(api.on.tabMetricsUpdated(applyDeltas));
    }

    unsubs.push(
      api.on.tabsUpdated((payload) => {
        setTabMetrics((prev) => {
          const keys = Object.keys(prev);
          if (keys.length === 0) return prev;
          const openIds = new Set(payload.tabs.map((t) => t.id));
          let changed = false;
          const next: TabMetricsMap = {};
          for (const k of keys) {
            if (openIds.has(k)) {
              next[k] = prev[k]!;
            } else {
              changed = true;
            }
          }
          return changed ? next : prev;
        });
      })
    );

    if (typeof window !== 'undefined') {
      const handleCustomEvent = (event: Event) => {
        const custom = event as CustomEvent<unknown>;
        applyDeltas(custom.detail);
      };
      window.addEventListener('aether:tab-metrics-updated', handleCustomEvent);
      unsubs.push(() =>
        window.removeEventListener('aether:tab-metrics-updated', handleCustomEvent)
      );
    }

    return () => {
      unsubs.forEach((u) => u());
    };
  }, [api]);

  return <TabMetricsContext.Provider value={tabMetrics}>{children}</TabMetricsContext.Provider>;
};
