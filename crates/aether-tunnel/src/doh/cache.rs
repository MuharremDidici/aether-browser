use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::RwLock;
use std::time::{Duration, Instant};

use super::wire::validate_ech_config_list;

const MAX_DNS_CACHE_ENTRIES: usize = 2048;
pub const MAX_ECH_CACHE_ENTRIES: usize = 2048;
pub const MAX_CNAME_CACHE_ENTRIES: usize = 2048;
pub(super) const MIN_CACHE_TTL_SECS: u32 = 30;
const MAX_CACHE_TTL_SECS: u32 = 3600;

#[derive(Debug, Clone)]
struct CacheEntry {
    ips: Vec<IpAddr>,
    expires_at: Instant,
}

#[derive(Debug, Default)]
pub struct DnsCache {
    entries: RwLock<HashMap<String, CacheEntry>>,
}

impl DnsCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.read().map(|g| g.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, host: &str) -> Option<Vec<IpAddr>> {
        self.get_at(host, Instant::now())
    }

    pub fn get_at(&self, host: &str, now: Instant) -> Option<Vec<IpAddr>> {
        let key = normalize_dns_key(host);
        let guard = self.entries.read().ok()?;
        let entry = guard.get(&key)?;
        if entry.expires_at > now {
            Some(entry.ips.clone())
        } else {
            None
        }
    }

    pub fn insert(&self, host: &str, ips: Vec<IpAddr>, ttl_secs: u32) {
        self.insert_at(host, ips, ttl_secs, Instant::now());
    }

    pub fn insert_at(&self, host: &str, ips: Vec<IpAddr>, ttl_secs: u32, now: Instant) {
        if ips.is_empty() || ttl_secs == 0 {
            return;
        }
        let clamped_ttl = ttl_secs.clamp(MIN_CACHE_TTL_SECS, MAX_CACHE_TTL_SECS);
        let key = normalize_dns_key(host);
        if let Ok(mut guard) = self.entries.write() {
            if guard.len() >= MAX_DNS_CACHE_ENTRIES && !guard.contains_key(&key) {
                guard.retain(|_, v| v.expires_at > now);
                if guard.len() >= MAX_DNS_CACHE_ENTRIES {
                    let evict_n = (guard.len() / 10).max(1);
                    let mut oldest: Vec<(Instant, String)> = guard
                        .iter()
                        .map(|(k, v)| (v.expires_at, k.clone()))
                        .collect();
                    oldest.sort_by_key(|(exp, _)| *exp);
                    for (_, old_key) in oldest.into_iter().take(evict_n) {
                        guard.remove(&old_key);
                    }
                }
            }
            guard.insert(
                key,
                CacheEntry {
                    ips,
                    expires_at: now + Duration::from_secs(clamped_ttl as u64),
                },
            );
        }
    }

    /// Inserts with an exact TTL duration (without clamping) for deterministic testing.
    #[cfg(test)]
    pub fn insert_exact_at(&self, host: &str, ips: Vec<IpAddr>, ttl: Duration, now: Instant) {
        let key = normalize_dns_key(host);
        if let Ok(mut guard) = self.entries.write() {
            guard.insert(
                key,
                CacheEntry {
                    ips,
                    expires_at: now + ttl,
                },
            );
        }
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.entries.write() {
            guard.clear();
        }
    }
}

pub(super) fn normalize_dns_key(host: &str) -> String {
    host.trim().trim_end_matches('.').to_ascii_lowercase()
}

fn evict_oldest_if_full<V>(
    map: &mut HashMap<String, V>,
    max_entries: usize,
    incoming_key: &str,
    now: Instant,
    expires_at: impl Fn(&V) -> Instant,
) {
    if map.len() >= max_entries && !map.contains_key(incoming_key) {
        map.retain(|_, v| expires_at(v) > now);
        if map.len() >= max_entries {
            let evict_n = (map.len() / 10).max(1);
            let mut oldest: Vec<(Instant, String)> = map
                .iter()
                .map(|(k, v)| (expires_at(v), k.clone()))
                .collect();
            oldest.sort_by_key(|(exp, _)| *exp);
            for (_, old_key) in oldest.into_iter().take(evict_n) {
                map.remove(&old_key);
            }
        }
    }
}

/// Cached ECH (`ECHConfigList`) and associated HTTPS/SVCB binding metadata for an origin host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EchConfigEntry {
    pub ech_config_list: Vec<u8>,
    pub target_name: String,
    pub alpn: Vec<String>,
    pub port: Option<u16>,
}

#[derive(Debug, Clone)]
struct EchCacheRecord {
    entry: EchConfigEntry,
    expires_at: Instant,
}

/// Bounded TTL cache of TLS Encrypted Client Hello (`ECHConfigList`) configurations
/// extracted from DNS `HTTPS`/`SVCB` (`Type 65`/`64`) records (`MAX_ECH_CACHE_ENTRIES = 2048`).
#[derive(Debug, Default)]
pub struct EchConfigCache {
    entries: RwLock<HashMap<String, EchCacheRecord>>,
}

impl EchConfigCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.read().map(|g| g.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, host: &str) -> Option<EchConfigEntry> {
        self.get_at(host, Instant::now())
    }

    pub fn get_at(&self, host: &str, now: Instant) -> Option<EchConfigEntry> {
        let key = normalize_dns_key(host);
        let guard = self.entries.read().ok()?;
        let rec = guard.get(&key)?;
        if rec.expires_at > now {
            Some(rec.entry.clone())
        } else {
            None
        }
    }

    pub fn insert(&self, host: &str, entry: EchConfigEntry, ttl_secs: u32) {
        self.insert_at(host, entry, ttl_secs, Instant::now());
    }

    pub fn insert_at(&self, host: &str, entry: EchConfigEntry, ttl_secs: u32, now: Instant) {
        if entry.ech_config_list.is_empty() || ttl_secs == 0 {
            return;
        }
        if validate_ech_config_list(&entry.ech_config_list).is_err() {
            return;
        }
        let clamped_ttl = ttl_secs.clamp(MIN_CACHE_TTL_SECS, MAX_CACHE_TTL_SECS);
        let key = normalize_dns_key(host);
        if key.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.entries.write() {
            evict_oldest_if_full(&mut guard, MAX_ECH_CACHE_ENTRIES, &key, now, |r| {
                r.expires_at
            });
            guard.insert(
                key,
                EchCacheRecord {
                    entry,
                    expires_at: now + Duration::from_secs(clamped_ttl as u64),
                },
            );
        }
    }

    #[cfg(test)]
    pub fn insert_exact_at(&self, host: &str, entry: EchConfigEntry, ttl: Duration, now: Instant) {
        let key = normalize_dns_key(host);
        if let Ok(mut guard) = self.entries.write() {
            evict_oldest_if_full(&mut guard, MAX_ECH_CACHE_ENTRIES, &key, now, |r| {
                r.expires_at
            });
            guard.insert(
                key,
                EchCacheRecord {
                    entry,
                    expires_at: now + ttl,
                },
            );
        }
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.entries.write() {
            guard.clear();
        }
    }
}

#[derive(Debug, Clone)]
struct CnameCacheRecord {
    chain: Vec<String>,
    expires_at: Instant,
}

/// Bounded TTL cache of resolved DNS CNAME chains (`host -> [cname1, ..., canonical_target]`)
/// consumed by `aether-shield` CNAME uncloaking without blocking the request hot path.
#[derive(Debug, Default)]
pub struct CnameChainCache {
    entries: RwLock<HashMap<String, CnameCacheRecord>>,
}

impl CnameChainCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.read().map(|g| g.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn record_chain(&self, host: &str, chain: Vec<String>, ttl_secs: u32) {
        self.record_chain_at(host, chain, ttl_secs, Instant::now());
    }

    pub fn record_chain_at(&self, host: &str, chain: Vec<String>, ttl_secs: u32, now: Instant) {
        let key = normalize_dns_key(host);
        if key.is_empty() || ttl_secs == 0 {
            return;
        }
        let mut clean_chain = Vec::with_capacity(chain.len());
        let mut seen = HashSet::new();
        seen.insert(key.clone());
        for hop in chain {
            let norm = normalize_dns_key(&hop);
            if !norm.is_empty() && seen.insert(norm.clone()) {
                clean_chain.push(norm);
            }
        }
        if clean_chain.is_empty() {
            return;
        }
        let clamped_ttl = ttl_secs.clamp(MIN_CACHE_TTL_SECS, MAX_CACHE_TTL_SECS);
        if let Ok(mut guard) = self.entries.write() {
            evict_oldest_if_full(&mut guard, MAX_CNAME_CACHE_ENTRIES, &key, now, |r| {
                r.expires_at
            });
            guard.insert(
                key,
                CnameCacheRecord {
                    chain: clean_chain,
                    expires_at: now + Duration::from_secs(clamped_ttl as u64),
                },
            );
        }
    }

    pub fn lookup_chain(&self, host: &str) -> Option<Vec<String>> {
        self.lookup_chain_at(host, Instant::now())
    }

    pub fn lookup_chain_at(&self, host: &str, now: Instant) -> Option<Vec<String>> {
        let key = normalize_dns_key(host);
        let guard = self.entries.read().ok()?;
        let rec = guard.get(&key)?;
        if rec.expires_at > now {
            Some(rec.chain.clone())
        } else {
            None
        }
    }

    #[cfg(test)]
    pub fn insert_exact_at(&self, host: &str, chain: Vec<String>, ttl: Duration, now: Instant) {
        let key = normalize_dns_key(host);
        if let Ok(mut guard) = self.entries.write() {
            evict_oldest_if_full(&mut guard, MAX_CNAME_CACHE_ENTRIES, &key, now, |r| {
                r.expires_at
            });
            guard.insert(
                key,
                CnameCacheRecord {
                    chain,
                    expires_at: now + ttl,
                },
            );
        }
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.entries.write() {
            guard.clear();
        }
    }
}
