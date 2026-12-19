use super::common::MAX_BOOKMARK_TREE_DEPTH;
use crate::models::ImportedCredential;
use serde_json::Value;

pub(super) const MAX_CSV_BYTES: usize = 10 * 1024 * 1024;

fn zeroize_string_in_place(s: &mut String) {
    use zeroize::Zeroize;
    s.zeroize();
}

fn is_safe_password_origin(origin: &str) -> bool {
    let trimmed = origin.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return false;
    }
    if let Some((before_colon, after_colon)) = trimmed.split_once(':') {
        let scheme = before_colon.trim().to_ascii_lowercase();
        if matches!(
            scheme.as_str(),
            "javascript" | "vbscript" | "data" | "file" | "about" | "blob" | "mailto" | "tel"
        ) {
            return false;
        }
        if after_colon.starts_with("//") {
            return matches!(scheme.as_str(), "http" | "https" | "android");
        }
        return !after_colon.is_empty()
            && after_colon
                .split('/')
                .next()
                .unwrap_or("")
                .chars()
                .all(|c| c.is_ascii_digit());
    }
    true
}

// ============================================================================
// RFC 4180 Password CSV Parser (Chrome / Edge / Brave / Firefox / Bitwarden)
// ============================================================================

struct ZeroizingCsvRecords(Vec<Vec<String>>);

impl Drop for ZeroizingCsvRecords {
    fn drop(&mut self) {
        for row in &mut self.0 {
            for cell in row {
                zeroize_string_in_place(cell);
            }
        }
    }
}

fn parse_rfc4180_csv_records(input: &str) -> Result<ZeroizingCsvRecords, String> {
    let trimmed = input.strip_prefix('\u{FEFF}').unwrap_or(input);
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut field = String::with_capacity(64);
    let mut in_quotes = false;
    let mut chars = trimmed.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
        } else {
            match ch {
                '"' if field.is_empty() => {
                    in_quotes = true;
                }
                ',' => {
                    current_row.push(std::mem::take(&mut field));
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    current_row.push(std::mem::take(&mut field));
                    if !(current_row.len() == 1 && current_row[0].is_empty()) {
                        records.push(std::mem::take(&mut current_row));
                    } else {
                        for cell in &mut current_row {
                            zeroize_string_in_place(cell);
                        }
                        current_row.clear();
                    }
                }
                '\n' => {
                    current_row.push(std::mem::take(&mut field));
                    if !(current_row.len() == 1 && current_row[0].is_empty()) {
                        records.push(std::mem::take(&mut current_row));
                    } else {
                        for cell in &mut current_row {
                            zeroize_string_in_place(cell);
                        }
                        current_row.clear();
                    }
                }
                other => field.push(other),
            }
        }
    }

    if in_quotes {
        zeroize_string_in_place(&mut field);
        for cell in &mut current_row {
            zeroize_string_in_place(cell);
        }
        drop(ZeroizingCsvRecords(records));
        return Err("Unterminated quoted field in CSV".into());
    }

    if !field.is_empty() || !current_row.is_empty() {
        current_row.push(field);
        if !(current_row.len() == 1 && current_row[0].is_empty()) {
            records.push(current_row);
        } else {
            for cell in &mut current_row {
                zeroize_string_in_place(cell);
            }
        }
    } else {
        zeroize_string_in_place(&mut field);
    }

    Ok(ZeroizingCsvRecords(records))
}

fn fallback_title_from_origin(origin: &str) -> String {
    if let Ok(parsed) = url::Url::parse(origin) {
        if let Some(host) = parsed.host_str() {
            return host.to_string();
        }
    }
    origin.to_string()
}

/// Parses Chrome, Edge, Brave, Firefox, or Bitwarden password CSV exports into credentials.
pub fn parse_passwords_csv(csv: &str) -> Result<Vec<ImportedCredential>, String> {
    if csv.len() > MAX_CSV_BYTES {
        return Err(format!(
            "Password CSV exceeds maximum allowed size ({MAX_CSV_BYTES} bytes)"
        ));
    }
    let records_guard = parse_rfc4180_csv_records(csv)?;
    let records = &records_guard.0;
    let Some(header_row) = records.first() else {
        return Err("Password CSV is empty".into());
    };

    let headers: Vec<String> = header_row
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .collect();

    let find_col = |candidates: &[&str]| -> Option<usize> {
        headers
            .iter()
            .position(|h| candidates.iter().any(|c| h == c))
    };

    let title_col = find_col(&["name", "title", "account"]);
    let url_col = find_col(&["url", "login_uri", "origin", "website", "web site"]);
    let user_col = find_col(&["username", "login_username", "user", "login name"]);
    let pass_col = find_col(&["password", "login_password", "pass"]);
    let note_col = find_col(&["note", "notes", "comment", "comments"]);
    let totp_col = find_col(&[
        "login_totp",
        "totp",
        "totp_secret",
        "otpauth",
        "one-time password",
        "otp",
    ]);

    let Some(pass_idx) = pass_col else {
        return Err("CSV header is missing a 'password' column".into());
    };
    if url_col.is_none() && title_col.is_none() {
        return Err("CSV header is missing a 'url' or 'name' column".into());
    }

    let mut out = Vec::new();
    for row in records.iter().skip(1) {
        let password = row.get(pass_idx).map(String::as_str).unwrap_or("");
        if password.is_empty() {
            continue;
        }
        let origin = url_col
            .and_then(|i| row.get(i))
            .map(|s| s.trim())
            .unwrap_or("");
        let raw_title = title_col
            .and_then(|i| row.get(i))
            .map(|s| s.trim())
            .unwrap_or("");
        if (origin.is_empty() && raw_title.is_empty()) || origin.chars().any(char::is_control) {
            continue;
        }
        let username = user_col
            .and_then(|i| row.get(i))
            .map(|s| s.trim())
            .unwrap_or("");
        let notes = note_col
            .and_then(|i| row.get(i))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let totp_secret = totp_col
            .and_then(|i| row.get(i))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let effective_origin = if origin.is_empty() { raw_title } else { origin };
        if !is_safe_password_origin(effective_origin) {
            continue;
        }
        let title = if raw_title.is_empty() {
            fallback_title_from_origin(effective_origin)
        } else {
            raw_title.to_string()
        };

        out.push(ImportedCredential {
            title,
            origin: effective_origin.to_string(),
            username: username.to_string(),
            password: password.to_string(),
            notes,
            totp_secret,
        });
    }

    Ok(out)
}

/// Parses an unencrypted Bitwarden JSON export (`{ "items": [...] }`).
pub fn parse_bitwarden_json(raw: &str) -> Result<Vec<ImportedCredential>, String> {
    if raw.len() > MAX_CSV_BYTES * 3 {
        return Err("Bitwarden JSON export exceeds maximum allowed size".to_string());
    }
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid Bitwarden JSON: {e}"))?;
    if root.get("encrypted").and_then(Value::as_bool) == Some(true) {
        return Err(
            "Encrypted Bitwarden JSON cannot be imported directly; export unencrypted JSON or CSV"
                .to_string(),
        );
    }
    let items = root
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| "Missing 'items' array in Bitwarden JSON".to_string())?;

    let mut out = Vec::new();
    for item in items {
        let Some(login) = item.get("login").and_then(Value::as_object) else {
            continue;
        };
        let password = login.get("password").and_then(Value::as_str).unwrap_or("");
        if password.is_empty() {
            continue;
        }
        let username = login
            .get("username")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let totp_secret = login
            .get("totp")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let origin = login
            .get("uris")
            .and_then(Value::as_array)
            .and_then(|uris| {
                uris.iter()
                    .filter_map(|u| u.get("uri").and_then(Value::as_str))
                    .map(str::trim)
                    .find(|u| !u.is_empty())
            })
            .unwrap_or("");
        let raw_title = item
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let effective_origin = if origin.is_empty() { raw_title } else { origin };
        if !is_safe_password_origin(effective_origin) {
            continue;
        }
        let title = if raw_title.is_empty() {
            fallback_title_from_origin(effective_origin)
        } else {
            raw_title.to_string()
        };
        let notes = item
            .get("notes")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        out.push(ImportedCredential {
            title,
            origin: effective_origin.to_string(),
            username: username.to_string(),
            password: password.to_string(),
            notes,
            totp_secret,
        });
    }
    Ok(out)
}

/// Parses a 1Password 1PUX (`export.data` JSON) or flat 1Password JSON items export.
pub fn parse_1password_json(raw: &str) -> Result<Vec<ImportedCredential>, String> {
    if raw.len() > MAX_CSV_BYTES * 3 {
        return Err("1Password JSON export exceeds maximum allowed size".to_string());
    }
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid 1Password JSON: {e}"))?;
    let mut item_nodes: Vec<&Value> = Vec::new();
    if let Some(accounts) = root.get("accounts").and_then(Value::as_array) {
        for acc in accounts {
            if let Some(vaults) = acc.get("vaults").and_then(Value::as_array) {
                for vault in vaults {
                    if let Some(items) = vault.get("items").and_then(Value::as_array) {
                        item_nodes.extend(items.iter());
                    }
                }
            }
        }
    } else if let Some(items) = root.get("items").and_then(Value::as_array) {
        item_nodes.extend(items.iter());
    } else {
        return Err("Unrecognized 1Password JSON structure".to_string());
    }

    let mut out = Vec::new();
    for item in item_nodes {
        let overview = item.get("overview");
        let details = item.get("details");
        let raw_title = overview
            .and_then(|o| o.get("title"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let origin = overview
            .and_then(|o| o.get("url"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                overview
                    .and_then(|o| o.get("urls"))
                    .and_then(Value::as_array)
                    .and_then(|arr| {
                        arr.iter()
                            .filter_map(|u| u.get("url").and_then(Value::as_str))
                            .map(str::trim)
                            .find(|s| !s.is_empty())
                    })
            })
            .unwrap_or("");

        let mut username = String::new();
        let mut password = String::new();
        if let Some(fields) = details
            .and_then(|d| d.get("loginFields"))
            .and_then(Value::as_array)
        {
            for f in fields {
                let desig = f
                    .get("designation")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let val = f.get("value").and_then(Value::as_str).unwrap_or("");
                if desig == "username" && username.is_empty() {
                    username = val.trim().to_string();
                } else if desig == "password" && password.is_empty() {
                    password = val.to_string();
                }
            }
        }
        if password.is_empty() {
            continue;
        }
        let totp_secret = details
            .and_then(|d| d.get("sections"))
            .and_then(Value::as_array)
            .and_then(|secs| {
                secs.iter().find_map(|sec| {
                    sec.get("fields")
                        .and_then(Value::as_array)
                        .and_then(|fields| {
                            fields.iter().find_map(|f| {
                                f.get("value")
                                    .and_then(|v| v.get("totp"))
                                    .and_then(Value::as_str)
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_string)
                            })
                        })
                })
            });
        let notes = details
            .and_then(|d| d.get("notesPlain"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let effective_origin = if origin.is_empty() { raw_title } else { origin };
        if !is_safe_password_origin(effective_origin) {
            continue;
        }
        let title = if raw_title.is_empty() {
            fallback_title_from_origin(effective_origin)
        } else {
            raw_title.to_string()
        };
        out.push(ImportedCredential {
            title,
            origin: effective_origin.to_string(),
            username,
            password,
            notes,
            totp_secret,
        });
    }
    Ok(out)
}

/// Parses a KeePass JSON export (`entries` array or `{ "root": { "groups": [...] } }`).
pub fn parse_keepass_json(raw: &str) -> Result<Vec<ImportedCredential>, String> {
    if raw.len() > MAX_CSV_BYTES * 3 {
        return Err("KeePass JSON export exceeds maximum allowed size".to_string());
    }
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid KeePass JSON: {e}"))?;
    let mut out = Vec::new();
    if let Some(entries) = root.get("entries").and_then(Value::as_array) {
        collect_keepass_entries(entries, &mut out);
    } else if let Some(root_group) = root.get("root") {
        walk_keepass_group(root_group, 0, &mut out);
    } else {
        return Err("Unrecognized KeePass JSON structure".to_string());
    }
    Ok(out)
}

fn walk_keepass_group(node: &Value, depth: usize, out: &mut Vec<ImportedCredential>) {
    if depth > MAX_BOOKMARK_TREE_DEPTH {
        return;
    }
    if let Some(entries) = node.get("entries").and_then(Value::as_array) {
        collect_keepass_entries(entries, out);
    }
    if let Some(groups) = node.get("groups").and_then(Value::as_array) {
        for g in groups {
            walk_keepass_group(g, depth + 1, out);
        }
    }
}

fn collect_keepass_entries(entries: &[Value], out: &mut Vec<ImportedCredential>) {
    for e in entries {
        let password = e
            .get("password")
            .or_else(|| e.get("Password"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if password.is_empty() {
            continue;
        }
        let raw_title = e
            .get("title")
            .or_else(|| e.get("Title"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let origin = e
            .get("url")
            .or_else(|| e.get("URL"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let effective_origin = if origin.is_empty() { raw_title } else { origin };
        if !is_safe_password_origin(effective_origin) {
            continue;
        }
        let username = e
            .get("username")
            .or_else(|| e.get("UserName"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let notes = e
            .get("notes")
            .or_else(|| e.get("Notes"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let totp_secret = e
            .get("totp")
            .or_else(|| e.get("otp"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let title = if raw_title.is_empty() {
            fallback_title_from_origin(effective_origin)
        } else {
            raw_title.to_string()
        };
        out.push(ImportedCredential {
            title,
            origin: effective_origin.to_string(),
            username: username.to_string(),
            password: password.to_string(),
            notes,
            totp_secret,
        });
    }
}

/// Auto-detecting password importer supporting Bitwarden JSON, 1Password 1PUX/JSON,
/// KeePass JSON, and Chrome/Firefox/Bitwarden/1Password/KeePass CSV exports.
pub fn parse_passwords_import(raw: &str) -> Result<Vec<ImportedCredential>, String> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
            if val.get("accounts").is_some()
                || val
                    .get("items")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| arr.first().is_some_and(|i| i.get("overview").is_some()))
            {
                return parse_1password_json(trimmed);
            }
            if val.get("entries").is_some() || val.get("root").is_some() {
                return parse_keepass_json(trimmed);
            }
            return parse_bitwarden_json(trimmed);
        }
    }
    parse_passwords_csv(raw)
}
