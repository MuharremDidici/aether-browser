use crate::models::{now_millis, Bookmark};
use std::collections::{BTreeMap, HashSet};
use uuid::Uuid;

use super::StorageManager;

impl StorageManager {
    pub fn bookmarks_ref(&self) -> &[Bookmark] {
        &self.bookmarks
    }

    pub fn list_bookmarks(&self) -> Vec<Bookmark> {
        self.bookmarks.clone()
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
        if let Some(existing) = self.bookmarks.iter_mut().find(|b| b.url == url) {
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
            self.writer
                .schedule(self.data_dir.join("bookmarks.json"), &self.bookmarks, true);
            return clone;
        }
        let bm = Bookmark {
            id: Uuid::new_v4().to_string(),
            title: if title.is_empty() { url.clone() } else { title },
            url,
            favicon,
            folder: if folder.is_empty() {
                "Bookmarks Bar".into()
            } else {
                folder
            },
            created_at: now_millis(),
        };
        self.bookmarks.insert(0, bm.clone());
        self.writer
            .schedule(self.data_dir.join("bookmarks.json"), &self.bookmarks, true);
        bm
    }

    /// Batch-inserts bookmarks in a single write, skipping duplicate URLs.
    /// Returns `(imported_count, skipped_duplicates)`.
    pub fn import_bookmarks_batch(&mut self, items: Vec<Bookmark>) -> (usize, usize) {
        let mut existing: HashSet<String> = self.bookmarks.iter().map(|b| b.url.clone()).collect();
        let mut imported = 0usize;
        let mut skipped = 0usize;

        for mut bm in items {
            if !(bm.url.starts_with("http://") || bm.url.starts_with("https://")) {
                continue;
            }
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
                self.bookmarks.push(bm);
                imported += 1;
            } else {
                skipped += 1;
            }
        }

        if imported > 0 {
            self.writer
                .schedule(self.data_dir.join("bookmarks.json"), &self.bookmarks, true);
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
        let bm = self.bookmarks.iter_mut().find(|b| b.id == id)?;
        if let Some(t) = title {
            bm.title = t;
        }
        if let Some(u) = url {
            bm.url = u;
        }
        if let Some(f) = folder {
            bm.folder = f;
        }
        let clone = bm.clone();
        self.writer
            .schedule(self.data_dir.join("bookmarks.json"), &self.bookmarks, true);
        Some(clone)
    }

    pub fn remove_bookmark(&mut self, id: &str) -> bool {
        let before = self.bookmarks.len();
        self.bookmarks.retain(|b| b.id != id);
        if self.bookmarks.len() != before {
            self.writer
                .schedule(self.data_dir.join("bookmarks.json"), &self.bookmarks, true);
            true
        } else {
            false
        }
    }

    pub fn export_bookmarks_html(&self) -> String {
        let mut by_folder: BTreeMap<&str, Vec<&Bookmark>> = BTreeMap::new();
        for bm in &self.bookmarks {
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
    let mut folder_stack: Vec<String> = Vec::new();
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
            if let Some(name) = pending_folder.take() {
                folder_stack.push(name);
            }
            idx = pos + 3;
            continue;
        } else if tail.starts_with("</dl>") {
            folder_stack.pop();
            idx = pos + 5;
            continue;
        } else if tail.starts_with("<a ") {
            if let Some(end_tag) = tail.find("</a>") {
                let chunk = &html[pos..pos + end_tag];
                let chunk_lower = &lower[pos..pos + end_tag];
                if let Some(href_pos) = chunk_lower.find("href=\"") {
                    let after_href = &chunk[href_pos + 6..];
                    if let Some(quote_end) = after_href.find('"') {
                        let url = decode_html_entities(after_href[..quote_end].trim());
                        let title = chunk
                            .find('>')
                            .map(|gt| decode_html_entities(chunk[gt + 1..].trim()))
                            .unwrap_or_else(|| url.clone());
                        if url.starts_with("http://") || url.starts_with("https://") {
                            let folder = folder_stack
                                .last()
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
    s.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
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

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir2);
    }
}
