//! IDN/punycode homograph spoofing detection and UTS #39 / Damerau-Levenshtein typo-squatting guard.

use serde::{Deserialize, Serialize};

use crate::{host_matches_domain, is_local_host, normalize_hostname, registrable_domain_slice};

pub(super) const PROTECTED_BRANDS: &[&str] = &[
    "google",
    "paypal",
    "apple",
    "microsoft",
    "amazon",
    "github",
    "netflix",
    "facebook",
    "instagram",
    "twitter",
    "binance",
    "coinbase",
    "metamask",
    "ledger",
    "steam",
    "steamcommunity",
    "discord",
    "icloud",
    "outlook",
    "dropbox",
    "cloudflare",
    "garanti",
    "ziraat",
    "akbank",
    "isbank",
    "turkiye",
    "edevlet",
];

// ============================================================================
// IDN / Punycode Homograph Spoofing Detector (RFC 3492 + Confusable Skeleton)
// ============================================================================

pub(super) fn detect_idn_homograph(ascii_host: &str, raw_url: &str) -> Option<String> {
    let mut decoded_labels = Vec::new();
    let mut has_punycode = false;

    for label in ascii_host.split('.') {
        if let Some(encoded) = label.strip_prefix("xn--") {
            has_punycode = true;
            if let Some(decoded) = decode_punycode_label(encoded) {
                if has_mixed_confusable_scripts(&decoded) {
                    return Some(format!(
                        "IDN homograph spoofing detected: mixed scripts in '{label}' (decodes to '{decoded}')"
                    ));
                }
                decoded_labels.push(decoded);
            } else {
                return Some(format!(
                    "IDN homograph warning: malformed punycode label '{label}'"
                ));
            }
        } else {
            decoded_labels.push(label.to_string());
        }
    }

    // Also inspect raw URL host if non-ASCII Unicode was passed directly
    if !has_punycode {
        if let Some(raw_host) = raw_url
            .split("://")
            .nth(1)
            .and_then(|s| s.split(['/', '?', '#']).next())
            .and_then(|s| s.rsplit('@').next())
            .and_then(|s| s.split(':').next())
        {
            if !raw_host.is_ascii() {
                for label in raw_host.split('.') {
                    if has_mixed_confusable_scripts(label) {
                        return Some(format!(
                            "IDN homograph spoofing detected: mixed scripts in '{label}'"
                        ));
                    }
                }
                has_punycode = true;
                decoded_labels = raw_host.split('.').map(String::from).collect();
            }
        }
    }

    if !has_punycode {
        return None;
    }

    // Check non-ASCII labels via UTS #39 confusable skeleton against protected brands & SLDs
    for label in &decoded_labels {
        if label.is_ascii() {
            continue;
        }
        let skeleton = uts39_skeleton(label);
        if is_protected_brand_token(&skeleton) {
            return Some(format!(
                "IDN homograph spoofing detected: '{label}' mimics protected brand '{skeleton}'"
            ));
        }
        if label.contains('-') {
            for token in label.split('-') {
                if token.is_ascii() || token.is_empty() {
                    continue;
                }
                let token_skeleton = uts39_skeleton(token);
                if is_protected_brand_token(&token_skeleton) {
                    return Some(format!(
                        "IDN homograph spoofing detected: '{label}' mimics protected brand '{token_skeleton}'"
                    ));
                }
            }
        }
    }

    None
}

fn is_protected_brand_token(skeleton: &str) -> bool {
    if skeleton.len() < 4 {
        return false;
    }
    PROTECTED_BRANDS.contains(&skeleton)
        || DEFAULT_PROTECTED_DOMAINS
            .iter()
            .filter_map(|d| d.split('.').next())
            .any(|sld| sld.len() >= 4 && skeleton == sld)
}

pub(super) fn has_mixed_confusable_scripts(label: &str) -> bool {
    let mut has_latin = false;
    let mut has_cyrillic = false;
    let mut has_greek = false;
    let mut has_armenian = false;
    let mut has_cherokee = false;
    let mut has_lisu = false;
    let mut has_math_alnum = false;
    let mut has_fullwidth_latin = false;
    let mut has_confusable_latin = false;
    for ch in label.chars() {
        if ch.is_ascii_alphabetic() {
            has_latin = true;
        } else if matches!(
            ch,
            '\u{0400}'..='\u{04FF}'
                | '\u{0500}'..='\u{052F}'
                | '\u{1C80}'..='\u{1C8F}'
                | '\u{2DE0}'..='\u{2DFF}'
                | '\u{A640}'..='\u{A69F}'
                | '\u{1E030}'..='\u{1E08F}'
        ) {
            has_cyrillic = true;
        } else if matches!(ch, '\u{0370}'..='\u{03FF}' | '\u{1F00}'..='\u{1FFF}') {
            has_greek = true;
        } else if matches!(ch, '\u{0530}'..='\u{058F}') {
            has_armenian = true;
        } else if matches!(ch, '\u{13A0}'..='\u{13FF}' | '\u{AB70}'..='\u{ABBF}') {
            has_cherokee = true;
        } else if matches!(ch, '\u{A4D0}'..='\u{A4FF}') {
            has_lisu = true;
        } else if matches!(ch, '\u{1D400}'..='\u{1D7FF}') {
            has_math_alnum = true;
        } else if matches!(ch, '\u{FF21}'..='\u{FF3A}' | '\u{FF41}'..='\u{FF5A}') {
            has_fullwidth_latin = true;
        } else if matches!(ch, 'ı' | 'ɡ' | 'ⅼ' | 'ɑ' | 'ɩ') {
            has_confusable_latin = true;
        }
    }
    let script_count = u8::from(has_latin)
        + u8::from(has_cyrillic)
        + u8::from(has_greek)
        + u8::from(has_armenian)
        + u8::from(has_cherokee)
        + u8::from(has_lisu);
    script_count >= 2
        || has_math_alnum
        || has_fullwidth_latin
        || (has_confusable_latin && script_count >= 1)
}

pub(super) fn confusable_skeleton(label: &str) -> String {
    label
        .chars()
        .map(|c| match c {
            // Cyrillic lookalikes -> ASCII Latin
            'а' | 'А' => 'a',
            'с' | 'С' => 'c',
            'е' | 'Е' => 'e',
            'і' | 'І' => 'i',
            'ӏ' | 'Ӏ' => 'l',
            'ј' | 'Ј' => 'j',
            'о' | 'О' => 'o',
            'р' | 'Р' => 'p',
            'ѕ' | 'Ѕ' => 's',
            'х' | 'Х' => 'x',
            'у' | 'У' => 'y',
            'к' | 'К' => 'k',
            'м' | 'М' => 'm',
            'т' | 'Т' => 't',
            'н' | 'Н' => 'h',
            'в' | 'В' => 'b',
            'ԁ' => 'd',
            'ɡ' => 'g',
            'ⅼ' => 'l',
            'ѵ' | 'Ѵ' => 'v',
            'ԝ' | 'Ԝ' => 'w',
            // Latin Extended lookalikes -> ASCII Latin
            'ı' | 'ɩ' => 'i',
            'ɑ' => 'a',
            // Armenian lookalikes -> ASCII Latin
            'ա' => 'w',
            'ո' | 'ռ' => 'n',
            'հ' => 'h',
            'ս' => 'u',
            'ց' => 'g',
            'ք' => 'p',
            'օ' | 'Օ' => 'o',
            'Ս' => 'u',
            'Տ' => 's',
            'Հ' => 'h',
            'Ա' => 'u',
            // Cherokee lookalikes -> ASCII Latin
            'Ꭺ' => 'a',
            'Ᏼ' => 'b',
            'Ꮯ' => 'c',
            'Ꭰ' => 'd',
            'Ꭼ' => 'e',
            'Ꮐ' => 'g',
            'Ꮋ' => 'h',
            'Ꭵ' => 'i',
            'Ꭻ' => 'j',
            'Ꮶ' => 'k',
            'Ꮮ' => 'l',
            'Ꮇ' => 'm',
            'Ꮲ' => 'p',
            'Ꭱ' => 'r',
            'Ꮪ' => 's',
            'Ꭲ' => 't',
            'Ꮩ' => 'v',
            'Ꮃ' => 'w',
            'Ꮍ' => 'y',
            'Ꮓ' => 'z',
            // Lisu lookalikes -> ASCII Latin
            'ꓐ' => 'b',
            'ꓑ' => 'p',
            'ꓒ' => 'd',
            'ꓓ' => 'd',
            'ꓔ' => 't',
            'ꓕ' => 't',
            'ꓖ' => 'g',
            'ꓗ' => 'k',
            'ꓘ' => 'k',
            'ꓙ' => 'j',
            'ꓚ' => 'c',
            'ꓜ' => 'z',
            'ꓝ' => 'f',
            'ꓟ' => 'm',
            'ꓠ' => 'n',
            'ꓡ' => 'l',
            'ꓢ' => 's',
            'ꓣ' => 'r',
            'ꓥ' => 'v',
            'ꓦ' => 'v',
            'ꓧ' => 'h',
            'ꓪ' => 'w',
            'ꓫ' => 'x',
            'ꓬ' => 'y',
            'ꓮ' => 'a',
            'ꓰ' => 'e',
            'ꓲ' => 'i',
            'ꓳ' => 'o',
            'ꓴ' => 'u',
            // Greek lookalikes -> ASCII Latin
            'α' | 'Α' => 'a',
            'Β' => 'b',
            'ε' | 'Ε' => 'e',
            'Η' => 'h',
            'ι' | 'Ι' => 'i',
            'κ' | 'Κ' => 'k',
            'Μ' => 'm',
            'Ν' => 'n',
            'ο' | 'Ο' => 'o',
            'ρ' | 'Ρ' => 'p',
            'τ' | 'Τ' => 't',
            'υ' | 'Υ' => 'u',
            'ν' => 'v',
            'ω' => 'w',
            'χ' | 'Χ' => 'x',
            'Ζ' => 'z',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

/// Pure-Rust RFC 3492 Punycode label decoder (input is the part after `xn--`).
fn decode_punycode_label(input: &str) -> Option<String> {
    const BASE: u32 = 36;
    const TMIN: u32 = 1;
    const TMAX: u32 = 26;
    const SKEW: u32 = 38;
    const DAMP: u32 = 700;
    const INITIAL_BIAS: u32 = 72;
    const INITIAL_N: u32 = 128;

    let mut output: Vec<char> = Vec::new();
    let bytes = input.as_bytes();
    let delim = bytes.iter().rposition(|&b| b == b'-');
    let mut idx = if let Some(d) = delim {
        for &b in &bytes[..d] {
            if !b.is_ascii() {
                return None;
            }
            output.push(b as char);
        }
        d + 1
    } else {
        0
    };

    let mut n = INITIAL_N;
    let mut i: u32 = 0;
    let mut bias = INITIAL_BIAS;

    while idx < bytes.len() {
        let oldi = i;
        let mut w: u32 = 1;
        let mut k = BASE;
        loop {
            if idx >= bytes.len() {
                return None;
            }
            let b = bytes[idx];
            idx += 1;
            let digit = match b {
                b'a'..=b'z' => (b - b'a') as u32,
                b'A'..=b'Z' => (b - b'A') as u32,
                b'0'..=b'9' => (b - b'0') as u32 + 26,
                _ => return None,
            };
            i = i.checked_add(digit.checked_mul(w)?)?;
            let t = if k <= bias {
                TMIN
            } else if k >= bias + TMAX {
                TMAX
            } else {
                k - bias
            };
            if digit < t {
                break;
            }
            w = w.checked_mul(BASE - t)?;
            k += BASE;
        }

        let out_len = (output.len() as u32) + 1;
        let mut delta = if oldi == 0 {
            (i - oldi) / DAMP
        } else {
            (i - oldi) / 2
        };
        delta += delta / out_len;
        let mut k_adapt = 0;
        while delta > ((BASE - TMIN) * TMAX) / 2 {
            delta /= BASE - TMIN;
            k_adapt += BASE;
        }
        bias = k_adapt + (((BASE - TMIN + 1) * delta) / (delta + SKEW));

        n = n.checked_add(i / out_len)?;
        i %= out_len;
        let ch = char::from_u32(n)?;
        output.insert(i as usize, ch);
        i += 1;
    }

    Some(output.into_iter().collect())
}

// ============================================================================
// UTS #39 Confusable Skeleton + Damerau-Levenshtein Typo-Squatting Guard
// ============================================================================

pub(super) const DEFAULT_PROTECTED_DOMAINS: &[&str] = &[
    "google.com",
    "paypal.com",
    "apple.com",
    "microsoft.com",
    "amazon.com",
    "github.com",
    "netflix.com",
    "facebook.com",
    "instagram.com",
    "twitter.com",
    "x.com",
    "binance.com",
    "coinbase.com",
    "discord.com",
    "icloud.com",
    "outlook.com",
    "dropbox.com",
    "cloudflare.com",
    "turkiye.gov.tr",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TyposquattingMatch {
    pub candidate_host: String,
    pub target_domain: String,
    pub edit_distance: usize,
    pub via_confusable: bool,
    pub reason: String,
}

/// Computes a UTS #39-inspired confusable skeleton for a domain or label:
/// strips invisible/combining characters, normalizes fullwidth & accented Latin forms,
/// and maps Cyrillic/Greek/IPA homoglyphs to lowercase ASCII.
pub fn uts39_skeleton(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        // Strip zero-width, soft hyphen, BOM, combining diacritics, and Unicode tag chars
        if matches!(
            ch,
            '\u{00AD}'
                | '\u{0300}'..='\u{036F}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{FEFF}'
                | '\u{E0000}'..='\u{E007F}'
        ) {
            continue;
        }
        // Fullwidth ASCII -> standard ASCII
        let normalized = if ('\u{FF01}'..='\u{FF5E}').contains(&ch) {
            char::from_u32((ch as u32) - 0xFEE0).unwrap_or(ch)
        } else {
            ch
        };
        match normalized {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' => {
                out.push('a')
            }
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => out.push('i'),
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' | 'Ø' => {
                out.push('o')
            }
            'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => out.push('u'),
            'ñ' | 'Ñ' => out.push('n'),
            'ç' | 'Ç' => out.push('c'),
            'ý' | 'ÿ' | 'Ý' | 'Ÿ' => out.push('y'),
            'ß' => out.push_str("ss"),
            'đ' | 'Đ' => out.push('d'),
            'ł' | 'Ł' => out.push('l'),
            'ş' | 'Ş' | 'ș' | 'Ș' => out.push('s'),
            'ğ' | 'Ğ' => out.push('g'),
            other => {
                let mut buf = [0u8; 4];
                let s = other.encode_utf8(&mut buf);
                out.push_str(&confusable_skeleton(s));
            }
        }
    }
    out
}

fn visual_homoglyph_skeleton(input: &str) -> String {
    let base = uts39_skeleton(input);
    let mut mapped = String::with_capacity(base.len());
    for ch in base.chars() {
        match ch {
            '0' => mapped.push('o'),
            '1' | '|' => mapped.push('l'),
            other => mapped.push(other),
        }
    }
    mapped.replace("rn", "m").replace("vv", "w")
}

/// Optimal String Alignment / Damerau-Levenshtein distance (adjacent transpositions cost 1).
pub fn damerau_levenshtein(a: &str, b: &str) -> usize {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let m = ac.len();
    let n = bc.len();
    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }
    let mut dp = vec![vec![0usize; n + 1]; m + 1];
    for (i, row) in dp.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in dp[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=m {
        for j in 1..=n {
            let cost = usize::from(ac[i - 1] != bc[j - 1]);
            let mut best = (dp[i - 1][j] + 1)
                .min(dp[i][j - 1] + 1)
                .min(dp[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && ac[i - 1] == bc[j - 2] && ac[i - 2] == bc[j - 1] {
                best = best.min(dp[i - 2][j - 2] + 1);
            }
            dp[i][j] = best;
        }
    }
    dp[m][n]
}

fn decode_domain_unicode(host: &str) -> String {
    host.split('.')
        .map(|label| {
            if let Some(encoded) = label.strip_prefix("xn--") {
                decode_punycode_label(encoded).unwrap_or_else(|| label.to_string())
            } else {
                label.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

fn extract_raw_unicode_host(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let after_scheme = trimmed
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(trimmed);
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or("");
    let host = if host_port.starts_with('[') {
        host_port
            .trim_start_matches('[')
            .split(']')
            .next()
            .unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    let ascii_or_unicode = host.trim_end_matches('.').to_lowercase();
    if ascii_or_unicode.contains("xn--") {
        decode_domain_unicode(&ascii_or_unicode)
    } else {
        ascii_or_unicode
    }
}

fn registrable_and_sld(host: &str) -> (String, String) {
    let ascii_fallback = normalize_hostname(host);
    let reg = if !ascii_fallback.is_empty() {
        registrable_domain_slice(&ascii_fallback)
            .unwrap_or(&ascii_fallback)
            .to_string()
    } else {
        host.to_string()
    };
    let unicode_host = extract_raw_unicode_host(host);
    let unicode_labels: Vec<&str> = unicode_host.split('.').filter(|s| !s.is_empty()).collect();
    let ascii_reg_labels = reg.split('.').count();
    let unicode_reg = if unicode_labels.len() >= ascii_reg_labels && ascii_reg_labels > 0 {
        unicode_labels[unicode_labels.len() - ascii_reg_labels..].join(".")
    } else {
        unicode_host
    };
    let sld = unicode_reg
        .split('.')
        .next()
        .unwrap_or(&unicode_reg)
        .to_string();
    (unicode_reg, sld)
}

/// Checks `candidate_url_or_host` against `protected_or_visited_domains` using UTS #39
/// confusable skeletons, visual homoglyph normalization, and Damerau-Levenshtein distance.
pub fn check_typosquatting(
    candidate_url_or_host: &str,
    protected_or_visited_domains: &[&str],
) -> Option<TyposquattingMatch> {
    if protected_or_visited_domains.is_empty() {
        return None;
    }
    let cand_host_ascii = normalize_hostname(candidate_url_or_host);
    let cand_unicode_host = extract_raw_unicode_host(candidate_url_or_host);
    let display_host = if !cand_unicode_host.is_empty() {
        cand_unicode_host.clone()
    } else {
        cand_host_ascii.clone()
    };
    if display_host.is_empty() || is_local_host(&cand_host_ascii) {
        return None;
    }

    let (cand_reg, cand_sld) = registrable_and_sld(candidate_url_or_host);
    if cand_sld.is_empty() {
        return None;
    }
    let cand_reg_skel = uts39_skeleton(&cand_reg);
    let cand_sld_skel = uts39_skeleton(&cand_sld);
    let cand_sld_visual = visual_homoglyph_skeleton(&cand_sld);

    for &raw_target in protected_or_visited_domains {
        let target_norm = normalize_hostname(raw_target);
        if target_norm.is_empty() {
            continue;
        }
        let (target_reg, target_sld) = registrable_and_sld(raw_target);
        if target_sld.is_empty() {
            continue;
        }
        // Same domain or legitimate subdomain is never typo-squatting.
        if cand_reg == target_reg
            || (!cand_host_ascii.is_empty() && host_matches_domain(&cand_host_ascii, &target_norm))
        {
            continue;
        }

        let target_reg_skel = uts39_skeleton(&target_reg);
        let target_sld_skel = uts39_skeleton(&target_sld);
        let target_sld_visual = visual_homoglyph_skeleton(&target_sld);

        // 1. Exact UTS #39 confusable skeleton collision (e.g., Cyrillic/Greek/diacritic spoof)
        if cand_sld_skel == target_sld_skel && cand_sld != target_sld {
            let dist = damerau_levenshtein(&cand_sld, &target_sld);
            return Some(TyposquattingMatch {
                candidate_host: display_host,
                target_domain: target_reg,
                edit_distance: dist,
                via_confusable: true,
                reason: format!(
                    "Confusable Unicode skeleton of '{cand_sld}' matches protected domain '{target_norm}'"
                ),
            });
        }

        // 2. Visual homoglyph collision (`0->o`, `1->l`, `rn->m`, `vv->w`)
        if cand_sld_visual.chars().count() >= 4
            && cand_sld_visual == target_sld_visual
            && cand_sld_skel != target_sld_skel
        {
            let dist = damerau_levenshtein(&cand_sld_skel, &target_sld_skel);
            return Some(TyposquattingMatch {
                candidate_host: display_host,
                target_domain: target_reg,
                edit_distance: dist,
                via_confusable: true,
                reason: format!(
                    "Visual homoglyph '{cand_sld}' mimics protected domain '{target_norm}'"
                ),
            });
        }

        // 3. Damerau-Levenshtein edit distance on SLD (catches typos & adjacent transpositions)
        let sld_dist = damerau_levenshtein(&cand_sld_skel, &target_sld_skel);
        let max_sld_len = cand_sld_skel
            .chars()
            .count()
            .max(target_sld_skel.chars().count());
        let sld_threshold = if max_sld_len >= 8 {
            2
        } else if max_sld_len >= 4 {
            1
        } else {
            0
        };
        if sld_dist > 0 && sld_dist <= sld_threshold {
            return Some(TyposquattingMatch {
                candidate_host: display_host,
                target_domain: target_reg,
                edit_distance: sld_dist,
                via_confusable: false,
                reason: format!(
                    "Typo-squatting detected: '{cand_sld}' is within Damerau-Levenshtein distance {sld_dist} of '{target_norm}'"
                ),
            });
        }

        // 4. TLD-swap / suffix-typo on identical SLD (e.g. `paypal.cm` vs `paypal.com`)
        if cand_sld_skel == target_sld_skel && cand_reg_skel != target_reg_skel {
            let reg_dist = damerau_levenshtein(&cand_reg_skel, &target_reg_skel);
            if reg_dist == 1 {
                return Some(TyposquattingMatch {
                    candidate_host: display_host,
                    target_domain: target_reg,
                    edit_distance: reg_dist,
                    via_confusable: false,
                    reason: format!(
                        "TLD typo-squatting detected: '{cand_reg}' mimics '{target_norm}'"
                    ),
                });
            }
        }
    }

    None
}

#[cfg(test)]
mod sec39_tests {
    use super::*;

    #[test]
    fn detects_broadened_mixed_scripts_and_uts39_skeleton_brands() {
        // Armenian / Cherokee / Lisu / Math alphanum / Fullwidth mixed-script detection
        assert!(has_mixed_confusable_scripts("a\u{0585}ple")); // Latin + Armenian 'օ'
        assert!(has_mixed_confusable_scripts("p\u{13AA}ypal")); // Latin + Cherokee
        assert!(has_mixed_confusable_scripts("g\u{A4F3}ogle")); // Latin + Lisu
        assert!(has_mixed_confusable_scripts("\u{1D41A}pple")); // Math bold '𝐚'
        assert!(has_mixed_confusable_scripts("\u{FF41}pple")); // Fullwidth 'ａ'
        assert!(!has_mixed_confusable_scripts("example"));

        // Pure-non-ASCII UTS #39 skeleton (accented + Armenian 'օ') matches protected brand
        assert!(detect_idn_homograph("example.com", "https://g\u{0585}\u{0585}gle.com/").is_some());
        assert!(detect_idn_homograph(
            "example.com",
            "https://\u{FF50}\u{FF41}\u{FF59}\u{FF50}\u{FF41}\u{FF4C}.com/"
        )
        .is_some());
        assert!(detect_idn_homograph("example.com", "https://example.com/").is_none());
    }
}
