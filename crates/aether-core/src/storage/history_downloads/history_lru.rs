use crate::models::HistoryEntry;
use std::collections::HashMap;
use std::sync::Arc;

pub(super) fn matches_workspace(entry_ws: Option<&str>, target_ws: &str) -> bool {
    entry_ws == Some(target_ws) || (target_ws == "ws-default" && entry_ws.is_none())
}

fn history_index_key(normalized_ws: &str, url: &str) -> String {
    let mut key = String::with_capacity(normalized_ws.len() + 1 + url.len());
    key.push_str(normalized_ws);
    key.push('\0');
    key.push_str(url);
    key
}

struct HistoryNode {
    entry: Arc<HistoryEntry>,
    prev: Option<usize>,
    next: Option<usize>,
}

/// O(1) recency-ordered history container backed by an arena doubly-linked list + `HashMap` index.
///
/// - New front insertions, capacity evictions, deep revisits (move-to-front), and in-place
///   title/favicon updates all run in strictly O(1) without shifting 5,000 entries.
/// - Storing entries in `Arc<HistoryEntry>` lets background JSON persistence snapshot the list
///   via cheap reference-count increments instead of deep-cloning 5,000 entries on the UI thread.
pub(crate) struct HistoryLru {
    nodes: Vec<Option<HistoryNode>>,
    free_slots: Vec<usize>,
    head: Option<usize>,
    tail: Option<usize>,
    len: usize,
    index: HashMap<String, usize>,
}

impl HistoryLru {
    pub(crate) fn from_vec(entries: Vec<HistoryEntry>) -> Self {
        let len = entries.len();
        let mut nodes = Vec::with_capacity(len);
        let mut index = HashMap::with_capacity(len);
        for (i, entry) in entries.into_iter().enumerate() {
            let ws = entry.workspace_id.as_deref().unwrap_or("ws-default");
            let key = history_index_key(ws, &entry.url);
            index.entry(key).or_insert(i);
            nodes.push(Some(HistoryNode {
                entry: Arc::new(entry),
                prev: i.checked_sub(1),
                next: if i + 1 < len { Some(i + 1) } else { None },
            }));
        }
        Self {
            nodes,
            free_slots: Vec::new(),
            head: if len > 0 { Some(0) } else { None },
            tail: if len > 0 { Some(len - 1) } else { None },
            len,
            index,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn iter(&self) -> HistoryLruIter<'_> {
        HistoryLruIter {
            nodes: &self.nodes,
            curr: self.head,
        }
    }

    pub(crate) fn ordered_arcs(&self) -> Vec<Arc<HistoryEntry>> {
        let mut out = Vec::with_capacity(self.len);
        let mut curr = self.head;
        while let Some(slot) = curr {
            if let Some(node) = self.nodes[slot].as_ref() {
                out.push(Arc::clone(&node.entry));
                curr = node.next;
            } else {
                break;
            }
        }
        out
    }

    pub(crate) fn to_ordered_vec(&self) -> Vec<HistoryEntry> {
        let mut out = Vec::with_capacity(self.len);
        let mut curr = self.head;
        while let Some(slot) = curr {
            if let Some(node) = self.nodes[slot].as_ref() {
                out.push((*node.entry).clone());
                curr = node.next;
            } else {
                break;
            }
        }
        out
    }

    pub(super) fn get_slot(&self, normalized_ws: &str, url: &str) -> Option<usize> {
        if let Some(head_slot) = self.head {
            if let Some(head_node) = self.nodes[head_slot].as_ref() {
                if head_node.entry.url == url
                    && matches_workspace(head_node.entry.workspace_id.as_deref(), normalized_ws)
                {
                    return Some(head_slot);
                }
            }
        }
        let key = history_index_key(normalized_ws, url);
        let &slot = self.index.get(&key)?;
        self.nodes
            .get(slot)
            .and_then(|opt| opt.as_ref())
            .filter(|n| {
                n.entry.url == url
                    && matches_workspace(n.entry.workspace_id.as_deref(), normalized_ws)
            })
            .map(|_| slot)
    }

    #[cfg(test)]
    pub(super) fn find_pos(&self, normalized_ws: &str, url: &str) -> Option<usize> {
        let target_slot = self.get_slot(normalized_ws, url)?;
        let mut curr = self.head;
        let mut pos = 0usize;
        while let Some(slot) = curr {
            if slot == target_slot {
                return Some(pos);
            }
            curr = self.nodes[slot].as_ref().and_then(|n| n.next);
            pos += 1;
        }
        None
    }

    pub(super) fn get(&self, slot: usize) -> Option<&HistoryEntry> {
        self.nodes
            .get(slot)
            .and_then(|opt| opt.as_ref())
            .map(|n| &*n.entry)
    }

    pub(super) fn get_mut(&mut self, slot: usize) -> Option<&mut HistoryEntry> {
        self.nodes
            .get_mut(slot)
            .and_then(|opt| opt.as_mut())
            .map(|n| Arc::make_mut(&mut n.entry))
    }

    pub(super) fn move_to_front(&mut self, slot: usize) {
        if self.head == Some(slot) {
            return;
        }
        let Some((prev, next)) = self.nodes[slot].as_ref().map(|n| (n.prev, n.next)) else {
            return;
        };
        if let Some(p) = prev {
            if let Some(pn) = self.nodes[p].as_mut() {
                pn.next = next;
            }
        }
        if let Some(n) = next {
            if let Some(nn) = self.nodes[n].as_mut() {
                nn.prev = prev;
            }
        } else {
            self.tail = prev;
        }

        let old_head = self.head;
        if let Some(node) = self.nodes[slot].as_mut() {
            node.prev = None;
            node.next = old_head;
        }
        if let Some(oh) = old_head {
            if let Some(ohn) = self.nodes[oh].as_mut() {
                ohn.prev = Some(slot);
            }
        } else {
            self.tail = Some(slot);
        }
        self.head = Some(slot);
    }

    pub(super) fn pop_back(&mut self) -> Option<Arc<HistoryEntry>> {
        let tail_slot = self.tail?;
        let node = self.nodes[tail_slot].take()?;
        self.tail = node.prev;
        if let Some(prev) = node.prev {
            if let Some(pn) = self.nodes[prev].as_mut() {
                pn.next = None;
            }
        } else {
            self.head = None;
        }
        let ws = node.entry.workspace_id.as_deref().unwrap_or("ws-default");
        let key = history_index_key(ws, &node.entry.url);
        if self.index.get(&key) == Some(&tail_slot) {
            self.index.remove(&key);
        }
        self.free_slots.push(tail_slot);
        self.len -= 1;
        Some(node.entry)
    }

    pub(super) fn push_front(&mut self, entry: HistoryEntry) {
        let ws = entry.workspace_id.as_deref().unwrap_or("ws-default");
        let key = history_index_key(ws, &entry.url);
        let old_head = self.head;
        let node = HistoryNode {
            entry: Arc::new(entry),
            prev: None,
            next: old_head,
        };
        let slot = if let Some(free) = self.free_slots.pop() {
            self.nodes[free] = Some(node);
            free
        } else {
            let idx = self.nodes.len();
            self.nodes.push(Some(node));
            idx
        };
        if let Some(oh) = old_head {
            if let Some(ohn) = self.nodes[oh].as_mut() {
                ohn.prev = Some(slot);
            }
        } else {
            self.tail = Some(slot);
        }
        self.head = Some(slot);
        self.len += 1;
        self.index.insert(key, slot);
    }

    pub(super) fn retain<F: FnMut(&HistoryEntry) -> bool>(&mut self, mut keep: F) -> usize {
        let mut removed = 0usize;
        let mut curr = self.head;
        while let Some(slot) = curr {
            let next = self.nodes[slot].as_ref().and_then(|n| n.next);
            let should_keep = self.nodes[slot].as_ref().is_some_and(|n| keep(&n.entry));
            if !should_keep {
                if let Some(node) = self.nodes[slot].take() {
                    match node.prev {
                        Some(p) => {
                            if let Some(pn) = self.nodes[p].as_mut() {
                                pn.next = node.next;
                            }
                        }
                        None => self.head = node.next,
                    }
                    match node.next {
                        Some(n) => {
                            if let Some(nn) = self.nodes[n].as_mut() {
                                nn.prev = node.prev;
                            }
                        }
                        None => self.tail = node.prev,
                    }
                    let ws = node.entry.workspace_id.as_deref().unwrap_or("ws-default");
                    let key = history_index_key(ws, &node.entry.url);
                    if self.index.get(&key) == Some(&slot) {
                        self.index.remove(&key);
                    }
                    self.free_slots.push(slot);
                    self.len -= 1;
                    removed += 1;
                }
            }
            curr = next;
        }
        if self.len == 0 {
            self.nodes.clear();
            self.free_slots.clear();
            self.index.clear();
        }
        removed
    }
}

pub(crate) struct HistoryLruIter<'a> {
    nodes: &'a [Option<HistoryNode>],
    curr: Option<usize>,
}

impl<'a> Iterator for HistoryLruIter<'a> {
    type Item = &'a HistoryEntry;

    fn next(&mut self) -> Option<Self::Item> {
        let slot = self.curr?;
        let node = self.nodes.get(slot)?.as_ref()?;
        self.curr = node.next;
        Some(&*node.entry)
    }
}

pub(super) struct HistoryArcSnapshot(pub(super) Vec<Arc<HistoryEntry>>);

impl serde::Serialize for HistoryArcSnapshot {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
        for entry in &self.0 {
            seq.serialize_element(&**entry)?;
        }
        seq.end()
    }
}
