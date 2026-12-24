use aether_core::models::{now_millis, VaultBreachEntry, VaultBreachReport, APP_VERSION};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

pub(super) const MAX_HIBP_CONCURRENCY: usize = 4;

/// Parses HIBP `range/{prefix}` response body (`SUFFIX:COUNT` lines), ignoring `Add-Padding` zero counts.
pub(crate) fn parse_hibp_range_suffixes(body: &str) -> std::collections::HashMap<String, u64> {
    let mut map = std::collections::HashMap::new();
    for line in body.lines() {
        let trimmed = line.trim();
        let Some((suffix, count_str)) = trimmed.split_once(':') else {
            continue;
        };
        let Ok(count) = count_str.trim().parse::<u64>() else {
            continue;
        };
        if count == 0 {
            continue;
        }
        let norm_suffix = suffix.trim().to_ascii_uppercase();
        if norm_suffix.len() == 35 {
            map.insert(norm_suffix, count);
        }
    }
    map
}

/// Executes k-anonymity HIBP breach check over `(entry_id, title, sha1_upper_hex)` tuples using `fetcher`,
/// deduplicating 5-char prefixes and zeroizing all temporary hash/prefix/suffix strings.
#[cfg(test)]
pub(crate) fn run_hibp_breach_check_with_fetcher<F>(
    mut hashes: Vec<(String, String, String)>,
    mut fetcher: F,
) -> VaultBreachReport
where
    F: FnMut(&str) -> Result<String, String>,
{
    let checked_count = hashes.len();
    if checked_count == 0 {
        return VaultBreachReport {
            checked_count: 0,
            breached_entries: Vec::new(),
            checked_at: now_millis(),
            error: None,
        };
    }

    let mut prefix_groups: BTreeMap<String, Vec<(String, String, String)>> = BTreeMap::new();
    for (id, title, mut hex) in hashes.drain(..) {
        if hex.len() == 40 {
            let prefix = hex[..5].to_string();
            let suffix = hex[5..].to_string();
            prefix_groups
                .entry(prefix)
                .or_default()
                .push((id, title, suffix));
        }
        aether_vault::zeroize_string(&mut hex);
    }

    let mut breached_entries = Vec::new();
    let mut first_error: Option<String> = None;

    for (mut prefix, mut items) in prefix_groups {
        match fetcher(&prefix) {
            Ok(body) => {
                let suffix_counts = parse_hibp_range_suffixes(&body);
                for (id, title, mut suffix) in items.drain(..) {
                    if let Some(&count) = suffix_counts.get(&suffix) {
                        breached_entries.push(VaultBreachEntry { id, title, count });
                    }
                    aether_vault::zeroize_string(&mut suffix);
                }
            }
            Err(err) => {
                if first_error.is_none() {
                    first_error = Some(err);
                }
                for (_, _, mut suffix) in items.drain(..) {
                    aether_vault::zeroize_string(&mut suffix);
                }
            }
        }
        aether_vault::zeroize_string(&mut prefix);
    }

    VaultBreachReport {
        checked_count,
        breached_entries,
        checked_at: now_millis(),
        error: first_error,
    }
}

/// Bounded-concurrency HIBP k-anonymity check deduplicating prefixes across at most
/// `MAX_HIBP_CONCURRENCY` worker threads and zeroizing all intermediate secrets.
pub(crate) fn run_hibp_breach_check_bounded<F>(
    mut hashes: Vec<(String, String, String)>,
    max_concurrency: usize,
    fetcher: F,
) -> VaultBreachReport
where
    F: Fn(&str) -> Result<String, String> + Send + Sync,
{
    let checked_count = hashes.len();
    if checked_count == 0 {
        return VaultBreachReport {
            checked_count: 0,
            breached_entries: Vec::new(),
            checked_at: now_millis(),
            error: None,
        };
    }

    let mut prefix_groups: BTreeMap<String, Vec<(String, String, String)>> = BTreeMap::new();
    for (id, title, mut hex) in hashes.drain(..) {
        if hex.len() == 40 {
            let prefix = hex[..5].to_string();
            let suffix = hex[5..].to_string();
            prefix_groups
                .entry(prefix)
                .or_default()
                .push((id, title, suffix));
        }
        aether_vault::zeroize_string(&mut hex);
    }

    let unique_prefixes: Vec<String> = prefix_groups.keys().cloned().collect();
    let worker_count = max_concurrency
        .clamp(1, MAX_HIBP_CONCURRENCY)
        .min(unique_prefixes.len().max(1));
    let queue = Arc::new(Mutex::new(VecDeque::from(unique_prefixes)));
    let results = Arc::new(Mutex::new(BTreeMap::<String, Result<String, String>>::new()));

    std::thread::scope(|scope| {
        for _ in 0..worker_count {
            let queue_ref = Arc::clone(&queue);
            let results_ref = Arc::clone(&results);
            let fetcher_ref = &fetcher;
            scope.spawn(move || loop {
                let next_prefix = queue_ref.lock().ok().and_then(|mut q| q.pop_front());
                let Some(mut prefix) = next_prefix else {
                    break;
                };
                let res = fetcher_ref(&prefix);
                if let Ok(mut map) = results_ref.lock() {
                    map.insert(prefix.clone(), res);
                }
                aether_vault::zeroize_string(&mut prefix);
            });
        }
    });

    let mut fetched_map = results
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default();

    let mut breached_entries = Vec::new();
    let mut first_error: Option<String> = None;

    for (mut prefix, mut items) in prefix_groups {
        match fetched_map.remove(&prefix) {
            Some(Ok(body)) => {
                let suffix_counts = parse_hibp_range_suffixes(&body);
                for (id, title, mut suffix) in items.drain(..) {
                    if let Some(&count) = suffix_counts.get(&suffix) {
                        breached_entries.push(VaultBreachEntry { id, title, count });
                    }
                    aether_vault::zeroize_string(&mut suffix);
                }
            }
            Some(Err(err)) => {
                if first_error.is_none() {
                    first_error = Some(err);
                }
                for (_, _, mut suffix) in items.drain(..) {
                    aether_vault::zeroize_string(&mut suffix);
                }
            }
            None => {
                for (_, _, mut suffix) in items.drain(..) {
                    aether_vault::zeroize_string(&mut suffix);
                }
            }
        }
        aether_vault::zeroize_string(&mut prefix);
    }

    VaultBreachReport {
        checked_count,
        breached_entries,
        checked_at: now_millis(),
        error: first_error,
    }
}

const MAX_HIBP_RESPONSE_BYTES: u64 = 1024 * 1024;

pub(super) fn read_hibp_body_bounded(
    reader: impl std::io::Read,
    max_bytes: u64,
) -> Result<String, String> {
    use std::io::Read as _;
    let mut buf = Vec::new();
    reader
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed to read HIBP response: {e}"))?;
    if buf.len() as u64 > max_bytes {
        return Err("HIBP response exceeded 1 MiB limit".to_string());
    }
    String::from_utf8(buf).map_err(|e| format!("Invalid UTF-8 in HIBP response: {e}"))
}

pub(super) fn fetch_hibp_range(agent: &ureq::Agent, prefix: &str) -> Result<String, String> {
    let url = format!("https://api.pwnedpasswords.com/range/{prefix}");
    let resp = agent
        .get(&url)
        .set("Add-Padding", "true")
        .set("User-Agent", &format!("AetherBrowser/{APP_VERSION}"))
        .call()
        .map_err(|e| format!("HIBP request failed: {e}"))?;
    read_hibp_body_bounded(resp.into_reader(), MAX_HIBP_RESPONSE_BYTES)
}
