import React, { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { BrowserProfile, ProfileSwitchResult, ProfilesManifest } from '@shared/types';
import { normalizeLang, translateCached } from '../../i18n/localeCache';
import type { LanguageCode } from '../../i18n/types';
import { useBootstrapCoordinator } from '../bootstrapCoordinator';
import {
  DEFAULT_PROFILES_MANIFEST,
  ProfilesContext,
  SettingsDispatchContext,
  TelemetryDispatchContext,
  useApi,
} from '../contexts';
import type { ProfilesContextValue } from '../types';

export const ProfilesProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const bootstrapCoordinator = useBootstrapCoordinator();
  const settingsDispatch = useContext(SettingsDispatchContext);
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;

  const [profilesManifest, setProfilesManifest] = useState<ProfilesManifest>(
    DEFAULT_PROFILES_MANIFEST
  );
  const listSeqRef = useRef(0);
  const mutSeqRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    let active = true;
    const startListSeq = listSeqRef.current;
    const startMutSeq = mutSeqRef.current;
    const unsub = api.on.profilesUpdated((manifest) => {
      if (!manifest) return;
      mutSeqRef.current += 1;
      listSeqRef.current += 1;
      setProfilesManifest(manifest);
    });

    const loadFallback = () => {
      api.profiles
        .list()
        .then((manifest) => {
          if (
            active &&
            mountedRef.current &&
            manifest &&
            listSeqRef.current === startListSeq &&
            mutSeqRef.current === startMutSeq
          ) {
            setProfilesManifest(manifest);
          }
        })
        .catch(() => {});
    };

    if (bootstrapCoordinator && !apiProp) {
      void bootstrapCoordinator.waitForSnapshot().then((snapshot) => {
        if (
          !active ||
          !mountedRef.current ||
          listSeqRef.current !== startListSeq ||
          mutSeqRef.current !== startMutSeq
        ) {
          return;
        }
        const bootProfiles = snapshot?.bootstrap?.profiles;
        if (bootProfiles) {
          setProfilesManifest(bootProfiles);
          return;
        }
        loadFallback();
      });
    } else {
      loadFallback();
    }

    return () => {
      active = false;
      unsub();
    };
  }, [api, apiProp, bootstrapCoordinator]);

  const refreshProfiles = useCallback(async (): Promise<ProfilesManifest | null> => {
    const reqListSeq = ++listSeqRef.current;
    const startMutSeq = mutSeqRef.current;
    try {
      const manifest = await api.profiles.list();
      if (
        mountedRef.current &&
        listSeqRef.current === reqListSeq &&
        mutSeqRef.current === startMutSeq
      ) {
        setProfilesManifest(manifest);
      }
      return manifest;
    } catch {
      return null;
    }
  }, [api]);

  const createProfile = useCallback(
    async (
      input: string | { name: string; avatarColor?: string; avatarEmoji?: string }
    ): Promise<BrowserProfile | null> => {
      try {
        const reqMutSeq = ++mutSeqRef.current;
        const created = await api.profiles.create(input);
        const reqListSeq = ++listSeqRef.current;
        const manifest = await api.profiles.list().catch(() => null);
        if (
          manifest &&
          mountedRef.current &&
          mutSeqRef.current === reqMutSeq &&
          listSeqRef.current === reqListSeq
        ) {
          setProfilesManifest(manifest);
        }
        return created;
      } catch (err) {
        const msg =
          err instanceof Error && err.message.trim()
            ? err.message
            : translateCached(langRef.current, 'common.actionFailed');
        telemetryDispatch?.showToast(msg, 'error');
        return null;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const updateProfile = useCallback(
    async (patch: {
      id: string;
      name?: string;
      avatarColor?: string;
      avatarEmoji?: string;
    }): Promise<BrowserProfile | null> => {
      try {
        const reqMutSeq = ++mutSeqRef.current;
        const updated = await api.profiles.update(patch);
        const reqListSeq = ++listSeqRef.current;
        const manifest = await api.profiles.list().catch(() => null);
        if (
          manifest &&
          mountedRef.current &&
          mutSeqRef.current === reqMutSeq &&
          listSeqRef.current === reqListSeq
        ) {
          setProfilesManifest(manifest);
        }
        return updated;
      } catch (err) {
        const msg =
          err instanceof Error && err.message.trim()
            ? err.message
            : translateCached(langRef.current, 'common.actionFailed');
        telemetryDispatch?.showToast(msg, 'error');
        return null;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const deleteProfile = useCallback(
    async (id: string): Promise<boolean> => {
      try {
        const reqMutSeq = ++mutSeqRef.current;
        const manifest = await api.profiles.delete(id);
        if (mountedRef.current && mutSeqRef.current === reqMutSeq) {
          listSeqRef.current += 1;
          setProfilesManifest(manifest);
        }
        return true;
      } catch (err) {
        const msg =
          err instanceof Error && err.message.trim()
            ? err.message
            : translateCached(langRef.current, 'common.actionFailed');
        telemetryDispatch?.showToast(msg, 'error');
        return false;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const switchProfile = useCallback(
    async (id: string): Promise<ProfileSwitchResult | null> => {
      try {
        const reqMutSeq = ++mutSeqRef.current;
        const res = await api.profiles.switch(id);
        if (res?.manifest && mountedRef.current && mutSeqRef.current === reqMutSeq) {
          listSeqRef.current += 1;
          setProfilesManifest(res.manifest);
        }
        return res;
      } catch (err) {
        const msg =
          err instanceof Error && err.message.trim()
            ? err.message
            : translateCached(langRef.current, 'common.actionFailed');
        telemetryDispatch?.showToast(msg, 'error');
        return null;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const profiles = profilesManifest.profiles;
  const activeProfileId = profilesManifest.activeProfileId;
  const activeProfile = useMemo(
    () => profiles.find((p) => p.id === activeProfileId) ?? profiles[0] ?? null,
    [profiles, activeProfileId]
  );

  const value = useMemo<ProfilesContextValue>(
    () => ({
      profilesManifest,
      profiles,
      activeProfileId,
      activeProfile,
      refreshProfiles,
      createProfile,
      updateProfile,
      deleteProfile,
      switchProfile,
    }),
    [
      profilesManifest,
      profiles,
      activeProfileId,
      activeProfile,
      refreshProfiles,
      createProfile,
      updateProfile,
      deleteProfile,
      switchProfile,
    ]
  );

  return <ProfilesContext.Provider value={value}>{children}</ProfilesContext.Provider>;
};
