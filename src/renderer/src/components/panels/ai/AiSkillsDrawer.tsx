import React, { useCallback, useEffect, useState } from 'react';
import { Loader2, Pencil, Play, Plus, Trash2, X } from 'lucide-react';
import type { AetherAPI } from '@shared/ipc';
import type {
  AiPosture,
  PilotRunState,
  PilotSkillManifest,
  WorkCanvas,
  WorkExpedition,
} from '@shared/types';
import { Checkbox } from '../../Checkbox';

export const CANONICAL_SKILL_TOOLS = [
  'list_tabs',
  'read_ax_tree',
  'screenshot',
  'navigate',
  'click',
  'type_text',
] as const;

type SkillRunResponse = {
  ok: boolean;
  kind?: 'expedition' | 'pilotRun';
  expedition?: WorkExpedition;
  canvas?: WorkCanvas | null;
  run?: PilotRunState;
  error?: string;
};

type PilotSkillsApiExtras = {
  skillsList?: () => Promise<
    PilotSkillManifest[] | { ok: boolean; skills?: PilotSkillManifest[]; error?: string }
  >;
  skillsUpsert?: (
    manifest: PilotSkillManifest
  ) => Promise<
    PilotSkillManifest | { ok: boolean; skill?: PilotSkillManifest; error?: string }
  >;
  skillsDelete?: (
    id: string
  ) => Promise<boolean | { ok: boolean; deleted?: boolean; error?: string }>;
  skillsRun?: (params: {
    skillId: string;
    goal: string;
    tabId?: string;
  }) => Promise<SkillRunResponse>;
};

const SKILL_ID_RE = /^[a-z0-9][a-z0-9_-]{1,63}$/;

interface SkillDraft {
  id: string;
  name: string;
  description: string;
  version: string;
  maxSteps: number;
  requiredPosture: Exclude<AiPosture, 'pure'>;
  minTierOverride: '' | '0' | '1' | '2' | '3';
  allowedTools: string[];
  promptTemplate: string;
}

const EMPTY_DRAFT: SkillDraft = {
  id: '',
  name: '',
  description: '',
  version: '1.0.0',
  maxSteps: 6,
  requiredPosture: 'assist',
  minTierOverride: '',
  allowedTools: ['read_ax_tree'],
  promptTemplate: 'Analyze the page for: {{goal}}',
};

function draftFromSkill(skill: PilotSkillManifest): SkillDraft {
  const tierVal =
    skill.minTierOverride === 0 ||
    skill.minTierOverride === 1 ||
    skill.minTierOverride === 2 ||
    skill.minTierOverride === 3
      ? String(skill.minTierOverride)
      : '';
  return {
    id: skill.id,
    name: skill.name,
    description: skill.description,
    version: skill.version || '1.0.0',
    maxSteps: Math.max(1, Math.min(12, skill.maxSteps || 6)),
    requiredPosture: skill.requiredPosture === 'pilot' ? 'pilot' : 'assist',
    minTierOverride: tierVal as SkillDraft['minTierOverride'],
    allowedTools: [...skill.allowedTools],
    promptTemplate: skill.promptTemplate,
  };
}

export interface AiSkillsDrawerProps {
  api: AetherAPI;
  activePosture: Exclude<AiPosture, 'pure'>;
  activeTabId: string | null;
  activeTabTitle?: string;
  onClose: () => void;
  onSkillExecuted: (result: SkillRunResponse) => void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  tl: (key: string, fallback: string) => string;
}

export const AiSkillsDrawer: React.FC<AiSkillsDrawerProps> = React.memo(
  ({
    api,
    activePosture,
    activeTabId,
    activeTabTitle,
    onClose,
    onSkillExecuted,
    showToast,
    tl,
  }) => {
    const [skills, setSkills] = useState<PilotSkillManifest[]>([]);
    const [loading, setLoading] = useState(false);
    const [saving, setSaving] = useState(false);
    const [runningSkillId, setRunningSkillId] = useState<string | null>(null);
    const [goalInput, setGoalInput] = useState('');
    const [formMode, setFormMode] = useState<'closed' | 'create' | 'edit'>('closed');
    const [draft, setDraft] = useState<SkillDraft>(EMPTY_DRAFT);
    const [formError, setFormError] = useState<string | null>(null);
    const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);

    const pilotExtras = (api.pilot ?? {}) as unknown as PilotSkillsApiExtras;

    const loadSkills = useCallback(async () => {
      if (typeof pilotExtras.skillsList !== 'function') {
        setSkills([]);
        return;
      }
      setLoading(true);
      try {
        const res = await pilotExtras.skillsList();
        const list = Array.isArray(res) ? res : (res?.skills ?? []);
        setSkills(Array.isArray(list) ? list : []);
      } catch {
        setSkills([]);
        showToast(tl('skills.unavailable', 'Skills API is unavailable.'), 'error');
      } finally {
        setLoading(false);
      }
    }, [pilotExtras.skillsList, showToast, tl]);

    useEffect(() => {
      void loadSkills();
    }, [loadSkills]);

    const resetForm = () => {
      setFormMode('closed');
      setDraft(EMPTY_DRAFT);
      setFormError(null);
    };

    const openCreate = () => {
      setFormMode('create');
      setDraft(EMPTY_DRAFT);
      setFormError(null);
      setConfirmDeleteId(null);
    };

    const openEdit = (skill: PilotSkillManifest) => {
      setFormMode('edit');
      setDraft(draftFromSkill(skill));
      setFormError(null);
      setConfirmDeleteId(null);
    };

    const toggleTool = (tool: string, checked: boolean) => {
      setDraft((prev) => {
        const set = new Set(prev.allowedTools);
        if (checked) set.add(tool);
        else set.delete(tool);
        return { ...prev, allowedTools: Array.from(set) };
      });
    };

    const validateDraft = (d: SkillDraft): string | null => {
      const id = d.id.trim().toLowerCase();
      if (!SKILL_ID_RE.test(id)) {
        return tl(
          'skills.validationId',
          'ID must be 2–64 chars (lowercase letters, digits, -, _).'
        );
      }
      const name = d.name.trim();
      if (!name || name.length > 120) {
        return tl('skills.validationName', 'Name is required (1–120 chars).');
      }
      const version = d.version.trim();
      if (!version || version.length > 32) {
        return tl('skills.validationVersion', 'Version is required (1–32 chars).');
      }
      if (!Number.isInteger(d.maxSteps) || d.maxSteps < 1 || d.maxSteps > 12) {
        return tl('skills.validationMaxSteps', 'Max steps must be between 1 and 12.');
      }
      if (d.allowedTools.length === 0) {
        return tl('skills.validationTools', 'Select at least one allowed tool.');
      }
      const tpl = d.promptTemplate.trim();
      if (!tpl || tpl.length > 4000) {
        return tl('skills.validationTemplate', 'Prompt template is required (1–4000 chars).');
      }
      return null;
    };

    const handleSave = async (e: React.FormEvent) => {
      e.preventDefault();
      if (saving) return;
      const err = validateDraft(draft);
      if (err) {
        setFormError(err);
        return;
      }
      if (typeof pilotExtras.skillsUpsert !== 'function') {
        showToast(tl('skills.unavailable', 'Skills API is unavailable.'), 'error');
        return;
      }
      setFormError(null);
      setSaving(true);
      const manifest: PilotSkillManifest = {
        id: draft.id.trim().toLowerCase(),
        name: draft.name.trim(),
        description: draft.description.trim(),
        version: draft.version.trim(),
        maxSteps: draft.maxSteps,
        allowedTools: draft.allowedTools,
        promptTemplate: draft.promptTemplate.trim(),
        requiredPosture: draft.requiredPosture,
        ...(draft.minTierOverride !== ''
          ? { minTierOverride: Number(draft.minTierOverride) as 0 | 1 | 2 | 3 }
          : {}),
        builtIn: false,
      };
      try {
        const res = await pilotExtras.skillsUpsert(manifest);
        if (res && typeof res === 'object' && 'ok' in res && res.ok === false) {
          setFormError(res.error || tl('skills.unavailable', 'Skills API is unavailable.'));
          return;
        }
        showToast(tl('skills.saved', 'Skill saved.'), 'success');
        resetForm();
        await loadSkills();
      } catch (saveErr) {
        setFormError(
          saveErr instanceof Error
            ? saveErr.message
            : tl('skills.unavailable', 'Skills API is unavailable.')
        );
      } finally {
        setSaving(false);
      }
    };

    const handleDelete = async (id: string) => {
      if (typeof pilotExtras.skillsDelete !== 'function') {
        showToast(tl('skills.unavailable', 'Skills API is unavailable.'), 'error');
        return;
      }
      try {
        const res = await pilotExtras.skillsDelete(id);
        const ok = typeof res === 'boolean' ? res : Boolean(res?.ok && res?.deleted !== false);
        if (!ok) {
          const errMsg = typeof res === 'object' && res?.error ? res.error : undefined;
          showToast(errMsg || tl('skills.unavailable', 'Skills API is unavailable.'), 'error');
          return;
        }
        setConfirmDeleteId(null);
        setSkills((prev) => prev.filter((s) => s.id !== id));
        showToast(tl('skills.deleted', 'Skill deleted.'), 'success');
      } catch {
        showToast(tl('skills.unavailable', 'Skills API is unavailable.'), 'error');
      }
    };

    const handleRun = async (skill: PilotSkillManifest) => {
      if (runningSkillId) return;
      if (skill.requiredPosture === 'pilot' && activePosture === 'assist') return;
      if (typeof pilotExtras.skillsRun !== 'function') {
        showToast(tl('skills.unavailable', 'Skills API is unavailable.'), 'error');
        return;
      }
      const goal =
        goalInput.trim() ||
        (activeTabTitle?.trim() ? `${skill.name}: ${activeTabTitle.trim()}` : skill.name);
      setRunningSkillId(skill.id);
      try {
        const res = await pilotExtras.skillsRun({
          skillId: skill.id,
          goal,
          tabId: activeTabId ?? undefined,
        });
        if (!res?.ok) {
          showToast(res?.error || tl('skills.unavailable', 'Skills API is unavailable.'), 'error');
          return;
        }
        onSkillExecuted(res);
      } catch (runErr) {
        showToast(
          runErr instanceof Error
            ? runErr.message
            : tl('skills.unavailable', 'Skills API is unavailable.'),
          'error'
        );
      } finally {
        setRunningSkillId(null);
      }
    };

    return (
      <div
        data-testid="ai-skills-drawer"
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.stopPropagation();
            if (formMode !== 'closed') resetForm();
            else onClose();
          }
        }}
        className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] p-2.5 space-y-2 text-[11px]"
      >
        <div className="flex items-center justify-between gap-2">
          <span className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)] truncate">
            {tl('skills.drawerTitle', 'Pilot Skills')}
          </span>
          <div className="flex items-center gap-1 shrink-0">
            {formMode !== 'create' && (
              <button
                type="button"
                onClick={openCreate}
                className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded-[8px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] hover:opacity-90 text-[11px] font-semibold transition-opacity"
              >
                <Plus aria-hidden="true" className="w-3 h-3" />
                <span>{tl('skills.newSkill', 'New Skill')}</span>
              </button>
            )}
            <button
              type="button"
              aria-label={tl('common.close', 'Close')}
              onClick={onClose}
              className="p-0.5 rounded hover:bg-[var(--aether-tonal-surface)] text-chrome-muted"
            >
              <X aria-hidden="true" className="w-3 h-3" />
            </button>
          </div>
        </div>

        <input
          type="text"
          value={goalInput}
          maxLength={400}
          onChange={(e) => setGoalInput(e.target.value)}
          placeholder={tl('skills.goalPlaceholder', 'Optional goal for skill run…')}
          aria-label={tl('skills.goalPlaceholder', 'Optional goal for skill run…')}
          className="w-full px-2 py-1 rounded-[6px] bg-[var(--aether-tonal-surface)] border border-transparent focus:border-[var(--aether-tonal-indigo)] text-[11px] text-chrome placeholder:text-chrome-muted focus-visible:outline-none"
        />

        {formMode !== 'closed' && (
          <form
            onSubmit={(e) => void handleSave(e)}
            className="p-2 rounded-[8px] bg-[var(--aether-tonal-surface)] border border-[var(--aether-border)] space-y-1.5"
          >
            <div className="text-[11px] font-semibold text-chrome">
              {formMode === 'edit'
                ? tl('skills.editSkill', 'Edit Skill')
                : tl('skills.newSkill', 'New Skill')}
            </div>

            <div className="grid grid-cols-2 gap-1.5">
              <label className="space-y-0.5">
                <span className="text-[11px] text-chrome-muted">{tl('skills.idLabel', 'Skill ID')}</span>
                <input
                  type="text"
                  value={draft.id}
                  disabled={formMode === 'edit'}
                  maxLength={64}
                  placeholder={tl('skills.idPlaceholder', 'e.g. my-research-skill')}
                  onChange={(e) => setDraft((p) => ({ ...p, id: e.target.value }))}
                  className="w-full px-2 py-1 rounded-[6px] bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] font-mono text-[11px] text-chrome placeholder:text-chrome-muted focus-visible:outline-none disabled:opacity-55"
                />
              </label>
              <label className="space-y-0.5">
                <span className="text-[11px] text-chrome-muted">{tl('skills.versionLabel', 'Version')}</span>
                <input
                  type="text"
                  value={draft.version}
                  maxLength={32}
                  onChange={(e) => setDraft((p) => ({ ...p, version: e.target.value }))}
                  className="w-full px-2 py-1 rounded-[6px] bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] font-mono text-[11px] text-chrome focus-visible:outline-none"
                />
              </label>
            </div>

            <label className="block space-y-0.5">
              <span className="text-[11px] text-chrome-muted">{tl('skills.nameLabel', 'Name')}</span>
              <input
                type="text"
                value={draft.name}
                maxLength={120}
                placeholder={tl('skills.namePlaceholder', 'Skill display name')}
                onChange={(e) => setDraft((p) => ({ ...p, name: e.target.value }))}
                className="w-full px-2 py-1 rounded-[6px] bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] text-[11px] text-chrome placeholder:text-chrome-muted focus-visible:outline-none"
              />
            </label>

            <label className="block space-y-0.5">
              <span className="text-[11px] text-chrome-muted">{tl('skills.descriptionLabel', 'Description')}</span>
              <input
                type="text"
                value={draft.description}
                maxLength={500}
                placeholder={tl('skills.descriptionPlaceholder', 'What does this skill do?')}
                onChange={(e) => setDraft((p) => ({ ...p, description: e.target.value }))}
                className="w-full px-2 py-1 rounded-[6px] bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] text-[11px] text-chrome placeholder:text-chrome-muted focus-visible:outline-none"
              />
            </label>

            <div className="grid grid-cols-3 gap-1.5">
              <label className="space-y-0.5">
                <span className="text-[11px] text-chrome-muted">{tl('skills.maxStepsLabel', 'Max Steps (1–12)')}</span>
                <input
                  type="number"
                  min={1}
                  max={12}
                  value={draft.maxSteps}
                  onChange={(e) =>
                    setDraft((p) => ({ ...p, maxSteps: Number(e.target.value) }))
                  }
                  className="w-full px-2 py-1 rounded-[6px] bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] font-mono tabular-nums text-[11px] text-chrome focus-visible:outline-none"
                />
              </label>
              <label className="space-y-0.5">
                <span className="text-[11px] text-chrome-muted">{tl('skills.postureLabel', 'Required Posture')}</span>
                <select
                  value={draft.requiredPosture}
                  onChange={(e) =>
                    setDraft((p) => ({
                      ...p,
                      requiredPosture: e.target.value === 'pilot' ? 'pilot' : 'assist',
                    }))
                  }
                  className="w-full px-1.5 py-1 rounded-[6px] bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] text-[11px] text-chrome focus-visible:outline-none"
                >
                  <option value="assist">{tl('skills.postureAssist', 'Assist')}</option>
                  <option value="pilot">{tl('skills.posturePilot', 'Pilot')}</option>
                </select>
              </label>
              <label className="space-y-0.5">
                <span className="text-[11px] text-chrome-muted">{tl('skills.minTierLabel', 'Min Risk Tier')}</span>
                <select
                  value={draft.minTierOverride}
                  onChange={(e) =>
                    setDraft((p) => ({
                      ...p,
                      minTierOverride: e.target.value as SkillDraft['minTierOverride'],
                    }))
                  }
                  className="w-full px-1.5 py-1 rounded-[6px] bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] font-mono text-[11px] text-chrome focus-visible:outline-none"
                >
                  <option value="">{tl('skills.minTierDefault', 'Default')}</option>
                  <option value="0">T0</option>
                  <option value="1">T1</option>
                  <option value="2">T2</option>
                  <option value="3">T3</option>
                </select>
              </label>
            </div>

            <div className="space-y-1">
              <span className="text-[11px] text-chrome-muted">{tl('skills.toolsLabel', 'Allowed Tools')}</span>
              <div className="grid grid-cols-2 gap-1">
                {CANONICAL_SKILL_TOOLS.map((tool) => (
                  <Checkbox
                    key={tool}
                    checked={draft.allowedTools.includes(tool)}
                    onChange={(checked) => toggleTool(tool, checked)}
                    label={<span className="font-mono text-[11px] text-chrome">{tool}</span>}
                  />
                ))}
              </div>
            </div>

            <label className="block space-y-0.5">
              <span className="text-[11px] text-chrome-muted">{tl('skills.templateLabel', 'Prompt Template')}</span>
              <textarea
                rows={3}
                value={draft.promptTemplate}
                maxLength={4000}
                placeholder={tl('skills.templatePlaceholder', 'Use {{goal}} to inject the user goal…')}
                onChange={(e) => setDraft((p) => ({ ...p, promptTemplate: e.target.value }))}
                className="w-full resize-none px-2 py-1 rounded-[6px] bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] text-[11px] text-chrome placeholder:text-chrome-muted focus-visible:outline-none"
              />
            </label>

            {formError && (
              <p role="alert" className="text-[11px] text-[var(--aether-danger-fg)] font-medium">
                {formError}
              </p>
            )}

            <div className="flex items-center justify-end gap-1 pt-0.5">
              <button
                type="button"
                onClick={resetForm}
                className="px-2 py-0.5 rounded-[6px] bg-tonal-tile hover:bg-[var(--aether-tonal-surface-high)] text-chrome text-[11px] font-medium"
              >
                {tl('common.cancel', 'Cancel')}
              </button>
              <button
                type="submit"
                disabled={saving}
                className="inline-flex items-center gap-1 px-2 py-0.5 rounded-[6px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11px] font-semibold disabled:opacity-45"
              >
                {saving && <Loader2 aria-hidden="true" className="w-3 h-3 animate-spin" />}
                <span>{tl('skills.save', 'Save Skill')}</span>
              </button>
            </div>
          </form>
        )}

        {loading ? (
          <div className="py-3 flex items-center justify-center text-chrome-muted">
            <Loader2 aria-hidden="true" className="w-3.5 h-3.5 animate-spin" />
          </div>
        ) : skills.length === 0 ? (
          <p className="text-[11px] text-chrome-muted py-1">{tl('skills.empty', 'No skills available.')}</p>
        ) : (
          <div className="max-h-52 overflow-y-auto space-y-1.5">
            {skills.map((skill) => {
              const needsPilot = skill.requiredPosture === 'pilot' && activePosture === 'assist';
              const isRunning = runningSkillId === skill.id;
              return (
                <div
                  key={skill.id}
                  className="p-2 rounded-[8px] bg-[var(--aether-tonal-surface)] space-y-1.5"
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0 flex-1 space-y-0.5">
                      <div className="flex items-center gap-1 flex-wrap">
                        <span className="font-semibold text-chrome truncate">{skill.name}</span>
                        <span
                          className={`px-1.5 py-0.5 rounded-full text-[11px] font-medium leading-none ${
                            skill.builtIn
                              ? 'bg-tonal-tile text-chrome-muted border border-[var(--aether-border)]'
                              : 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                          }`}
                        >
                          {skill.builtIn
                            ? tl('skills.builtInBadge', 'Built-in')
                            : tl('skills.customBadge', 'Custom')}
                        </span>
                        <span
                          className={`px-1.5 py-0.5 rounded-full text-[11px] font-semibold leading-none ${
                            skill.requiredPosture === 'pilot'
                              ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                              : 'bg-tonal-tile text-chrome-secondary border border-[var(--aether-border)]'
                          }`}
                        >
                          {skill.requiredPosture === 'pilot'
                            ? tl('skills.posturePilot', 'Pilot')
                            : tl('skills.postureAssist', 'Assist')}
                        </span>
                        <span className="font-mono tabular-nums text-[11px] text-chrome-muted">
                          {skill.maxSteps} max
                        </span>
                      </div>
                      {skill.description && (
                        <p className="text-[11px] text-chrome-secondary leading-snug break-words">
                          {skill.description}
                        </p>
                      )}
                    </div>
                    <div className="flex items-center gap-0.5 shrink-0">
                      {!skill.builtIn && (
                        <>
                          <button
                            type="button"
                            aria-label={`${tl('skills.editSkill', 'Edit Skill')}: ${skill.name}`}
                            onClick={() => openEdit(skill)}
                            className="p-1 rounded hover:bg-[var(--aether-tonal-surface-high)] text-chrome-muted hover:text-chrome"
                          >
                            <Pencil aria-hidden="true" className="w-3 h-3" />
                          </button>
                          <button
                            type="button"
                            aria-label={`${tl('common.delete', 'Delete')}: ${skill.name}`}
                            onClick={() => setConfirmDeleteId(skill.id)}
                            className="p-1 rounded hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                          >
                            <Trash2 aria-hidden="true" className="w-3 h-3" />
                          </button>
                        </>
                      )}
                    </div>
                  </div>

                  <div className="flex items-center justify-between gap-2 flex-wrap">
                    <div className="flex flex-wrap gap-1 min-w-0">
                      {skill.allowedTools.map((tool) => (
                        <span
                          key={tool}
                          className="px-1.5 py-0.5 rounded-[6px] bg-tonal-tile border border-[var(--aether-border)] font-mono text-[11px] text-chrome-muted leading-none"
                        >
                          {tool}
                        </span>
                      ))}
                    </div>

                    {confirmDeleteId === skill.id ? (
                      <div className="flex items-center gap-1 shrink-0">
                        <span className="text-[11px] text-[var(--aether-danger-fg)] font-medium">
                          {tl('skills.deleteConfirm', 'Delete skill?')}
                        </span>
                        <button
                          type="button"
                          onClick={() => void handleDelete(skill.id)}
                          className="aether-btn-danger py-0.5 px-1.5 text-[11px]"
                        >
                          {tl('common.delete', 'Delete')}
                        </button>
                        <button
                          type="button"
                          onClick={() => setConfirmDeleteId(null)}
                          className="px-1.5 py-0.5 rounded-[6px] bg-tonal-tile text-chrome text-[11px]"
                        >
                          {tl('common.cancel', 'Cancel')}
                        </button>
                      </div>
                    ) : (
                      <button
                        type="button"
                        disabled={needsPilot || Boolean(runningSkillId)}
                        onClick={() => void handleRun(skill)}
                        className="inline-flex items-center gap-1 px-2 py-0.5 rounded-[8px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11px] font-semibold hover:opacity-95 transition-opacity shrink-0 disabled:opacity-45"
                      >
                        {isRunning ? (
                          <Loader2 aria-hidden="true" className="w-3 h-3 animate-spin" />
                        ) : (
                          <Play aria-hidden="true" className="w-3 h-3 fill-current" />
                        )}
                        <span>
                          {needsPilot
                            ? tl('skills.requiresPilot', 'Requires Pilot')
                            : isRunning
                              ? tl('skills.running', 'Running…')
                              : tl('skills.run', 'Run')}
                        </span>
                      </button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>
    );
  }
);
AiSkillsDrawer.displayName = 'AiSkillsDrawer';
