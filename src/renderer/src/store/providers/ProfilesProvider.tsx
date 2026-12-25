import React, { useCallback, useContext, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { BrowserProfile, ProfileSwitchResult, ProfilesManifest } from '@shared/types';
import { normalizeLang, translateCached } from '../../i18n/localeCache';
import type { LanguageCode } from '../../i18n/types';
import { useVersionedManifest } from './useVersionedManifest';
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
  const settingsDispatch = useContext(SettingsDispatchContext);
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;

  const [profilesManifest, setProfilesManifest] = useState<ProfilesManifest>(
    DEFAULT_PROFILES_MANIFEST
  );

  const applyManifest = useCallback((manifest: ProfilesManifest) => {
    if (manifest) {
      setProfilesManifest(manifest);
    }
  }, []);

  const fetchManifest = useCallback(() => api.profiles.list(), [api]);

  const { runRefresh, beginMutation } = useVersionedManifest<ProfilesManifest>({
    api,
    hasExplicitApiProp: Boolean(apiProp),
    scope: 'ProfilesProvider',
    subscribe: (applyPush) =>
      api.on.profilesUpdated((manifest) => {
        if (manifest) applyPush(manifest);
      }),
    extractFromSnapshot: (snapshot) => snapshot?.bootstrap?.profiles,
    fetchManifest,
    onApply: applyManifest,
  });

  const refreshProfiles = useCallback(async (): Promise<ProfilesManifest | null> => {
    return runRefresh();
  }, [runRefresh]);

  const createProfile = useCallback(
    async (
      input: string | { name: string; avatarColor?: string; avatarEmoji?: string }
    ): Promise<BrowserProfile | null> => {
      try {
        const mut = beginMutation();
        const created = await api.profiles.create(input);
        await mut.refetchAndCommit();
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
    [api, beginMutation, telemetryDispatch, langRef]
  );

  const updateProfile = useCallback(
    async (patch: {
      id: string;
      name?: string;
      avatarColor?: string;
      avatarEmoji?: string;
    }): Promise<BrowserProfile | null> => {
      try {
        const mut = beginMutation();
        const updated = await api.profiles.update(patch);
        await mut.refetchAndCommit();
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
    [api, beginMutation, telemetryDispatch, langRef]
  );

  const deleteProfile = useCallback(
    async (id: string): Promise<boolean> => {
      try {
        const mut = beginMutation();
        const manifest = await api.profiles.delete(id);
        mut.commit(manifest);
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
    [api, beginMutation, telemetryDispatch, langRef]
  );

  const switchProfile = useCallback(
    async (id: string): Promise<ProfileSwitchResult | null> => {
      try {
        const mut = beginMutation();
        const res = await api.profiles.switch(id);
        if (res?.manifest) {
          mut.commit(res.manifest);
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
    [api, beginMutation, telemetryDispatch, langRef]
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
