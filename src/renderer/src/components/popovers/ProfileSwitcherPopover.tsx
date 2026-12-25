import React, { useState } from 'react';
import {
  Check,
  ExternalLink,
  Lock,
  Pencil,
  Plus,
  Trash2,
  User,
  Users,
} from 'lucide-react';
import type { BrowserProfile } from '@shared/types';
import { useProfiles, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { ACCENT_PRESETS, getContrastTextColor } from '../../utils/theme';
import { AnchoredPopover } from '../AnchoredPopover';
import { PageHeader } from '../ui/PageHeader';
import {
  ariaLabelButtonSelector,
  popoverTriggerSelector,
  usePopoverAnchorRect,
} from './usePopoverAnchor';

const DEFAULT_PROFILE_COLOR: string = ACCENT_PRESETS[0]!.hex;
const PROFILE_COLOR_SWATCHES: readonly string[] = ACCENT_PRESETS.slice(0, 8).map((p) => p.hex);

const PROFILE_BADGE_OPTIONS = ['', '💼', '🎮', '🧪', '🎨', '🛡️', '🚀', '📚'] as const;

function getProfileMonogram(name: string): string {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  if (parts.length >= 2) {
    return `${parts[0]!.charAt(0)}${parts[1]!.charAt(0)}`.toUpperCase();
  }
  const word = parts[0] ?? '';
  return word.slice(0, 2).toUpperCase();
}

interface ProfileFormFieldsProps {
  title: string;
  name: string;
  onNameChange: (val: string) => void;
  avatarColor: string;
  onAvatarColorChange: (val: string) => void;
  avatarEmoji: string;
  onAvatarEmojiChange: (val: string) => void;
  submitLabel: string;
  onSubmit: (e: React.FormEvent) => void;
  onCancel: () => void;
  busy?: boolean;
}

const ProfileFormFields: React.FC<ProfileFormFieldsProps> = ({
  title,
  name,
  onNameChange,
  avatarColor,
  onAvatarColorChange,
  avatarEmoji,
  onAvatarEmojiChange,
  submitLabel,
  onSubmit,
  onCancel,
  busy = false,
}) => {
  const { t } = useI18n();

  return (
    <form
      onSubmit={onSubmit}
      className="p-3 rounded-ae-lg bg-tonal-tile shadow-ae-rest ring-1 ring-[color-mix(in_srgb,var(--aether-tonal-indigo)_40%,transparent)] space-y-2.5"
    >
      <div className="aether-section-label text-[var(--aether-tonal-indigo)]">{title}</div>
      <label className="block space-y-1">
        <span className="text-micro font-medium text-chrome-muted">
          {t('profiles.nameLabel')}
        </span>
        <input
          autoFocus
          type="text"
          aria-label={t('profiles.nameLabel')}
          value={name}
          onChange={(e) => onNameChange(e.target.value)}
          placeholder={t('profiles.namePlaceholder')}
          maxLength={64}
          className="aether-input w-full px-2.5 py-1.5 text-caption"
        />
      </label>

      <div className="space-y-1">
        <span className="block text-micro font-medium text-chrome-muted">
          {t('profiles.avatarEmoji')}
        </span>
        <div className="grid grid-cols-8 gap-1">
          {PROFILE_BADGE_OPTIONS.map((emoji) => {
            const isMonogram = emoji === '';
            const selected = isMonogram ? !avatarEmoji || avatarEmoji === '🌐' : avatarEmoji === emoji;
            const monogramText = getProfileMonogram(name);
            return (
              <button
                key={emoji || 'monogram'}
                type="button"
                aria-label={isMonogram ? t('profiles.avatarEmoji') : emoji}
                aria-pressed={selected}
                onClick={() => onAvatarEmojiChange(emoji)}
                className={`h-7 rounded-ae-md text-body flex items-center justify-center transition-colors ${
                  selected
                    ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shadow-ae-rest'
                    : 'bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome'
                }`}
              >
                {isMonogram ? (
                  monogramText ? (
                    <span className="text-micro font-semibold tracking-tight">{monogramText}</span>
                  ) : (
                    <User className="w-3.5 h-3.5" />
                  )
                ) : (
                  emoji
                )}
              </button>
            );
          })}
        </div>
      </div>

      <div className="space-y-1">
        <span className="block text-micro font-medium text-chrome-muted">
          {t('profiles.avatarColor')}
        </span>
        <div className="flex items-center gap-1.5 flex-wrap">
          {PROFILE_COLOR_SWATCHES.map((hex) => {
            const selected = avatarColor.toLowerCase() === hex.toLowerCase();
            return (
              <button
                key={hex}
                type="button"
                aria-label={hex}
                aria-pressed={selected}
                onClick={() => onAvatarColorChange(hex)}
                className={`w-5 h-5 rounded-full flex items-center justify-center transition-transform ${
                  selected ? 'ring-2 ring-[var(--aether-text)] scale-110' : 'opacity-85 hover:opacity-100'
                }`}
                style={{ backgroundColor: hex, color: getContrastTextColor(hex) }}
              >
                {selected && <Check className="w-3 h-3 stroke-[3]" />}
              </button>
            );
          })}
        </div>
      </div>

      <div className="flex items-center gap-1.5 pt-0.5">
        <button
          type="submit"
          disabled={busy || !name.trim()}
          className="inline-flex items-center justify-center gap-1.5 flex-1 py-1.5 rounded-ae-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-micro font-semibold hover:opacity-95 disabled:opacity-45"
        >
          <Check className="w-3.5 h-3.5" />
          <span>{submitLabel}</span>
        </button>
        <button
          type="button"
          onClick={onCancel}
          className="aether-btn-secondary px-3 py-1.5 text-micro rounded-ae-md"
        >
          {t('common.cancel')}
        </button>
      </div>
    </form>
  );
};

const ProfileSwitcherContent: React.FC<{ onClose?: () => void }> = ({ onClose }) => {
  const {
    profiles,
    activeProfileId,
    createProfile,
    updateProfile,
    deleteProfile,
    switchProfile,
  } = useProfiles();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [creating, setCreating] = useState(false);
  const [newName, setNewName] = useState('');
  const [newColor, setNewColor] = useState<string>(DEFAULT_PROFILE_COLOR);
  const [newEmoji, setNewEmoji] = useState<string>('');

  const [editingId, setEditingId] = useState<string | null>(null);
  const [editName, setEditName] = useState('');
  const [editColor, setEditColor] = useState<string>(DEFAULT_PROFILE_COLOR);
  const [editEmoji, setEditEmoji] = useState<string>('');

  const [busy, setBusy] = useState(false);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);

  const startEdit = (profile: BrowserProfile) => {
    setCreating(false);
    setEditingId(profile.id);
    setEditName(profile.name);
    setEditColor(profile.avatarColor || DEFAULT_PROFILE_COLOR);
    setEditEmoji(profile.avatarEmoji === '🌐' ? '' : profile.avatarEmoji || '');
  };

  const handleCreate = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = newName.trim();
    if (!trimmed || busy) return;
    setBusy(true);
    try {
      const created = await createProfile({
        name: trimmed,
        avatarColor: newColor,
        avatarEmoji: newEmoji,
      });
      if (created) {
        showToast(t('profiles.createdToast', { name: created.name }), 'success');
        setNewName('');
        setCreating(false);
      }
    } finally {
      setBusy(false);
    }
  };

  const handleSaveEdit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!editingId || !editName.trim() || busy) return;
    setBusy(true);
    try {
      const updated = await updateProfile({
        id: editingId,
        name: editName.trim(),
        avatarColor: editColor,
        avatarEmoji: editEmoji,
      });
      if (updated) {
        showToast(t('profiles.updatedToast'), 'success');
        setEditingId(null);
      }
    } finally {
      setBusy(false);
    }
  };

  const handleSwitch = async (profile: BrowserProfile) => {
    if (busy) return;
    setBusy(true);
    try {
      const res = await switchProfile(profile.id);
      if (res?.ok) {
        showToast(t('profiles.switchedToast', { name: profile.name }), 'success');
        onClose?.();
      }
    } finally {
      setBusy(false);
    }
  };

  const handleDelete = async (profile: BrowserProfile) => {
    if (profile.id === 'default' || busy) return;
    setBusy(true);
    try {
      const ok = await deleteProfile(profile.id);
      if (ok) {
        showToast(t('profiles.deletedToast'), 'info');
        setConfirmDeleteId(null);
        if (editingId === profile.id) {
          setEditingId(null);
        }
      }
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-2.5">
      <div className="space-y-1.5">
        {profiles.map((profile) => {
          const isActive = profile.id === activeProfileId;
          const isDefault = profile.id === 'default';
          const isEditing = editingId === profile.id;

          if (isEditing) {
            return (
              <ProfileFormFields
                key={profile.id}
                title={t('profiles.edit')}
                name={editName}
                onNameChange={setEditName}
                avatarColor={editColor}
                onAvatarColorChange={setEditColor}
                avatarEmoji={editEmoji}
                onAvatarEmojiChange={setEditEmoji}
                submitLabel={t('common.save')}
                onSubmit={(e) => void handleSaveEdit(e)}
                onCancel={() => setEditingId(null)}
                busy={busy}
              />
            );
          }

          const swatchHex = profile.avatarColor || DEFAULT_PROFILE_COLOR;

          return (
            <div
              key={profile.id}
              data-profile-id={profile.id}
              data-profile-active={isActive ? 'true' : 'false'}
              className={`group flex items-center gap-2 px-2.5 py-2.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest transition-colors text-chrome ${
                isActive
                  ? 'ring-1 ring-[color-mix(in_srgb,var(--aether-tonal-indigo)_55%,transparent)]'
                  : 'hover:bg-[var(--aether-tonal-surface)]'
              }`}
            >
              <button
                type="button"
                disabled={busy}
                aria-label={`${t('profiles.switch')}: ${profile.name}`}
                onClick={() => void handleSwitch(profile)}
                className="flex-1 min-w-0 flex items-center gap-2.5 text-start rounded-ae-lg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent-ring)]"
              >
                <span
                  className="w-8 h-8 rounded-full flex items-center justify-center text-caption font-semibold tracking-tight shrink-0 shadow-ae-rest"
                  style={{
                    backgroundColor: swatchHex,
                    color: getContrastTextColor(swatchHex),
                  }}
                >
                  {profile.avatarEmoji && profile.avatarEmoji !== '🌐'
                    ? profile.avatarEmoji
                    : getProfileMonogram(profile.name) || <User className="w-4 h-4" />}
                </span>

                <div className="flex-1 min-w-0">
                  <div className="flex items-center gap-1.5 flex-wrap">
                    <span className="text-caption font-semibold truncate">{profile.name}</span>
                    {isActive && (
                      <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]">
                        {t('profiles.activeBadge')}
                      </span>
                    )}
                    {isDefault && (
                      <span className="aether-badge bg-[var(--aether-tonal-surface)] text-chrome-secondary">
                        {t('profiles.defaultBadge')}
                      </span>
                    )}
                  </div>
                  <div className="text-micro text-chrome-muted truncate flex items-center gap-1 mt-0.5">
                    <ExternalLink className="w-3 h-3 shrink-0" />
                    <span>{t('profiles.launchWindow')}</span>
                  </div>
                </div>
              </button>

              <div className="flex items-center gap-0.5 shrink-0">
                <button
                  type="button"
                  aria-label={`${t('profiles.edit')} ${profile.name}`}
                  title={t('profiles.edit')}
                  onClick={() => startEdit(profile)}
                  className="btn-ghost w-7 h-7"
                >
                  <Pencil className="w-3.5 h-3.5" />
                </button>
                {isDefault ? (
                  <button
                    type="button"
                    disabled
                    aria-label={`${t('profiles.delete')} ${profile.name}`}
                    title={t('profiles.deleteProtected')}
                    className="btn-ghost w-7 h-7 opacity-35 cursor-not-allowed"
                  >
                    <Lock className="w-3.5 h-3.5" />
                  </button>
                ) : confirmDeleteId === profile.id ? (
                  <div className="flex items-center gap-1 shrink-0">
                    <button
                      type="button"
                      disabled={busy}
                      aria-label={`${t('profiles.confirmDelete') === 'profiles.confirmDelete' ? 'Confirm delete' : t('profiles.confirmDelete')}: ${profile.name}`}
                      onClick={() => void handleDelete(profile)}
                      className="px-2 py-1 rounded-ae-md bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-micro font-semibold hover:opacity-90 disabled:opacity-50"
                    >
                      {t('common.delete')}
                    </button>
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => setConfirmDeleteId(null)}
                      className="px-1.5 py-1 rounded-ae-md bg-[var(--aether-tonal-surface)] text-micro text-chrome"
                    >
                      {t('common.cancel')}
                    </button>
                  </div>
                ) : (
                  <button
                    type="button"
                    disabled={busy}
                    aria-label={`${t('profiles.delete')} ${profile.name}`}
                    title={t('profiles.delete')}
                    onClick={() => setConfirmDeleteId(profile.id)}
                    className="btn-ghost w-7 h-7 hover:bg-[var(--aether-danger-bg)] hover:text-[var(--aether-danger-fg)]"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                )}
              </div>
            </div>
          );
        })}
      </div>

      {creating ? (
        <ProfileFormFields
          title={t('profiles.create')}
          name={newName}
          onNameChange={setNewName}
          avatarColor={newColor}
          onAvatarColorChange={setNewColor}
          avatarEmoji={newEmoji}
          onAvatarEmojiChange={setNewEmoji}
          submitLabel={t('common.add')}
          onSubmit={(e) => void handleCreate(e)}
          onCancel={() => {
            setCreating(false);
            setNewName('');
          }}
          busy={busy}
        />
      ) : (
        <button
          type="button"
          onClick={() => {
            setEditingId(null);
            setCreating(true);
          }}
          className="aether-btn-secondary w-full py-1.5 text-caption"
        >
          <Plus className="w-3.5 h-3.5 text-accent" />
          <span>{t('profiles.create')}</span>
        </button>
      )}
    </div>
  );
};

interface ProfileSwitcherPopoverProps {
  isOpen?: boolean;
  onClose?: () => void;
  anchorRef?: React.RefObject<HTMLElement | null>;
}

export const ProfileSwitcherPopover: React.FC<ProfileSwitcherPopoverProps> = ({
  isOpen = true,
  onClose,
  anchorRef,
}) => {
  const { t } = useI18n();
  const fallbackRect = usePopoverAnchorRect(isOpen && !anchorRef, [
    popoverTriggerSelector('profiles'),
    ariaLabelButtonSelector(t('profiles.title')),
  ]);

  if (!isOpen) return null;

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={onClose ?? (() => {})}
      ariaLabel={t('profiles.title')}
      anchorRef={anchorRef}
      anchorRect={anchorRef ? undefined : fallbackRect}
      align="end"
      size="sm"
      closeLabel={t('common.close')}
      icon={
        <div className="w-7 h-7 rounded-ae-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
          <Users className="w-3.5 h-3.5" />
        </div>
      }
      title={t('profiles.title')}
      subtitle={t('profiles.subtitle')}
    >
      <div className="p-3.5">
        <ProfileSwitcherContent onClose={onClose} />
      </div>
    </AnchoredPopover>
  );
};
ProfileSwitcherPopover.displayName = 'ProfileSwitcherPopover';

export const ProfilesPageView: React.FC = () => {
  const { t } = useI18n();

  return (
    <div className="w-full h-full overflow-y-auto bg-[var(--aether-tonal-surface-lowest)] text-chrome">
      <div className="max-w-2xl mx-auto px-6 py-7 space-y-5">
        <PageHeader
          icon={<Users className="w-4 h-4" />}
          title={t('profiles.title')}
          subtitle={t('profiles.subtitle')}
        />

        <div className="p-4 rounded-ae-2xl bg-[var(--aether-tonal-surface-low)] shadow-ae-bento">
          <ProfileSwitcherContent />
        </div>
      </div>
    </div>
  );
};
ProfilesPageView.displayName = 'ProfilesPageView';
