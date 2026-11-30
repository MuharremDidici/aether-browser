import React, { useCallback, useEffect, useState } from 'react';
import {
  Copy,
  Eye,
  EyeOff,
  KeyRound,
  Lock,
  Plus,
  RefreshCw,
  Search,
  ShieldCheck,
  Trash2,
  Unlock,
} from 'lucide-react';
import type { VaultEntrySummary, VaultStatus } from '@shared/security-types';
import { useBrowser } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';

export const VaultPage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const { api, showToast } = useBrowser();
  const { t } = useI18n();
  const [status, setStatus] = useState<VaultStatus | null>(null);
  const [masterPassword, setMasterPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [error, setError] = useState('');
  const [entries, setEntries] = useState<VaultEntrySummary[]>([]);
  const [search, setSearch] = useState('');
  const [revealed, setRevealed] = useState<Record<string, string>>({});

  // Add / Edit state
  const [showForm, setShowForm] = useState(false);
  const [editId, setEditId] = useState<string | undefined>(undefined);
  const [title, setTitle] = useState('');
  const [origin, setOrigin] = useState('');
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [notes, setNotes] = useState('');

  // Generator state
  const [genLength, setGenLength] = useState(20);
  const [genSymbols, setGenSymbols] = useState(true);
  const [genNumbers, setGenNumbers] = useState(true);

  const loadVault = useCallback(async () => {
    try {
      const st = await api.vault.getStatus();
      setStatus(st);
      if (st.unlocked) {
        const list = await api.vault.list();
        setEntries(list);
      } else {
        setEntries([]);
        setRevealed({});
      }
    } catch {
      // ignore
    }
  }, [api]);

  useEffect(() => {
    loadVault();
  }, [loadVault]);

  const handleSetup = async (e: React.FormEvent) => {
    e.preventDefault();
    setError('');
    if (masterPassword.length < 8) {
      setError('Master password must be at least 8 characters');
      return;
    }
    if (masterPassword !== confirmPassword) {
      setError('Passwords do not match');
      return;
    }
    const ok = await api.vault.setup(masterPassword);
    if (ok) {
      setMasterPassword('');
      setConfirmPassword('');
      await loadVault();
      showToast('AES-256-GCM Vault initialized');
    } else {
      setError('Failed to initialize vault');
    }
  };

  const handleUnlock = async (e: React.FormEvent) => {
    e.preventDefault();
    setError('');
    const ok = await api.vault.unlock(masterPassword);
    if (ok) {
      setMasterPassword('');
      await loadVault();
    } else {
      setError('Incorrect master password');
    }
  };

  const handleGenerate = async () => {
    const pwd = await api.vault.generatePassword(genLength, {
      symbols: genSymbols,
      numbers: genNumbers,
      uppercase: true,
    });
    setPassword(pwd);
  };

  const handleSaveEntry = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!title.trim() || !username.trim() || !password) return;
    await api.vault.save({
      id: editId,
      title: title.trim(),
      origin: origin.trim() || 'https://example.com',
      username: username.trim(),
      password,
      notes: notes.trim() || undefined,
    });
    setShowForm(false);
    setEditId(undefined);
    setTitle('');
    setOrigin('');
    setUsername('');
    setPassword('');
    setNotes('');
    await loadVault();
    showToast('Credential encrypted & saved');
  };

  const copySecret = async (text: string, label: string) => {
    try {
      await navigator.clipboard.writeText(text);
      showToast(`${label} copied (auto-clears in 30s)`);
      window.setTimeout(() => {
        navigator.clipboard.writeText('').catch(() => {});
      }, 30_000);
    } catch {
      showToast('Clipboard write blocked');
    }
  };

  const toggleReveal = async (id: string) => {
    if (revealed[id]) {
      setRevealed((prev) => {
        const next = { ...prev };
        delete next[id];
        return next;
      });
      return;
    }
    const full = await api.vault.get(id);
    if (full) {
      setRevealed((prev) => ({ ...prev, [id]: full.password }));
    }
  };

  const filtered = entries.filter((e) => {
    const q = search.trim().toLowerCase();
    if (!q) return true;
    return (
      e.title.toLowerCase().includes(q) ||
      e.origin.toLowerCase().includes(q) ||
      e.username.toLowerCase().includes(q)
    );
  });

  if (!status) {
    return (
      <div className="h-full flex items-center justify-center bg-chrome-bg text-chrome-muted">
        Loading Password Vault...
      </div>
    );
  }

  // Setup or Unlock screen
  if (!status.initialized || !status.unlocked) {
    return (
      <div className="h-full flex items-center justify-center bg-chrome-bg text-chrome p-6">
        <div className="w-full max-w-sm rounded-2xl bg-chrome-surface border border-chrome p-6 space-y-4 shadow-xl">
          <div className="flex flex-col items-center text-center space-y-2">
            <div className="w-12 h-12 rounded-2xl bg-accent-soft flex items-center justify-center">
              <KeyRound className="w-6 h-6 text-accent" />
            </div>
            <h1 className="text-lg font-bold">
              {status.initialized ? t('vault.unlockTitle') : t('vault.createTitle')}
            </h1>
            <p className="text-[12px] text-chrome-muted">{t('vault.desc')}</p>
          </div>

          <form onSubmit={status.initialized ? handleUnlock : handleSetup} className="space-y-3">
            <input
              type="password"
              autoFocus
              required
              value={masterPassword}
              onChange={(e) => setMasterPassword(e.target.value)}
              placeholder={t('vault.masterPlaceholder')}
              className="w-full px-3 py-2 rounded-xl bg-chrome-bg border border-chrome text-[13px] outline-none focus:border-accent"
            />
            {!status.initialized && (
              <input
                type="password"
                required
                value={confirmPassword}
                onChange={(e) => setConfirmPassword(e.target.value)}
                placeholder={t('vault.confirmPlaceholder')}
                className="w-full px-3 py-2 rounded-xl bg-chrome-bg border border-chrome text-[13px] outline-none focus:border-accent"
              />
            )}
            {error && <div className="text-[12px] text-rose-400">{error}</div>}
            <button
              type="submit"
              className="w-full flex items-center justify-center gap-2 py-2.5 rounded-xl bg-accent text-white text-[13px] font-semibold hover:opacity-90"
            >
              <Unlock className="w-4 h-4" />
              {status.initialized ? t('vault.unlockBtn') : t('vault.initBtn')}
            </button>
          </form>
        </div>
      </div>
    );
  }

  return (
    <div className={`h-full flex flex-col bg-chrome-bg text-chrome ${compact ? 'p-3' : 'p-8'}`}>
      <div className={`${compact ? 'w-full' : 'max-w-4xl mx-auto w-full'} flex flex-col h-full gap-4`}>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h1 className="text-lg font-bold flex items-center gap-2">
              <ShieldCheck className="w-5 h-5 text-emerald-400" />
              {t('vault.title')}
            </h1>
            <div className="text-[11px] text-chrome-muted">
              AES-256-GCM • {entries.length} credential(s) • Auto-lock {status.autoLockMinutes}m
            </div>
          </div>

          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={() => {
                setEditId(undefined);
                setTitle('');
                setOrigin('');
                setUsername('');
                setPassword('');
                setNotes('');
                setShowForm(true);
              }}
              className="flex items-center gap-1 px-3 py-1.5 rounded-lg bg-accent text-white text-[12px] font-medium"
            >
              <Plus className="w-3.5 h-3.5" /> Add
            </button>
            <button
              type="button"
              onClick={async () => {
                await api.vault.lock();
                await loadVault();
                showToast('Vault locked & keys wiped from memory');
              }}
              className="flex items-center gap-1 px-3 py-1.5 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[12px]"
            >
              <Lock className="w-3.5 h-3.5" /> Lock
            </button>
          </div>
        </div>

        {/* Search */}
        <div className="flex items-center gap-2 h-9 px-3 rounded-xl bg-chrome-surface border border-chrome">
          <Search className="w-4 h-4 text-chrome-muted" />
          <input
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="Search saved logins..."
            className="flex-1 bg-transparent text-[13px] outline-none placeholder:text-chrome-muted"
          />
        </div>

        {/* Add/Edit Form with Built-in Strong Password Generator */}
        {showForm && (
          <form
            onSubmit={handleSaveEntry}
            className="p-4 rounded-2xl bg-chrome-surface border border-accent space-y-3"
          >
            <div className="text-[13px] font-semibold">
              {editId ? 'Edit Credential' : 'New Credential'}
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
              <input
                required
                value={title}
                onChange={(e) => setTitle(e.target.value)}
                placeholder="Site Title (e.g. GitHub)"
                className="px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
              />
              <input
                value={origin}
                onChange={(e) => setOrigin(e.target.value)}
                placeholder="Origin (e.g. https://github.com)"
                className="px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
              />
              <input
                required
                value={username}
                onChange={(e) => setUsername(e.target.value)}
                placeholder="Username or Email"
                className="px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
              />
              <div className="flex gap-1.5">
                <input
                  required
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  placeholder="Password"
                  className="flex-1 px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
                />
                <button
                  type="button"
                  onClick={handleGenerate}
                  title="Generate strong password"
                  className="flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-emerald-500/15 text-emerald-400 hover:bg-emerald-500/25 text-[11px] font-medium shrink-0"
                >
                  <RefreshCw className="w-3.5 h-3.5" /> Gen
                </button>
              </div>
            </div>

            {/* Generator options */}
            <div className="flex flex-wrap items-center gap-4 text-[11px] text-chrome-muted">
              <label className="flex items-center gap-1.5">
                Length: {genLength}
                <input
                  type="range"
                  min={12}
                  max={36}
                  value={genLength}
                  onChange={(e) => setGenLength(Number(e.target.value))}
                />
              </label>
              <label className="flex items-center gap-1 cursor-pointer">
                <input
                  type="checkbox"
                  checked={genNumbers}
                  onChange={(e) => setGenNumbers(e.target.checked)}
                />
                Numbers
              </label>
              <label className="flex items-center gap-1 cursor-pointer">
                <input
                  type="checkbox"
                  checked={genSymbols}
                  onChange={(e) => setGenSymbols(e.target.checked)}
                />
                Symbols
              </label>
            </div>

            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setShowForm(false)}
                className="px-3 py-1.5 rounded-lg bg-chrome-elevated text-[12px]"
              >
                Cancel
              </button>
              <button
                type="submit"
                className="px-3.5 py-1.5 rounded-lg bg-accent text-white text-[12px] font-semibold"
              >
                Save Encrypted
              </button>
            </div>
          </form>
        )}

        {/* Credentials List */}
        <div className="flex-1 overflow-y-auto space-y-2">
          {filtered.length === 0 ? (
            <div className="text-center py-12 text-chrome-muted text-[13px]">
              No saved credentials yet.
            </div>
          ) : (
            filtered.map((entry) => (
              <div
                key={entry.id}
                className="p-3.5 rounded-xl bg-chrome-surface border border-chrome flex items-center justify-between gap-3"
              >
                <div className="min-w-0 flex-1">
                  <div className="text-[13px] font-semibold truncate">{entry.title}</div>
                  <div className="text-[11px] text-chrome-muted truncate">
                    {entry.username} • {entry.origin}
                  </div>
                  {revealed[entry.id] && (
                    <div className="mt-1 font-mono text-[12px] text-emerald-400 select-text">
                      {revealed[entry.id]}
                    </div>
                  )}
                </div>

                <div className="flex items-center gap-1 shrink-0">
                  <button
                    type="button"
                    title="Copy username"
                    onClick={() => copySecret(entry.username, 'Username')}
                    className="px-2 py-1 rounded-lg bg-chrome-bg border border-chrome hover:bg-chrome-hover text-[11px]"
                  >
                    User
                  </button>
                  <button
                    type="button"
                    title="Copy password"
                    onClick={async () => {
                      const full = await api.vault.get(entry.id);
                      if (full) await copySecret(full.password, 'Password');
                    }}
                    className="flex items-center gap-1 px-2 py-1 rounded-lg bg-accent-soft text-accent hover:opacity-90 text-[11px] font-medium"
                  >
                    <Copy className="w-3 h-3" /> Pass
                  </button>
                  <button
                    type="button"
                    title={revealed[entry.id] ? 'Hide' : 'Reveal'}
                    onClick={() => toggleReveal(entry.id)}
                    className="p-1.5 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                  >
                    {revealed[entry.id] ? (
                      <EyeOff className="w-3.5 h-3.5" />
                    ) : (
                      <Eye className="w-3.5 h-3.5" />
                    )}
                  </button>
                  <button
                    type="button"
                    title="Delete credential"
                    onClick={async () => {
                      await api.vault.delete(entry.id);
                      await loadVault();
                    }}
                    className="p-1.5 rounded-lg hover:bg-rose-500/20 text-chrome-muted hover:text-rose-400"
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
