//! RFC 6238 TOTP generation, OS CSPRNG password generator, and vault password health analyzer.

use std::collections::HashMap;

use hmac::{Hmac, Mac};
use rand::rngs::OsRng;
use rand::RngCore;
use sha2::Sha512;
use zeroize::{Zeroize, Zeroizing};

type HmacSha512 = Hmac<Sha512>;

use crate::crypto::{hmac_sha256, sha1};

use aether_core::models::{TotpCode, VaultEntry, VaultHealthIssue, VaultHealthReport};

pub(crate) const OLD_PASSWORD_DAYS_MS: u64 = 180 * 24 * 60 * 60 * 1000;

const COMMON_WEAK_PASSWORDS: &[&str] = &[
    "password",
    "password1",
    "password123",
    "123456",
    "12345678",
    "123456789",
    "1234567890",
    "qwerty",
    "qwerty123",
    "abc123",
    "letmein",
    "welcome",
    "admin",
    "admin123",
    "iloveyou",
    "monkey",
    "dragon",
    "football",
    "master",
    "aether",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TotpAlgorithm {
    Sha1,
    Sha256,
    Sha512,
}

struct ParsedTotpParams {
    secret: String,
    algorithm: TotpAlgorithm,
    digits: u32,
    period: u64,
}

fn parse_totp_input(secret_or_uri: &str) -> Result<ParsedTotpParams, String> {
    let trimmed = secret_or_uri.trim();
    if trimmed.is_empty() {
        return Err("Empty TOTP secret".to_string());
    }
    if trimmed
        .get(..10)
        .map(|p| p.eq_ignore_ascii_case("otpauth://"))
        .unwrap_or(false)
    {
        let parsed = url::Url::parse(trimmed).map_err(|e| format!("Invalid otpauth URI: {e}"))?;
        let kind = parsed.host_str().unwrap_or("");
        if !kind.eq_ignore_ascii_case("totp") {
            return Err("Only otpauth://totp/ URIs are supported".to_string());
        }
        let mut secret: Option<String> = None;
        let mut algorithm = TotpAlgorithm::Sha1;
        let mut digits = 6u32;
        let mut period = 30u64;

        for (k, v) in parsed.query_pairs() {
            match k.to_ascii_lowercase().as_str() {
                "secret" => {
                    let s = v.trim();
                    if !s.is_empty() {
                        secret = Some(s.to_string());
                    }
                }
                "algorithm" => {
                    algorithm = match v.trim().to_ascii_uppercase().as_str() {
                        "SHA1" | "SHA-1" => TotpAlgorithm::Sha1,
                        "SHA256" | "SHA-256" => TotpAlgorithm::Sha256,
                        "SHA512" | "SHA-512" => TotpAlgorithm::Sha512,
                        other => {
                            return Err(format!("Unsupported TOTP algorithm: {other}"));
                        }
                    };
                }
                "digits" => {
                    let d = v
                        .trim()
                        .parse::<u32>()
                        .map_err(|_| "Invalid TOTP digits parameter".to_string())?;
                    if !(6..=8).contains(&d) {
                        return Err(format!(
                            "Unsupported TOTP digits: {d} (expected 6, 7, or 8)"
                        ));
                    }
                    digits = d;
                }
                "period" => {
                    let p = v
                        .trim()
                        .parse::<u64>()
                        .map_err(|_| "Invalid TOTP period parameter".to_string())?;
                    if p == 0 {
                        return Err("TOTP period must be > 0".to_string());
                    }
                    period = p;
                }
                _ => {}
            }
        }

        let secret = secret.ok_or_else(|| "otpauth URI is missing 'secret'".to_string())?;
        return Ok(ParsedTotpParams {
            secret,
            algorithm,
            digits,
            period,
        });
    }

    Ok(ParsedTotpParams {
        secret: trimmed.to_string(),
        algorithm: TotpAlgorithm::Sha1,
        digits: 6,
        period: 30,
    })
}

fn dynamic_truncate(mac: &[u8]) -> u32 {
    let offset = (mac[mac.len() - 1] & 0x0f) as usize;
    ((u32::from(mac[offset] & 0x7f)) << 24)
        | ((u32::from(mac[offset + 1])) << 16)
        | ((u32::from(mac[offset + 2])) << 8)
        | u32::from(mac[offset + 3])
}

/// Generates an RFC 6238 TOTP code from either a raw Base32 secret or a full `otpauth://totp/...`
/// URI (supporting `SHA1`/`SHA256`/`SHA512`, `6`/`8` digits, and custom `period`).
pub(crate) fn generate_totp(secret_or_uri: &str, now_secs: u64) -> Result<TotpCode, String> {
    let mut params = parse_totp_input(secret_or_uri)?;
    let key_res = decode_base32(&params.secret);
    params.secret.zeroize();
    let mut key = key_res?;
    if key.is_empty() {
        return Err("Empty TOTP secret".to_string());
    }

    let counter = now_secs / params.period;
    let counter_bytes = counter.to_be_bytes();
    let mut binary = match params.algorithm {
        TotpAlgorithm::Sha1 => {
            let mut mac = hmac_sha1(&key, &counter_bytes);
            let val = dynamic_truncate(&mac);
            mac.zeroize();
            val
        }
        TotpAlgorithm::Sha256 => {
            let mut mac = hmac_sha256(&key, &counter_bytes);
            let val = dynamic_truncate(&mac);
            mac.zeroize();
            val
        }
        TotpAlgorithm::Sha512 => {
            let mut mac = hmac_sha512(&key, &counter_bytes);
            let val = dynamic_truncate(&mac);
            mac.zeroize();
            val
        }
    };
    key.zeroize();

    let modulus = 10u32.pow(params.digits);
    let mut otp_val = binary % modulus;
    binary.zeroize();
    let code = format!("{:0width$}", otp_val, width = params.digits as usize);
    otp_val.zeroize();
    let remaining_secs = params.period - (now_secs % params.period);
    Ok(TotpCode {
        code,
        remaining_secs,
        period: params.period,
    })
}

/// Generates a cryptographically strong password using `OsRng` with rejection sampling
/// and Fisher-Yates shuffling, optionally excluding visually ambiguous characters (`0`, `O`, `1`, `l`, `I`).
pub(crate) fn generate_password_with_options(
    length: usize,
    upper: bool,
    lower: bool,
    digits: bool,
    symbols: bool,
    exclude_ambiguous: bool,
) -> String {
    let clamped_len = length.clamp(8, 128);

    const LOWER_ALL: &[u8] = b"abcdefghijklmnopqrstuvwxyz";
    const UPPER_ALL: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    const DIGITS_ALL: &[u8] = b"0123456789";

    const LOWER_UNAMBIGUOUS: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
    const UPPER_UNAMBIGUOUS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
    const DIGITS_UNAMBIGUOUS: &[u8] = b"23456789";
    const SYMBOLS: &[u8] = b"!@#$%^&*()-_=+[]{};:,.?";

    let lower_pool = if exclude_ambiguous {
        LOWER_UNAMBIGUOUS
    } else {
        LOWER_ALL
    };
    let upper_pool = if exclude_ambiguous {
        UPPER_UNAMBIGUOUS
    } else {
        UPPER_ALL
    };
    let digit_pool = if exclude_ambiguous {
        DIGITS_UNAMBIGUOUS
    } else {
        DIGITS_ALL
    };

    let mut pools: Vec<&[u8]> = Vec::with_capacity(4);
    if lower {
        pools.push(lower_pool);
    }
    if upper {
        pools.push(upper_pool);
    }
    if digits {
        pools.push(digit_pool);
    }
    if symbols {
        pools.push(SYMBOLS);
    }
    if pools.is_empty() {
        pools.push(lower_pool);
    }

    let mut all_chars: Vec<u8> = Vec::new();
    for pool in &pools {
        all_chars.extend_from_slice(pool);
    }

    let mut chars: Vec<u8> = Vec::with_capacity(clamped_len);
    for pool in &pools {
        let idx = random_index(pool.len());
        chars.push(pool[idx]);
    }

    while chars.len() < clamped_len {
        let idx = random_index(all_chars.len());
        chars.push(all_chars[idx]);
    }
    all_chars.zeroize();

    for i in (1..chars.len()).rev() {
        let j = random_index(i + 1);
        chars.swap(i, j);
    }

    String::from_utf8(chars).unwrap_or_default()
}

// 960 clean, distinct, easy-to-type English words (EFF-style short wordlist, ~9.91 bits/word).
const PASSPHRASE_WORDS: &[&str] = &[
    "acorn", "adapt", "agate", "agree", "ahead", "alder", "alert", "alike", "alive", "allow",
    "aloft", "alpha", "amber", "amble", "ample", "anchor", "angel", "angle", "ankle", "apple",
    "apron", "arbor", "arena", "armor", "aroma", "arrow", "aspen", "atlas", "attic", "audio",
    "azure", "badge", "bagel", "baker", "bamboo", "banjo", "baron", "basic", "basin", "batch",
    "beach", "beak", "beaver", "began", "beige", "belfry", "below", "bench", "berry", "bevel",
    "birch", "bison", "blade", "bland", "blaze", "blend", "bless", "blimp", "blink", "bliss",
    "block", "bloom", "blown", "board", "boast", "bonus", "booth", "bottle", "bound", "boxer",
    "brace", "braid", "brain", "brake", "brand", "brass", "brave", "bread", "break", "breeze",
    "brick", "bride", "brief", "brine", "bring", "brink", "brisk", "broad", "brook", "broom",
    "brush", "buddy", "build", "bunch", "cabin", "cable", "cache", "cadet", "camel", "canal",
    "candy", "canoe", "canyon", "caper", "cargo", "carve", "catch", "cedar", "cello", "chain",
    "chair", "chalk", "charm", "chart", "chase", "cheek", "cheer", "chess", "chest", "chime",
    "chirp", "chord", "chunk", "cider", "cigar", "cinch", "civic", "clamp", "clang", "clasp",
    "class", "clean", "clear", "clerk", "click", "cliff", "climb", "cling", "cloak", "clock",
    "cloud", "clover", "coach", "coast", "cobra", "cocoa", "comet", "comic", "coral", "cotton",
    "couch", "cough", "count", "court", "cover", "craft", "crane", "crate", "crave", "creak",
    "cream", "creek", "crest", "crisp", "crook", "cross", "crown", "crumb", "crush", "crust",
    "cubic", "cupid", "curly", "curve", "cycle", "daddy", "daily", "dairy", "daisy", "dance",
    "dandy", "darts", "datum", "debut", "decoy", "delta", "dense", "depot", "depth", "derby",
    "desk", "digit", "diner", "disco", "ditch", "diver", "dizzy", "dodge", "donor", "donut",
    "dozen", "draft", "drain", "drape", "draw", "dream", "dress", "drift", "drill", "drink",
    "drive", "drove", "drums", "dunes", "dusky", "dusty", "dwarf", "eagle", "early", "earth",
    "easel", "ebony", "echo", "edgy", "eight", "elbow", "elder", "elect", "elfin", "elite", "elm",
    "ember", "emerge", "empty", "enact", "enjoy", "enter", "entry", "envoy", "epoch", "equal",
    "equip", "erase", "error", "essay", "evoke", "exact", "exert", "exile", "extra", "fable",
    "facet", "faint", "fairy", "faith", "fancy", "farm", "feast", "fence", "fern", "ferry",
    "fetch", "fever", "fiber", "field", "fiery", "fifth", "fifty", "fig", "filet", "finch",
    "first", "fizzy", "fjord", "flake", "flame", "flank", "flare", "flash", "flask", "fleet",
    "flesh", "flick", "flint", "float", "flock", "flood", "floor", "flora", "floss", "flour",
    "flow", "fluid", "fluke", "flute", "focal", "focus", "foggy", "folly", "forge", "forth",
    "forty", "forum", "fossil", "found", "fox", "frail", "frame", "frank", "fresh", "frill",
    "frisk", "front", "frost", "froth", "frown", "fruit", "fudge", "fully", "fungi", "funky",
    "funny", "fuzzy", "gable", "gala", "gamma", "garden", "gasp", "gavel", "gecko", "gem", "genie",
    "genre", "ghost", "giant", "giddy", "gift", "ginger", "gizmo", "glade", "glare", "glass",
    "gleam", "glide", "glint", "globe", "gloom", "glory", "gloss", "glove", "glow", "gnat", "goal",
    "goat", "goblin", "gold", "golf", "good", "goose", "gorge", "gown", "grace", "grade", "grain",
    "grand", "grant", "grape", "graph", "grasp", "grass", "grate", "grave", "gravy", "gray",
    "graze", "great", "green", "greet", "grid", "grief", "grill", "grime", "grin", "grind",
    "gripe", "grit", "groove", "groom", "ground", "group", "grove", "grow", "growl", "gruel",
    "grump", "guard", "guava", "guess", "guide", "guild", "guilt", "guise", "gulch", "gulf",
    "gull", "gulp", "gumbo", "gummy", "gusto", "gusty", "habit", "halo", "handy", "happy",
    "harbor", "hardy", "harp", "harsh", "haste", "hatch", "haven", "hawk", "hazel", "head", "heal",
    "heap", "heart", "heath", "heavy", "hedge", "hefty", "helix", "hello", "help", "hemp", "herbs",
    "hero", "hiker", "hill", "hinge", "hint", "hippo", "hitch", "hive", "hobby", "hoist", "hold",
    "holly", "home", "honey", "hood", "hoof", "hook", "hoop", "horn", "horse", "host", "hotel",
    "hound", "hour", "house", "hover", "howl", "humid", "humor", "humus", "hunch", "hurry", "husk",
    "husky", "hydro", "hyena", "hymn", "icicle", "icing", "icon", "ideal", "idyll", "igloo",
    "image", "imply", "index", "indie", "ink", "inlet", "inner", "input", "intro", "ionic", "iris",
    "iron", "island", "item", "ivory", "ivy", "jade", "jaunt", "jazz", "jeans", "jelly", "jewel",
    "jiffy", "jigsaw", "jingle", "jockey", "join", "jolly", "jolt", "joust", "jovial", "judge",
    "juice", "juicy", "jumbo", "jump", "june", "jungle", "junior", "juniper", "juror", "karma",
    "kayak", "kebab", "keel", "kelp", "kernel", "kettle", "khaki", "kick", "kilt", "kind", "king",
    "kite", "kitten", "kiwi", "knack", "knead", "kneel", "knife", "knight", "knob", "knock",
    "knot", "known", "koala", "label", "labor", "lace", "ladle", "lagoon", "lake", "lamb", "lamp",
    "lance", "land", "lane", "lantern", "lapel", "lapse", "larch", "large", "lark", "laser",
    "lasso", "latch", "later", "latex", "lathe", "laugh", "launch", "lava", "lawn", "layer",
    "leaf", "leap", "learn", "leash", "ledge", "leek", "lemon", "lemur", "lens", "lentil",
    "leopard", "level", "lever", "light", "lilac", "lily", "limb", "lime", "limit", "linen",
    "liner", "link", "lion", "lisp", "list", "llama", "loaf", "lobby", "local", "locket", "lodge",
    "loft", "logic", "logo", "loop", "loose", "lotus", "loud", "lounge", "loyal", "lucid", "lucky",
    "lunar", "lunch", "lunge", "lupin", "lure", "lyric", "macro", "magic", "magma", "magnet",
    "maize", "major", "maker", "mambo", "mango", "manor", "maple", "marble", "march", "marsh",
    "mason", "match", "maverick", "meadow", "medal", "melon", "memo", "mend", "menu", "mercy",
    "merge", "merit", "merry", "mesa", "mesh", "metal", "meter", "metro", "micro", "midge",
    "might", "mild", "mile", "milk", "mill", "mime", "mimic", "mince", "mind", "miner", "mint",
    "minx", "mirth", "mist", "misty", "mite", "mixer", "moat", "mocha", "modal", "model", "moist",
    "molar", "mold", "mole", "money", "monk", "month", "mood", "moon", "moose", "mop", "moral",
    "moss", "mossy", "moth", "motif", "motor", "motto", "mound", "mount", "mouse", "mouth", "move",
    "movie", "mulch", "mule", "mural", "music", "musty", "mystic", "myth", "nacho", "nadir",
    "naive", "nanny", "narrow", "nasal", "naval", "navel", "near", "neat", "neck", "nectar",
    "need", "neon", "nerve", "nest", "nettle", "never", "news", "next", "nibble", "nice", "niche",
    "nickel", "niece", "night", "nimble", "nine", "ninja", "noble", "node", "noise", "nomad",
    "noodle", "north", "notch", "note", "novel", "nudge", "number", "nurse", "nutmeg", "nylon",
    "oasis", "oats", "object", "ocean", "octave", "octet", "oddly", "offer", "office", "often",
    "olive", "omega", "onion", "onset", "opal", "open", "opera", "optic", "orbit", "orchid",
    "order", "organ", "origami", "oriole", "osprey", "otter", "ounce", "outer", "oval", "oven",
    "over", "owl", "owner", "oxen", "oxide", "ozone", "pace", "pack", "paddle", "page", "paint",
    "pair", "palace", "palm", "panda", "panel", "pansy", "pantry", "paper", "park", "parlor",
    "parrot", "part", "party", "pass", "pasta", "paste", "patch", "path", "patio", "pause", "pave",
    "peach", "peak", "pearl", "pebble", "pecan", "pedal", "peek", "peel", "pelican", "pencil",
    "penny", "pepper", "perch", "peril", "perk", "perky", "petal", "petit", "pewter", "phase",
    "phone", "photo", "piano", "pick", "picnic", "piece", "pier", "pigeon", "pike", "pillar",
    "pillow", "pilot", "pinch", "pine", "ping", "pink", "pinto", "piper", "pivot", "pixel",
    "pizza", "place", "plaid", "plain", "plan", "plane", "planet", "plank", "plant", "plate",
    "play", "plaza", "plead", "pleat", "plight", "plod", "plot", "plow", "pluck", "plug", "plum",
    "plume", "plump", "plunk", "plush", "pocket", "poem", "poet", "point", "poise", "poker",
    "polar", "pole", "polish", "polka", "polo", "pond", "pony", "pool", "poplar", "poppy", "porch",
    "pork", "port", "pose", "posh", "post", "pouch", "pound", "pour", "pout", "power", "prank",
    "prawn", "prefix", "press", "price", "pride", "prime", "prince", "print", "prior", "prism",
    "prize", "probe", "promo", "prone", "prong", "proof", "prop", "prose", "proud", "prove",
    "prowl", "prune", "psalm", "puff", "pulp", "pulse", "puma", "pump", "punch", "pupil", "puppy",
    "pure", "purge", "purse", "push", "puzzle", "pygmy", "quail", "quake", "qualm", "quark",
    "quart", "quartz", "queen", "quell", "query", "quest", "quick", "quiet", "quill", "quilt",
    "quirk", "quite", "quota", "quote",
];

/// Generates a cryptographically strong passphrase using `PASSPHRASE_WORDS` and `OsRng`
/// rejection sampling. `word_count` is clamped to `5..=8` (~49.5+ bits from 960 words).
pub(crate) fn generate_passphrase(
    word_count: usize,
    separator: &str,
    capitalize: bool,
    include_number: bool,
) -> String {
    let count = word_count.clamp(5, 8);
    let mut words: Vec<String> = Vec::with_capacity(count);
    for _ in 0..count {
        let base = PASSPHRASE_WORDS[random_index(PASSPHRASE_WORDS.len())];
        if capitalize {
            let mut chars = base.chars();
            let mut s = String::with_capacity(base.len());
            if let Some(first) = chars.next() {
                s.push(first.to_ascii_uppercase());
            }
            s.push_str(chars.as_str());
            words.push(s);
        } else {
            words.push(base.to_string());
        }
    }
    if include_number {
        let target_idx = random_index(count);
        let digit = random_index(10);
        words[target_idx].push((b'0' + digit as u8) as char);
    }
    let clean_sep: String = separator.chars().filter(|c| !c.is_control()).collect();
    words.join(&clean_sep)
}

/// Analyzes password strength, reuse, age (>180d), and 2FA coverage across the vault entries.
pub(crate) fn analyze_health_at(
    entries: &HashMap<String, VaultEntry>,
    is_unlocked: bool,
    now_ms: u64,
) -> VaultHealthReport {
    let login_entries: Vec<&VaultEntry> = entries
        .values()
        .filter(|e| e.category.as_deref() != Some("note"))
        .collect();
    if !is_unlocked || login_entries.is_empty() {
        return VaultHealthReport {
            score: if is_unlocked { 100 } else { 0 },
            ..VaultHealthReport::default()
        };
    }

    let total = login_entries.len();
    let mut pw_groups: HashMap<&str, Vec<&str>> = HashMap::new();
    for entry in &login_entries {
        pw_groups
            .entry(entry.password.as_str())
            .or_default()
            .push(entry.id.as_str());
    }

    let mut weak_ids = Vec::new();
    let mut short_ids = Vec::new();
    let mut reused_ids = Vec::new();
    let mut old_ids = Vec::new();
    let mut issues = Vec::new();
    let mut short_count = 0usize;
    let mut missing_totp_count = 0usize;

    for entry in &login_entries {
        let len = entry.password.chars().count();
        let is_short = len < 12;
        if is_short {
            short_count += 1;
            short_ids.push(entry.id.clone());
        }
        let is_weak = is_weak_password(&entry.password, &entry.username, &entry.origin);
        if is_weak {
            weak_ids.push(entry.id.clone());
            issues.push(VaultHealthIssue {
                entry_id: entry.id.clone(),
                title: entry.title.clone(),
                origin: entry.origin.clone(),
                username: entry.username.clone(),
                issue: "weak".to_string(),
                detail: Some(if is_short {
                    format!("Password is too short ({len} characters)")
                } else {
                    "Password is easy to guess or lacks complexity".to_string()
                }),
            });
        } else if is_short {
            issues.push(VaultHealthIssue {
                entry_id: entry.id.clone(),
                title: entry.title.clone(),
                origin: entry.origin.clone(),
                username: entry.username.clone(),
                issue: "short".to_string(),
                detail: Some(format!("Password is under 12 characters ({len})")),
            });
        }
        let reuse_count = pw_groups
            .get(entry.password.as_str())
            .map(|ids| ids.len())
            .unwrap_or(0);
        if reuse_count > 1 {
            reused_ids.push(entry.id.clone());
            issues.push(VaultHealthIssue {
                entry_id: entry.id.clone(),
                title: entry.title.clone(),
                origin: entry.origin.clone(),
                username: entry.username.clone(),
                issue: "reused".to_string(),
                detail: Some(format!("Password reused across {reuse_count} accounts")),
            });
        }
        let pw_ts = if entry.password_updated_at > 0 {
            entry.password_updated_at
        } else {
            entry.updated_at
        };
        if pw_ts > 0 && now_ms.saturating_sub(pw_ts) > OLD_PASSWORD_DAYS_MS {
            old_ids.push(entry.id.clone());
            let age_days = now_ms.saturating_sub(pw_ts) / (24 * 60 * 60 * 1000);
            issues.push(VaultHealthIssue {
                entry_id: entry.id.clone(),
                title: entry.title.clone(),
                origin: entry.origin.clone(),
                username: entry.username.clone(),
                issue: "old".to_string(),
                detail: Some(format!("Password unchanged for {age_days} days")),
            });
        }
        let has_totp = entry
            .totp_secret
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
        if !has_totp {
            missing_totp_count += 1;
        }
    }

    weak_ids.sort();
    short_ids.sort();
    reused_ids.sort();
    old_ids.sort();
    issues.sort_by(|a, b| a.entry_id.cmp(&b.entry_id).then(a.issue.cmp(&b.issue)));

    let weak_count = weak_ids.len();
    let reused_count = reused_ids.len();
    let old_count = old_ids.len();
    let totp_enabled_count = total.saturating_sub(missing_totp_count);

    let total_f = total as f64;
    let penalty = (weak_count as f64 / total_f) * 40.0
        + (reused_count as f64 / total_f) * 30.0
        + (short_count as f64 / total_f) * 10.0
        + (old_count as f64 / total_f) * 10.0
        + (missing_totp_count as f64 / total_f) * 10.0;
    let score = (100.0 - penalty).round().clamp(0.0, 100.0) as u8;

    VaultHealthReport {
        score,
        total_entries: total,
        weak_count,
        short_count,
        reused_count,
        old_count,
        missing_totp_count,
        weak_ids,
        short_ids,
        reused_ids,
        old_ids,
        totp_enabled_count,
        issues,
    }
}

fn random_index(upper_bound: usize) -> usize {
    debug_assert!(upper_bound > 0);
    let bound = upper_bound as u64;
    let zone = u64::MAX - (u64::MAX % bound);
    loop {
        let val = OsRng.next_u64();
        if val < zone {
            return (val % bound) as usize;
        }
    }
}

fn is_weak_password(password: &str, username: &str, origin: &str) -> bool {
    let len = password.chars().count();
    if len < 10 {
        return true;
    }
    let lower = password.to_ascii_lowercase();
    if COMMON_WEAK_PASSWORDS.contains(&lower.as_str()) {
        return true;
    }
    let user_l = username.trim().to_ascii_lowercase();
    if user_l.len() >= 4 && lower.contains(&user_l) {
        return true;
    }
    if let Some(parsed) = crate::parse_origin_strict(origin) {
        let host = parsed.host.as_str();
        let meaningful_prefix = if let Some(ps) = aether_core::net::public_suffix_for_host(host) {
            host.strip_suffix(ps)
                .and_then(|s| s.strip_suffix('.'))
                .unwrap_or(host)
        } else if let Some((prefix, _tld)) = host.rsplit_once('.') {
            prefix
        } else {
            host
        };
        for label in meaningful_prefix.split('.') {
            if label != "www" && label.len() >= 4 && lower.contains(label) {
                return true;
            }
        }
    }

    if has_repeated_run(password, 4) || has_sequential_run(&lower, 4) {
        return true;
    }

    let has_lower = password.chars().any(|c| c.is_ascii_lowercase());
    let has_upper = password.chars().any(|c| c.is_ascii_uppercase());
    let has_digit = password.chars().any(|c| c.is_ascii_digit());
    let has_symbol = password.chars().any(|c| !c.is_ascii_alphanumeric());
    let classes = usize::from(has_lower)
        + usize::from(has_upper)
        + usize::from(has_digit)
        + usize::from(has_symbol);

    len < 14 && classes < 3
}

fn has_repeated_run(password: &str, min_run: usize) -> bool {
    let mut prev: Option<char> = None;
    let mut run = 0usize;
    for ch in password.chars() {
        if Some(ch) == prev {
            run += 1;
            if run >= min_run {
                return true;
            }
        } else {
            prev = Some(ch);
            run = 1;
        }
    }
    false
}

fn has_sequential_run(lower: &str, min_run: usize) -> bool {
    const KEYBOARD_ROWS: &[&str] = &["qwertyuiop", "asdfghjkl", "zxcvbnm"];
    for row in KEYBOARD_ROWS {
        for win in row.as_bytes().windows(min_run) {
            if let Ok(pat) = std::str::from_utf8(win) {
                if lower.contains(pat) {
                    return true;
                }
            }
        }
    }
    let bytes = lower.as_bytes();
    if bytes.len() < min_run {
        return false;
    }
    let mut inc = 1usize;
    let mut dec = 1usize;
    for w in bytes.windows(2) {
        let a = w[0];
        let b = w[1];
        let both_seq = (a.is_ascii_digit() && b.is_ascii_digit())
            || (a.is_ascii_lowercase() && b.is_ascii_lowercase());
        if both_seq && b == a.wrapping_add(1) {
            inc += 1;
            dec = 1;
        } else if both_seq && a == b.wrapping_add(1) {
            dec += 1;
            inc = 1;
        } else {
            inc = 1;
            dec = 1;
        }
        if inc >= min_run || dec >= min_run {
            return true;
        }
    }
    false
}

// ============================================================================
// Pure-Rust RFC 4648 Base32 + RFC 3174 SHA-1 + RFC 2104 HMAC-SHA1 (for TOTP)
// ============================================================================

fn decode_base32(input: &str) -> Result<Vec<u8>, String> {
    let mut cleaned = Zeroizing::new(String::with_capacity(input.len()));
    for ch in input.chars() {
        if !ch.is_ascii_whitespace() && ch != '-' {
            cleaned.push(ch.to_ascii_uppercase());
        }
    }
    let trimmed_len = cleaned.trim_end_matches('=').len();
    if trimmed_len == 0 {
        cleaned.zeroize();
        return Err("Invalid empty Base32 secret".to_string());
    }

    let mut out = Vec::with_capacity((trimmed_len * 5) / 8);
    let mut buffer: u32 = 0;
    let mut bits_left: u32 = 0;

    let mut bad_char: Option<char> = None;
    for ch in cleaned[..trimmed_len].chars() {
        let val = match ch {
            'A'..='Z' => (ch as u32) - ('A' as u32),
            '2'..='7' => (ch as u32) - ('2' as u32) + 26,
            _ => {
                bad_char = Some(ch);
                break;
            }
        };
        buffer = (buffer << 5) | val;
        bits_left += 5;
        if bits_left >= 8 {
            bits_left -= 8;
            out.push(((buffer >> bits_left) & 0xff) as u8);
        }
    }
    cleaned.zeroize();
    if let Some(ch) = bad_char {
        out.zeroize();
        return Err(format!("Invalid Base32 character: '{ch}'"));
    }
    Ok(out)
}

/// Encodes arbitrary bytes into uppercase unpadded RFC 4648 Base32.
pub(crate) fn encode_base32_nopad(data: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::with_capacity((data.len() * 8).div_ceil(5));
    let mut buffer: u32 = 0;
    let mut bits_left: u32 = 0;
    for &byte in data {
        buffer = (buffer << 8) | u32::from(byte);
        bits_left += 8;
        while bits_left >= 5 {
            bits_left -= 5;
            out.push(ALPHABET[((buffer >> bits_left) & 0x1f) as usize] as char);
        }
    }
    if bits_left > 0 {
        let idx = ((buffer << (5 - bits_left)) & 0x1f) as usize;
        out.push(ALPHABET[idx] as char);
    }
    out
}

/// Strict RFC 4648 Base32 decoder for 32-byte recovery keys (`AETH-...`).
/// Strips whitespace/dashes and optional leading `AETH` prefix, rejects padding (`=`),
/// requires exact 52 Base32 chars (256 bits + 4 zero pad bits).
pub(crate) fn decode_recovery_key_base32(input: &str) -> Result<Zeroizing<[u8; 32]>, String> {
    let mut cleaned = Zeroizing::new(String::with_capacity(input.len()));
    for ch in input.chars() {
        if !ch.is_ascii_whitespace() && ch != '-' {
            cleaned.push(ch.to_ascii_uppercase());
        }
    }
    let body = cleaned.strip_prefix("AETH").unwrap_or(cleaned.as_str());
    if body.len() != 52 {
        return Err("Invalid recovery key length".to_string());
    }
    let mut out = Zeroizing::new([0u8; 32]);
    let mut out_idx = 0usize;
    let mut buffer: u32 = 0;
    let mut bits_left: u32 = 0;
    for ch in body.chars() {
        let val = match ch {
            'A'..='Z' => (ch as u32) - ('A' as u32),
            '2'..='7' => (ch as u32) - ('2' as u32) + 26,
            _ => return Err(format!("Invalid recovery key character: '{ch}'")),
        };
        buffer = (buffer << 5) | val;
        bits_left += 5;
        if bits_left >= 8 {
            bits_left -= 8;
            if out_idx >= 32 {
                return Err("Recovery key exceeds 32 bytes".to_string());
            }
            out[out_idx] = ((buffer >> bits_left) & 0xff) as u8;
            out_idx += 1;
        }
    }
    if out_idx != 32 || bits_left != 4 || (buffer & ((1u32 << bits_left) - 1)) != 0 {
        return Err("Invalid recovery key encoding".to_string());
    }
    Ok(out)
}

fn hmac_sha1(key: &[u8], data: &[u8]) -> [u8; 20] {
    const BLOCK_LEN: usize = 64;
    let mut key_block = [0u8; BLOCK_LEN];
    if key.len() > BLOCK_LEN {
        let mut digest = sha1(key);
        key_block[..20].copy_from_slice(&digest);
        digest.zeroize();
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_LEN];
    let mut opad = [0x5cu8; BLOCK_LEN];
    for i in 0..BLOCK_LEN {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner_buf = Vec::with_capacity(BLOCK_LEN + data.len());
    inner_buf.extend_from_slice(&ipad);
    inner_buf.extend_from_slice(data);
    let mut inner_hash = sha1(&inner_buf);

    let mut outer_buf = Vec::with_capacity(BLOCK_LEN + 20);
    outer_buf.extend_from_slice(&opad);
    outer_buf.extend_from_slice(&inner_hash);
    let out = sha1(&outer_buf);

    key_block.zeroize();
    ipad.zeroize();
    opad.zeroize();
    inner_buf.zeroize();
    inner_hash.zeroize();
    outer_buf.zeroize();
    out
}

fn hmac_sha512(key: &[u8], data: &[u8]) -> [u8; 64] {
    let Ok(mut mac) = <HmacSha512 as Mac>::new_from_slice(key) else {
        unreachable!("HMAC-SHA512 accepts keys of any length");
    };
    mac.update(data);
    mac.finalize().into_bytes().into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{sample_entry, temp_dir};
    use crate::PasswordVault;
    use aether_core::models::now_millis;

    #[test]
    fn totp_matches_rfc6238_vector_and_health_analyzer_scores_accurately() {
        // RFC 6238 test secret "12345678901234567890" -> Base32: GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ
        // At T = 59s, RFC 6238 8-digit value is 94287082 -> 6-digit value is 287082.
        let totp = PasswordVault::generate_totp("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", 59).unwrap();
        assert_eq!(totp.code, "287082");
        assert_eq!(totp.remaining_secs, 1);
        assert_eq!(totp.period, 30);

        // Health analyzer checks weak, short, reused, old, and missing 2FA
        let dir = temp_dir("health");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("StrongMaster#2026").unwrap();

        let now = now_millis();
        let mut e1 = sample_entry("Weak1", "https://a.example", "alice", "password123");
        e1.password_updated_at = now.saturating_sub(OLD_PASSWORD_DAYS_MS + 10_000);
        vault.save(e1).unwrap();

        let e2 = sample_entry("Reused", "https://b.example", "alice", "password123");
        vault.save(e2).unwrap();

        let mut e3 = sample_entry("Strong", "https://c.example", "alice", "X9!kL2#mQ8$vP4&wR7");
        e3.totp_secret = Some("JBSWY3DPEHPK3PXP".into());
        e3.password_updated_at = now;
        vault.save(e3).unwrap();

        let report = vault.analyze_health_at(now);
        assert_eq!(report.total_entries, 3);
        assert_eq!(report.weak_count, 2);
        assert_eq!(report.reused_count, 2);
        assert_eq!(report.short_count, 2);
        assert_eq!(report.short_ids.len(), 2);
        assert_eq!(report.old_count, 1);
        assert_eq!(report.missing_totp_count, 2);
        assert_eq!(report.totp_enabled_count, 1);
        assert!(!report.issues.is_empty());
        assert!(report.issues.iter().any(|i| i.issue == "weak"));
        assert!(report.issues.iter().any(|i| i.issue == "reused"));
        assert!(report.issues.iter().any(|i| i.issue == "old"));
        assert!(report.score < 60);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn supports_otpauth_uris_sha256_sha512_8_digits_custom_period_and_domain_labels() {
        // RFC 6238 SHA-256 8-digit test vector at T=59s (secret "12345678901234567890123456789012")
        // Base32("12345678901234567890123456789012") = GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZA
        // Expected RFC 6238 SHA256 TOTP at T=59s = 46119246
        let uri_256 = "otpauth://totp/Test:alice?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZA&algorithm=SHA256&digits=8&period=30";
        let t256 = PasswordVault::generate_totp(uri_256, 59).unwrap();
        assert_eq!(t256.code, "46119246");
        assert_eq!(t256.period, 30);

        // RFC 6238 SHA-512 8-digit test vector at T=59s (period=30, counter=1) and custom period=60 at T=60s (counter=1)
        let secret_64 = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNA";
        let uri_512_30 = format!(
            "otpauth://totp/Test:alice?secret={secret_64}&algorithm=SHA512&digits=8&period=30"
        );
        let t512_30 = PasswordVault::generate_totp(&uri_512_30, 59).unwrap();
        assert_eq!(t512_30.code, "90693936");
        assert_eq!(t512_30.period, 30);
        assert_eq!(t512_30.remaining_secs, 1);

        let uri_512_60 = format!(
            "otpauth://totp/Test:alice?secret={secret_64}&algorithm=SHA512&digits=8&period=60"
        );
        let t512_60 = PasswordVault::generate_totp(&uri_512_60, 60).unwrap();
        assert_eq!(t512_60.code, "90693936");
        assert_eq!(t512_60.period, 60);
        assert_eq!(t512_60.remaining_secs, 60);

        // 7-digit RFC 6238 TOTP supported
        let t7 = PasswordVault::generate_totp(
            "otpauth://totp/Test?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&digits=7",
            59,
        )
        .unwrap();
        assert_eq!(t7.code, "4287082");

        // Reject invalid otpauth URIs and unsupported digit counts
        assert!(
            PasswordVault::generate_totp("otpauth://hotp/Test?secret=JBSWY3DPEHPK3PXP", 59)
                .is_err()
        );
        assert!(PasswordVault::generate_totp(
            "otpauth://totp/Test?secret=JBSWY3DPEHPK3PXP&digits=5",
            59
        )
        .is_err());
        assert!(PasswordVault::generate_totp(
            "otpauth://totp/Test?secret=JBSWY3DPEHPK3PXP&digits=9",
            59
        )
        .is_err());
        assert!(PasswordVault::generate_totp(
            "otpauth://totp/Test?secret=JBSWY3DPEHPK3PXP&period=0",
            59
        )
        .is_err());

        // Weak password check inspects all meaningful domain labels (skipping www)
        assert!(is_weak_password(
            "MyGitHubSecret!2026",
            "alice",
            "https://www.github.com"
        ));
        assert!(is_weak_password(
            "MyCompanyPass!2026",
            "alice",
            "https://auth.mycompany.co.uk"
        ));
        assert!(!is_weak_password(
            "X9!kL2#mQ8$vP4&wR7",
            "alice",
            "https://www.github.com"
        ));
        // Repeated-character runs and keyboard walks are flagged weak
        assert!(is_weak_password(
            "aaaaaa999999!!",
            "alice",
            "https://example.org"
        ));
        assert!(is_weak_password(
            "Qwerty123456!@",
            "alice",
            "https://example.org"
        ));
    }

    #[test]
    fn generates_strong_random_passwords() {
        let dir = temp_dir("gen");
        let vault = PasswordVault::new(dir.clone());

        let p1 = vault.generate_password(24, true, true, true, true);
        let p2 = vault.generate_password(24, true, true, true, true);
        assert_eq!(p1.len(), 24);
        assert_ne!(p1, p2);
        assert!(p1.chars().any(|c| c.is_ascii_lowercase()));
        assert!(p1.chars().any(|c| c.is_ascii_uppercase()));
        assert!(p1.chars().any(|c| c.is_ascii_digit()));
        assert!(p1.chars().any(|c| !c.is_ascii_alphanumeric()));

        let p_lower = vault.generate_password(16, false, true, false, false);
        assert_eq!(p_lower.len(), 16);
        assert!(p_lower.chars().all(|c| c.is_ascii_lowercase()));

        // exclude_ambiguous omits 0, O, 1, l, I across many samples
        for _ in 0..10 {
            let p_unamb = vault.generate_password_with_options(64, true, true, true, false, true);
            assert_eq!(p_unamb.len(), 64);
            assert!(
                !p_unamb
                    .chars()
                    .any(|c| matches!(c, '0' | 'O' | '1' | 'l' | 'I')),
                "Ambiguous char found in {p_unamb}"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decode_base32_formats_non_ascii_utf8_characters_accurately() {
        let err = PasswordVault::generate_totp("JBSWé3DP", 59).unwrap_err();
        assert!(
            err.contains("'É'") || err.contains("'é'"),
            "unexpected error: {err}"
        );
        assert!(!err.contains('Ã'), "must not cast raw UTF-8 byte: {err}");

        // Trailing padding '=' is stripped, while interior '=' is rejected
        assert_eq!(decode_base32("MZXW6===").unwrap(), b"foo");
        assert!(decode_base32("MZX=W6==").is_err());
    }

    #[test]
    fn passphrase_generator_and_wordlist_quality_and_notes_excluded_from_health() {
        use std::collections::HashSet;
        assert_eq!(
            PASSPHRASE_WORDS.len(),
            960,
            "expected 960 unique words, got {}",
            PASSPHRASE_WORDS.len()
        );
        let unique: HashSet<&str> = PASSPHRASE_WORDS.iter().copied().collect();
        assert_eq!(
            unique.len(),
            PASSPHRASE_WORDS.len(),
            "PASSPHRASE_WORDS must not contain duplicates"
        );

        let pp = generate_passphrase(5, "-", true, true);
        let parts: Vec<&str> = pp.split('-').collect();
        assert_eq!(parts.len(), 5);
        assert!(pp.chars().any(|c| c.is_ascii_uppercase()));
        assert!(pp.chars().any(|c| c.is_ascii_digit()));
        for requested in [0usize, 1, 3, 4] {
            assert_eq!(
                generate_passphrase(requested, "_", false, false)
                    .split('_')
                    .count(),
                5,
                "passphrase word_count={requested} must clamp up to 5"
            );
        }
        assert_eq!(
            generate_passphrase(99, ".", false, false)
                .split('.')
                .count(),
            8
        );

        let dir = temp_dir("notes-health");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("StrongMaster#2026").unwrap();

        let mut note = sample_entry("Recovery Notes", "", "", "");
        note.category = Some("note".into());
        note.notes = Some("secret recovery memo".into());
        vault.save(note).unwrap();

        let mut login = sample_entry("Strong", "https://c.example", "alice", "X9!kL2#mQ8$vP4&wR7");
        login.totp_secret = Some("JBSWY3DPEHPK3PXP".into());
        vault.save(login).unwrap();

        let report = vault.analyze_health();
        assert_eq!(report.total_entries, 1);
        assert_eq!(report.weak_count, 0);
        assert_eq!(report.short_count, 0);
        assert_eq!(report.score, 100);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
