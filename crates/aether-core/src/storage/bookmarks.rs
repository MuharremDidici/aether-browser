use crate::models::{now_millis, Bookmark};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

use super::StorageManager;

fn is_safe_import_http_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    !trimmed.is_empty()
        && !trimmed.chars().any(char::is_control)
        && (trimmed
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
            || trimmed
                .get(..8)
                .is_some_and(|p| p.eq_ignore_ascii_case("https://")))
}

fn is_valid_bookmark_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("aether://")
}

fn find_whitespace_delimited_href<'a>(chunk: &'a str, chunk_lower: &str) -> Option<&'a str> {
    for (quote_char, pat) in [('"', "href=\""), ('\'', "href='")] {
        let mut offset = 0usize;
        while let Some(rel) = chunk_lower[offset..].find(pat) {
            let pos = offset + rel;
            let preceded_by_ws = pos > 0 && chunk_lower.as_bytes()[pos - 1].is_ascii_whitespace();
            if preceded_by_ws {
                let after = &chunk[pos + pat.len()..];
                if let Some(q) = after.find(quote_char) {
                    return Some(&after[..q]);
                }
            }
            offset = pos + pat.len();
        }
    }
    None
}

impl StorageManager {
    pub fn bookmarks_ref(&self) -> &[Bookmark] {
        &self.bookmarks
    }

    pub fn list_bookmarks(&self) -> Vec<Bookmark> {
        (*self.bookmarks).clone()
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        self.bookmarks.iter().any(|b| b.url == url)
    }

    pub fn add_bookmark(
        &mut self,
        title: String,
        url: String,
        folder: String,
        favicon: Option<String>,
    ) -> Bookmark {
        let clean_url = url.trim().to_string();
        if !is_valid_bookmark_url(&clean_url) {
            return Bookmark {
                id: String::new(),
                title,
                url: String::new(),
                favicon: None,
                folder,
                created_at: 0,
            };
        }
        let bookmarks = Arc::make_mut(&mut self.bookmarks);
        if let Some(existing) = bookmarks.iter_mut().find(|b| b.url == clean_url) {
            if !title.is_empty() {
                existing.title = title;
            }
            if !folder.is_empty() {
                existing.folder = folder;
            }
            if favicon.is_some() {
                existing.favicon = favicon;
            }
            let clone = existing.clone();
            self.writer.schedule_arc(
                self.data_dir.join("bookmarks.json"),
                Arc::clone(&self.bookmarks),
                true,
            );
            return clone;
        }
        let bm = Bookmark {
            id: Uuid::new_v4().to_string(),
            title: if title.is_empty() {
                clean_url.clone()
            } else {
                title
            },
            url: clean_url,
            favicon,
            folder: if folder.is_empty() {
                "Bookmarks Bar".into()
            } else {
                folder
            },
            created_at: now_millis(),
        };
        bookmarks.insert(0, bm.clone());
        self.writer.schedule_arc(
            self.data_dir.join("bookmarks.json"),
            Arc::clone(&self.bookmarks),
            true,
        );
        bm
    }

    /// Batch-inserts bookmarks in a single write, skipping duplicate URLs.
    /// Returns `(imported_count, skipped_duplicates)`.
    pub fn import_bookmarks_batch(&mut self, items: Vec<Bookmark>) -> (usize, usize) {
        let mut existing: HashSet<String> = self.bookmarks.iter().map(|b| b.url.clone()).collect();
        let mut imported = 0usize;
        let mut skipped = 0usize;
        let bookmarks = Arc::make_mut(&mut self.bookmarks);

        for mut bm in items {
            let clean_url = bm.url.trim().to_string();
            if !is_safe_import_http_url(&clean_url) {
                continue;
            }
            bm.url = clean_url;
            if existing.insert(bm.url.clone()) {
                if bm.id.is_empty() {
                    bm.id = Uuid::new_v4().to_string();
                }
                if bm.title.is_empty() {
                    bm.title = bm.url.clone();
                }
                if bm.folder.is_empty() {
                    bm.folder = "Imported".into();
                }
                if bm.created_at == 0 {
                    bm.created_at = now_millis();
                }
                bookmarks.push(bm);
                imported += 1;
            } else {
                skipped += 1;
            }
        }

        if imported > 0 {
            self.writer.schedule_arc(
                self.data_dir.join("bookmarks.json"),
                Arc::clone(&self.bookmarks),
                true,
            );
        }
        (imported, skipped)
    }

    pub fn update_bookmark(
        &mut self,
        id: &str,
        title: Option<String>,
        url: Option<String>,
        folder: Option<String>,
    ) -> Option<Bookmark> {
        let validated_url = match url {
            Some(u) => {
                let trimmed = u.trim().to_string();
                if !is_valid_bookmark_url(&trimmed) {
                    return None;
                }
                Some(trimmed)
            }
            None => None,
        };
        let bookmarks = Arc::make_mut(&mut self.bookmarks);
        let bm = bookmarks.iter_mut().find(|b| b.id == id)?;
        if let Some(t) = title {
            bm.title = t;
        }
        if let Some(u) = validated_url {
            bm.url = u;
        }
        if let Some(f) = folder {
            bm.folder = f;
        }
        let clone = bm.clone();
        self.writer.schedule_arc(
            self.data_dir.join("bookmarks.json"),
            Arc::clone(&self.bookmarks),
            true,
        );
        Some(clone)
    }

    pub fn remove_bookmark(&mut self, id: &str) -> bool {
        let bookmarks = Arc::make_mut(&mut self.bookmarks);
        let before = bookmarks.len();
        bookmarks.retain(|b| b.id != id);
        if bookmarks.len() != before {
            self.writer.schedule_arc(
                self.data_dir.join("bookmarks.json"),
                Arc::clone(&self.bookmarks),
                true,
            );
            true
        } else {
            false
        }
    }

    /// Reorders bookmarks to match `ordered_ids` (preserving any omitted bookmarks in relative order).
    pub fn reorder_bookmarks(&mut self, ordered_ids: &[String]) -> bool {
        if ordered_ids.is_empty() || self.bookmarks.len() < 2 {
            return false;
        }
        let mut rank: std::collections::HashMap<&str, usize> =
            std::collections::HashMap::with_capacity(ordered_ids.len());
        for (idx, id) in ordered_ids.iter().enumerate() {
            rank.entry(id.as_str()).or_insert(idx);
        }
        let bookmarks = Arc::make_mut(&mut self.bookmarks);
        let original_ids: Vec<String> = bookmarks.iter().map(|b| b.id.clone()).collect();
        let fallback_base = ordered_ids.len();
        let mut indexed: Vec<(usize, Bookmark)> = bookmarks
            .drain(..)
            .enumerate()
            .map(|(orig_idx, bm)| {
                let key = rank
                    .get(bm.id.as_str())
                    .copied()
                    .unwrap_or(fallback_base + orig_idx);
                (key, bm)
            })
            .collect();
        indexed.sort_by_key(|(key, _)| *key);
        *bookmarks = indexed.into_iter().map(|(_, bm)| bm).collect();
        let changed = bookmarks
            .iter()
            .zip(original_ids.iter())
            .any(|(b, orig)| &b.id != orig);
        if changed {
            self.writer.schedule_arc(
                self.data_dir.join("bookmarks.json"),
                Arc::clone(&self.bookmarks),
                true,
            );
        }
        changed
    }

    /// Renames all bookmarks in `old_name` folder to `new_name` and persists if any updated.
    pub fn rename_bookmark_folder(&mut self, old_name: &str, new_name: &str) -> usize {
        let old_trimmed = old_name.trim();
        let new_trimmed = new_name.trim();
        if old_trimmed.is_empty() || new_trimmed.is_empty() || old_trimmed == new_trimmed {
            return 0;
        }
        let mut updated = 0usize;
        for bm in Arc::make_mut(&mut self.bookmarks) {
            if bm.folder == old_trimmed {
                bm.folder = new_trimmed.to_string();
                updated += 1;
            }
        }
        if updated > 0 {
            self.writer.schedule_arc(
                self.data_dir.join("bookmarks.json"),
                Arc::clone(&self.bookmarks),
                true,
            );
        }
        updated
    }

    /// Deletes all bookmarks inside `folder_name` and persists if any removed.
    pub fn delete_bookmark_folder(&mut self, folder_name: &str) -> usize {
        let target = folder_name.trim();
        if target.is_empty() {
            return 0;
        }
        let bookmarks = Arc::make_mut(&mut self.bookmarks);
        let before = bookmarks.len();
        bookmarks.retain(|b| b.folder != target);
        let removed = before - bookmarks.len();
        if removed > 0 {
            self.writer.schedule_arc(
                self.data_dir.join("bookmarks.json"),
                Arc::clone(&self.bookmarks),
                true,
            );
        }
        removed
    }

    pub fn export_bookmarks_html(&self) -> String {
        let mut by_folder: BTreeMap<&str, Vec<&Bookmark>> = BTreeMap::new();
        for bm in self.bookmarks.iter() {
            by_folder
                .entry(if bm.folder.is_empty() {
                    "Bookmarks Bar"
                } else {
                    &bm.folder
                })
                .or_default()
                .push(bm);
        }
        let mut lines = vec![
            "<!DOCTYPE NETSCAPE-Bookmark-file-1>".to_string(),
            "<META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">".to_string(),
            "<TITLE>Aether Browser Bookmarks</TITLE>".to_string(),
            "<H1>Bookmarks</H1>".to_string(),
            "<DL><p>".to_string(),
        ];
        for (folder, items) in by_folder {
            lines.push(format!("  <DT><H3>{}</H3>", escape_html(folder)));
            lines.push("  <DL><p>".to_string());
            for item in items {
                lines.push(format!(
                    "    <DT><A HREF=\"{}\" ADD_DATE=\"{}\">{}</A>",
                    escape_html(&item.url),
                    item.created_at / 1000,
                    escape_html(&item.title)
                ));
            }
            lines.push("  </DL><p>".to_string());
        }
        lines.push("</DL><p>".to_string());
        lines.join("\n")
    }

    /// Parses Netscape Bookmarks HTML, preserving `<H3>` folder names and decoding HTML entities,
    /// and writes to disk at most ONCE.
    pub fn import_bookmarks_html(&mut self, html: &str) -> usize {
        let parsed = parse_netscape_bookmarks_html(html);
        let (imported, _) = self.import_bookmarks_batch(parsed);
        imported
    }
}

pub fn parse_netscape_bookmarks_html(html: &str) -> Vec<Bookmark> {
    let mut out = Vec::new();
    let lower = html.to_ascii_lowercase();
    let mut dl_stack: Vec<Option<String>> = Vec::new();
    let mut pending_folder: Option<String> = None;
    let mut idx = 0usize;

    while idx < lower.len() {
        let Some(rel_lt) = lower[idx..].find('<') else {
            break;
        };
        let pos = idx + rel_lt;
        let tail = &lower[pos..];

        if tail.starts_with("<h3") {
            if let (Some(gt), Some(close)) = (tail.find('>'), tail.find("</h3>")) {
                if close > gt {
                    let raw_name = html[pos + gt + 1..pos + close].trim();
                    let decoded = decode_html_entities(raw_name);
                    if !decoded.is_empty() {
                        pending_folder = Some(decoded);
                    }
                }
                idx = pos + close + 5;
                continue;
            }
        } else if tail.starts_with("<dl") {
            dl_stack.push(pending_folder.take());
            idx = pos + 3;
            continue;
        } else if tail.starts_with("</dl>") {
            dl_stack.pop();
            idx = pos + 5;
            continue;
        } else if tail.starts_with("<a ")
            || tail.starts_with("<a\t")
            || tail.starts_with("<a\n")
            || tail.starts_with("<a\r")
        {
            if let Some(end_tag) = tail.find("</a>") {
                let chunk = &html[pos..pos + end_tag];
                let chunk_lower = &lower[pos..pos + end_tag];
                let raw_href = find_whitespace_delimited_href(chunk, chunk_lower);
                if let Some(href_slice) = raw_href {
                    let url = decode_html_entities(href_slice.trim());
                    let title = chunk
                        .find('>')
                        .map(|gt| decode_html_entities(chunk[gt + 1..].trim()))
                        .unwrap_or_else(|| url.clone());
                    let is_safe_http = !url.chars().any(char::is_control)
                        && (url
                            .get(..7)
                            .map(|p| p.eq_ignore_ascii_case("http://"))
                            .unwrap_or(false)
                            || url
                                .get(..8)
                                .map(|p| p.eq_ignore_ascii_case("https://"))
                                .unwrap_or(false));
                    if is_safe_http {
                        let folder = dl_stack
                            .iter()
                            .rev()
                            .find_map(|o| o.as_ref())
                            .cloned()
                            .unwrap_or_else(|| "Imported".into());
                        out.push(Bookmark {
                            id: Uuid::new_v4().to_string(),
                            title: if title.is_empty() { url.clone() } else { title },
                            url,
                            favicon: None,
                            folder,
                            created_at: now_millis(),
                        });
                    }
                }
                idx = pos + end_tag + 4;
                continue;
            }
        }

        idx = pos + 1;
    }

    out
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn decode_html_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;
    while i < s.len() {
        let rem = &s[i..];
        if let Some(rel_amp) = rem.find('&') {
            out.push_str(&rem[..rel_amp]);
            let after_amp = &rem[rel_amp + 1..];
            if let Some(semi) = after_amp.find(';') {
                if semi > 0 && semi <= 10 {
                    let entity = &after_amp[..semi];
                    let decoded: Option<char> = match entity {
                        "amp" => Some('&'),
                        "lt" => Some('<'),
                        "gt" => Some('>'),
                        "quot" => Some('"'),
                        "apos" => Some('\''),
                        "nbsp" => Some('\u{00A0}'),
                        _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                            u32::from_str_radix(&entity[2..], 16)
                                .ok()
                                .and_then(char::from_u32)
                        }
                        _ if entity.starts_with('#') => {
                            entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                        }
                        _ => None,
                    };
                    if let Some(ch) = decoded {
                        out.push(ch);
                        i += rel_amp + 1 + semi + 1;
                        continue;
                    }
                }
            }
            out.push('&');
            i += rel_amp + 1;
        } else {
            out.push_str(rem);
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn bookmarks_html_roundtrip_preserves_folders_entities_and_ref_works() {
        let dir = std::env::temp_dir().join(format!("aether-bm-test-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());
        let bm = store.add_bookmark(
            "Rust & Docs <2>".into(),
            "https://www.rust-lang.org".into(),
            "Dev Tools".into(),
            None,
        );
        assert_eq!(store.bookmarks_ref().len(), 1);
        assert_eq!(store.bookmarks_ref()[0].id, bm.id);

        let html = store.export_bookmarks_html();
        assert!(html.contains("https://www.rust-lang.org"));
        assert!(html.contains("Rust &amp; Docs &lt;2&gt;"));

        let dir2 = std::env::temp_dir().join(format!("aether-bm-test-{}", Uuid::new_v4()));
        let mut store2 = StorageManager::new(dir2.clone());
        assert_eq!(store2.import_bookmarks_html(&html), 1);
        let bms = store2.list_bookmarks();
        assert_eq!(bms.len(), 1);
        assert_eq!(bms[0].title, "Rust & Docs <2>");
        assert_eq!(bms[0].folder, "Dev Tools");

        // Nested <DL> without <H3> must not pop parent folder; numeric + double-escaped entities decode cleanly
        let nested_html = r#"
<DL><p>
  <DT><H3>Engineering &amp; Design &#x2014; A</H3>
  <DL><p>
    <DL><p></DL><p>
    <DT><A HREF='https://nested.example/?x=1&amp;y=2'>Item &#35;1 &amp;lt;tag&amp;gt;</A>
  </DL><p>
</DL><p>"#;
        let parsed_nested = parse_netscape_bookmarks_html(nested_html);
        assert_eq!(parsed_nested.len(), 1);
        assert_eq!(parsed_nested[0].folder, "Engineering & Design — A");
        assert_eq!(parsed_nested[0].url, "https://nested.example/?x=1&y=2");
        assert_eq!(parsed_nested[0].title, "Item #1 &lt;tag&gt;");

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir2);
    }

    #[test]
    fn reorder_and_folder_rename_delete_persist() {
        let dir = std::env::temp_dir().join(format!("aether-bm-ops-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());
        let b1 = store.add_bookmark(
            "One".into(),
            "https://one.example".into(),
            "Work".into(),
            None,
        );
        let b2 = store.add_bookmark(
            "Two".into(),
            "https://two.example".into(),
            "Work".into(),
            None,
        );
        let b3 = store.add_bookmark(
            "Three".into(),
            "https://three.example".into(),
            "Personal".into(),
            None,
        );

        assert!(store.reorder_bookmarks(&[b1.id.clone(), b3.id.clone(), b2.id.clone()]));
        let ids: Vec<String> = store.bookmarks_ref().iter().map(|b| b.id.clone()).collect();
        assert_eq!(ids, vec![b1.id.clone(), b3.id.clone(), b2.id.clone()]);

        assert_eq!(store.rename_bookmark_folder("Work", "Projects"), 2);
        assert_eq!(
            store
                .bookmarks_ref()
                .iter()
                .filter(|b| b.folder == "Projects")
                .count(),
            2
        );
        assert_eq!(store.delete_bookmark_folder("Projects"), 2);
        assert_eq!(store.bookmarks_ref().len(), 1);
        assert_eq!(store.bookmarks_ref()[0].id, b3.id);

        // Reject unsafe schemes/control chars in add_bookmark/update_bookmark while allowing aether://
        let bad = store.add_bookmark(
            "XSS".into(),
            "javascript:alert(1)".into(),
            "Work".into(),
            None,
        );
        assert!(bad.id.is_empty());
        assert_eq!(store.bookmarks_ref().len(), 1);
        assert!(store
            .update_bookmark(&b3.id, None, Some("data:text/html,hi".into()), None)
            .is_none());
        let internal = store.add_bookmark(
            "Settings".into(),
            "aether://settings".into(),
            "Work".into(),
            None,
        );
        assert!(!internal.id.is_empty());
        assert_eq!(store.bookmarks_ref().len(), 2);

        // Netscape HTML import must ignore data-href="..." and match whitespace-delimited href="..."
        let attr_html = r#"<DL><p><DT><A data-href="https://evil.example/" HREF="https://good.example/">Good</A></DL>"#;
        let parsed = parse_netscape_bookmarks_html(attr_html);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].url, "https://good.example/");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_bookmarks_batch_accepts_case_insensitive_http_schemes() {
        let dir = std::env::temp_dir().join(format!("aether-bm-ci-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());
        let (imported, skipped) = store.import_bookmarks_batch(vec![
            Bookmark {
                id: String::new(),
                title: "Upper HTTP".into(),
                url: "HTTP://example.com/a".into(),
                favicon: None,
                folder: String::new(),
                created_at: 0,
            },
            Bookmark {
                id: String::new(),
                title: "Mixed HTTPS".into(),
                url: "  HtTpS://example.org/b  ".into(),
                favicon: None,
                folder: String::new(),
                created_at: 0,
            },
            Bookmark {
                id: String::new(),
                title: "Bad JS".into(),
                url: "javascript:alert(1)".into(),
                favicon: None,
                folder: String::new(),
                created_at: 0,
            },
        ]);
        assert_eq!(imported, 2);
        assert_eq!(skipped, 0);
        assert_eq!(store.bookmarks_ref().len(), 2);
        assert_eq!(store.bookmarks_ref()[1].url, "HtTpS://example.org/b");
        let _ = fs::remove_dir_all(&dir);
    }
}
