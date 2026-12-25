use std::collections::HashSet;

const MAX_SQLITE_PAGES_VISITED: usize = 200_000;
const MAX_SQLITE_PAYLOAD_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone)]
pub(super) enum SqlValue {
    Null,
    Int(i64),
    Float(f64),
    Text(String),
    Blob,
}

impl SqlValue {
    pub(super) fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub(super) fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            Self::Float(f) if f.is_finite() => Some(*f as i64),
            _ => None,
        }
    }
}

pub(super) struct SqliteReader<'a> {
    data: &'a [u8],
    page_size: usize,
    usable_size: usize,
}

impl<'a> SqliteReader<'a> {
    pub(super) fn new(data: &'a [u8]) -> Result<Self, String> {
        const MAGIC: &[u8; 16] = b"SQLite format 3\0";
        let header = data
            .get(..100)
            .ok_or_else(|| "SQLite file smaller than 100-byte header".to_string())?;
        if &header[..16] != MAGIC {
            return Err("Invalid SQLite3 magic header".into());
        }
        let raw_ps = u16::from_be_bytes([header[16], header[17]]);
        let page_size = if raw_ps == 1 { 65_536 } else { raw_ps as usize };
        if !(512..=65_536).contains(&page_size) || !page_size.is_power_of_two() {
            return Err(format!("Unsupported SQLite page size: {page_size}"));
        }
        let reserved = header[20] as usize;
        let usable_size = page_size.saturating_sub(reserved);
        if usable_size < 480 {
            return Err("Invalid SQLite usable page size".into());
        }
        Ok(Self {
            data,
            page_size,
            usable_size,
        })
    }

    fn page(&self, page_num: u32) -> Option<&'a [u8]> {
        if page_num == 0 {
            return None;
        }
        let start = (page_num as usize)
            .checked_sub(1)?
            .checked_mul(self.page_size)?;
        let end = start.checked_add(self.page_size)?;
        self.data.get(start..end)
    }

    fn collect_table_leaf_pages(&self, root_page: u32) -> Vec<u32> {
        let mut leaves = Vec::new();
        let mut stack = vec![root_page];
        let mut visited = HashSet::new();

        while let Some(page_num) = stack.pop() {
            if visited.len() >= MAX_SQLITE_PAGES_VISITED || !visited.insert(page_num) {
                continue;
            }
            let Some(page) = self.page(page_num) else {
                continue;
            };
            let hdr_offset = if page_num == 1 { 100 } else { 0 };
            let Some(&page_type) = page.get(hdr_offset) else {
                continue;
            };
            let cell_count = match (page.get(hdr_offset + 3), page.get(hdr_offset + 4)) {
                (Some(&hi), Some(&lo)) => u16::from_be_bytes([hi, lo]) as usize,
                _ => continue,
            };

            match page_type {
                0x0d => {
                    leaves.push(page_num);
                }
                0x05 => {
                    let right_child = page
                        .get(hdr_offset + 8..hdr_offset + 12)
                        .and_then(|b| <[u8; 4]>::try_from(b).ok())
                        .map(u32::from_be_bytes);
                    if let Some(rc) = right_child {
                        if rc != 0 {
                            stack.push(rc);
                        }
                    }
                    let ptr_base = hdr_offset + 12;
                    for i in (0..cell_count).rev() {
                        let ptr_off = ptr_base.saturating_add(i.saturating_mul(2));
                        let Some(ptr_bytes) = page.get(ptr_off..ptr_off + 2) else {
                            break;
                        };
                        let cell_off = u16::from_be_bytes([ptr_bytes[0], ptr_bytes[1]]) as usize;
                        if let Some(child_bytes) = page.get(cell_off..cell_off + 4) {
                            let left_child = u32::from_be_bytes([
                                child_bytes[0],
                                child_bytes[1],
                                child_bytes[2],
                                child_bytes[3],
                            ]);
                            if left_child != 0 {
                                stack.push(left_child);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        leaves
    }

    pub(super) fn count_rows(&self, root_page: u32) -> usize {
        let mut total = 0usize;
        for leaf_num in self.collect_table_leaf_pages(root_page) {
            let Some(page) = self.page(leaf_num) else {
                continue;
            };
            let hdr_offset = if leaf_num == 1 { 100 } else { 0 };
            if let (Some(&hi), Some(&lo)) = (page.get(hdr_offset + 3), page.get(hdr_offset + 4)) {
                total = total.saturating_add(u16::from_be_bytes([hi, lo]) as usize);
            }
        }
        total
    }

    pub(super) fn scan_table_records<F>(&self, root_page: u32, mut on_row: F)
    where
        F: FnMut(Vec<SqlValue>) -> bool,
    {
        for leaf_num in self.collect_table_leaf_pages(root_page) {
            let Some(page) = self.page(leaf_num) else {
                continue;
            };
            let hdr_offset = if leaf_num == 1 { 100 } else { 0 };
            let cell_count = match (page.get(hdr_offset + 3), page.get(hdr_offset + 4)) {
                (Some(&hi), Some(&lo)) => u16::from_be_bytes([hi, lo]) as usize,
                _ => continue,
            };
            let ptr_base = hdr_offset + 8;

            for i in 0..cell_count {
                let ptr_off = ptr_base.saturating_add(i.saturating_mul(2));
                let Some(ptr_bytes) = page.get(ptr_off..ptr_off + 2) else {
                    break;
                };
                let cell_off = u16::from_be_bytes([ptr_bytes[0], ptr_bytes[1]]) as usize;
                let Some(payload) = self.read_leaf_cell_payload(page, cell_off) else {
                    continue;
                };
                if let Some(cols) = decode_sqlite_record(&payload) {
                    if !on_row(cols) {
                        return;
                    }
                }
            }
        }
    }

    fn read_leaf_cell_payload(&self, page: &[u8], cell_off: usize) -> Option<Vec<u8>> {
        let (payload_len_u64, adv1) = read_sqlite_varint(page, cell_off)?;
        let (_rowid, adv2) = read_sqlite_varint(page, cell_off.checked_add(adv1)?)?;
        let payload_start = cell_off.checked_add(adv1)?.checked_add(adv2)?;

        let payload_len = usize::try_from(payload_len_u64).ok()?;
        if payload_len > MAX_SQLITE_PAYLOAD_BYTES {
            return None;
        }

        let u = self.usable_size;
        let x = u.checked_sub(35)?;
        if payload_len <= x {
            let slice = page.get(payload_start..payload_start.checked_add(payload_len)?)?;
            return Some(slice.to_vec());
        }

        let m = (u.checked_sub(12)? * 32 / 255).checked_sub(23)?;
        let denom = u.checked_sub(4)?.max(1);
        let k = m + (payload_len.checked_sub(m)? % denom);
        let local_len = if k <= x { k } else { m };

        let local_end = payload_start.checked_add(local_len)?;
        let local_slice = page.get(payload_start..local_end)?;
        let mut out = Vec::with_capacity(payload_len);
        out.extend_from_slice(local_slice);

        let ovf_ptr_bytes = page.get(local_end..local_end.checked_add(4)?)?;
        let mut next_page = u32::from_be_bytes([
            ovf_ptr_bytes[0],
            ovf_ptr_bytes[1],
            ovf_ptr_bytes[2],
            ovf_ptr_bytes[3],
        ]);

        let mut hops = 0usize;
        let max_hops = (payload_len / denom) + 4;
        while out.len() < payload_len && next_page != 0 && hops < max_hops {
            hops += 1;
            let ovf_page = self.page(next_page)?;
            let next_bytes = ovf_page.get(..4)?;
            next_page =
                u32::from_be_bytes([next_bytes[0], next_bytes[1], next_bytes[2], next_bytes[3]]);
            let remaining = payload_len - out.len();
            let chunk_len = remaining.min(denom);
            let chunk = ovf_page.get(4..4 + chunk_len)?;
            out.extend_from_slice(chunk);
        }

        if out.len() == payload_len {
            Some(out)
        } else {
            None
        }
    }

    pub(super) fn find_table_schema(&self, table_name: &str) -> Option<(u32, Vec<String>)> {
        let mut found: Option<(u32, Vec<String>)> = None;
        self.scan_table_records(1, |cols| {
            let kind = cols.first().and_then(SqlValue::as_str).unwrap_or("");
            let name = cols.get(1).and_then(SqlValue::as_str).unwrap_or("");
            if kind.eq_ignore_ascii_case("table") && name.eq_ignore_ascii_case(table_name) {
                if let (Some(root_i64), Some(sql)) = (
                    cols.get(3).and_then(SqlValue::as_i64),
                    cols.get(4).and_then(SqlValue::as_str),
                ) {
                    if let Ok(root_u32) = u32::try_from(root_i64) {
                        if root_u32 > 0 {
                            found = Some((root_u32, parse_create_table_columns(sql)));
                            return false;
                        }
                    }
                }
            }
            true
        });
        found
    }
}

fn read_sqlite_varint(buf: &[u8], start: usize) -> Option<(u64, usize)> {
    let mut val: u64 = 0;
    for idx in 0..9 {
        let &byte = buf.get(start.checked_add(idx)?)?;
        if idx == 8 {
            val = (val << 8) | u64::from(byte);
            return Some((val, 9));
        }
        val = (val << 7) | u64::from(byte & 0x7f);
        if (byte & 0x80) == 0 {
            return Some((val, idx + 1));
        }
    }
    None
}

fn decode_sqlite_record(payload: &[u8]) -> Option<Vec<SqlValue>> {
    let (hdr_len_u64, first_adv) = read_sqlite_varint(payload, 0)?;
    let hdr_len = usize::try_from(hdr_len_u64).ok()?;
    if hdr_len < first_adv || hdr_len > payload.len() {
        return None;
    }

    let mut serial_types = Vec::new();
    let mut hdr_pos = first_adv;
    while hdr_pos < hdr_len {
        let (st, adv) = read_sqlite_varint(payload, hdr_pos)?;
        serial_types.push(st);
        hdr_pos = hdr_pos.checked_add(adv)?;
    }
    if hdr_pos != hdr_len {
        return None;
    }

    let mut body_pos = hdr_len;
    let mut values = Vec::with_capacity(serial_types.len());

    for st in serial_types {
        match st {
            0 | 10 | 11 => values.push(SqlValue::Null),
            1 => {
                let &b = payload.get(body_pos)?;
                body_pos += 1;
                values.push(SqlValue::Int(i64::from(b as i8)));
            }
            2 => {
                let b = payload.get(body_pos..body_pos + 2)?;
                body_pos += 2;
                values.push(SqlValue::Int(i64::from(i16::from_be_bytes([b[0], b[1]]))));
            }
            3 => {
                let b = payload.get(body_pos..body_pos + 3)?;
                body_pos += 3;
                let sign = if (b[0] & 0x80) != 0 { 0xff } else { 0x00 };
                values.push(SqlValue::Int(i64::from(i32::from_be_bytes([
                    sign, b[0], b[1], b[2],
                ]))));
            }
            4 => {
                let b = payload.get(body_pos..body_pos + 4)?;
                body_pos += 4;
                values.push(SqlValue::Int(i64::from(i32::from_be_bytes([
                    b[0], b[1], b[2], b[3],
                ]))));
            }
            5 => {
                let b = payload.get(body_pos..body_pos + 6)?;
                body_pos += 6;
                let sign = if (b[0] & 0x80) != 0 { 0xff } else { 0x00 };
                values.push(SqlValue::Int(i64::from_be_bytes([
                    sign, sign, b[0], b[1], b[2], b[3], b[4], b[5],
                ])));
            }
            6 => {
                let b = payload.get(body_pos..body_pos + 8)?;
                body_pos += 8;
                values.push(SqlValue::Int(i64::from_be_bytes([
                    b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
                ])));
            }
            7 => {
                let b = payload.get(body_pos..body_pos + 8)?;
                body_pos += 8;
                values.push(SqlValue::Float(f64::from_be_bytes([
                    b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
                ])));
            }
            8 => values.push(SqlValue::Int(0)),
            9 => values.push(SqlValue::Int(1)),
            n if n >= 12 => {
                let len = usize::try_from((n - 12) / 2).ok()?;
                let end = body_pos.checked_add(len)?;
                let slice = payload.get(body_pos..end)?;
                body_pos = end;
                if n % 2 == 1 {
                    values.push(SqlValue::Text(String::from_utf8_lossy(slice).into_owned()));
                } else {
                    values.push(SqlValue::Blob);
                }
            }
            _ => return None,
        }
    }

    Some(values)
}

fn strip_sql_comments(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len());
    let bytes = sql.as_bytes();
    let mut i = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut in_backtick = false;
    let mut in_bracket = false;

    while i < bytes.len() {
        let b = bytes[i];
        if !in_single && !in_double && !in_backtick && !in_bracket {
            if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
                i += 2;
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                out.push(' ');
                continue;
            }
            if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
                out.push(' ');
                continue;
            }
        }

        let ch = sql[i..].chars().next().unwrap_or('\0');
        match ch {
            '\'' if !in_double && !in_backtick && !in_bracket => in_single = !in_single,
            '"' if !in_single && !in_backtick && !in_bracket => in_double = !in_double,
            '`' if !in_single && !in_double && !in_bracket => in_backtick = !in_backtick,
            '[' if !in_single && !in_double && !in_backtick => in_bracket = true,
            ']' if in_bracket => in_bracket = false,
            _ => {}
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn starts_with_sql_constraint(upper: &str) -> bool {
    let has_word_boundary = |rest: &str| {
        !rest
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    for kw in ["UNIQUE", "CHECK", "CONSTRAINT"] {
        if let Some(rest) = upper.strip_prefix(kw) {
            if has_word_boundary(rest) {
                return true;
            }
        }
    }
    for first_kw in ["PRIMARY", "FOREIGN"] {
        if let Some(after_first) = upper.strip_prefix(first_kw) {
            let trimmed = after_first.trim_start();
            if trimmed.len() < after_first.len() {
                if let Some(after_key) = trimmed.strip_prefix("KEY") {
                    if has_word_boundary(after_key) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

pub(super) fn parse_create_table_columns(sql: &str) -> Vec<String> {
    let cleaned_sql = strip_sql_comments(sql);
    let Some(open_idx) = cleaned_sql.find('(') else {
        return Vec::new();
    };
    let Some(close_idx) = cleaned_sql.rfind(')') else {
        return Vec::new();
    };
    if close_idx <= open_idx {
        return Vec::new();
    }

    let body = &cleaned_sql[open_idx + 1..close_idx];
    let mut defs = Vec::new();
    let mut depth = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut in_backtick = false;
    let mut in_bracket = false;
    let mut start = 0usize;

    for (idx, ch) in body.char_indices() {
        match ch {
            '\'' if !in_double && !in_backtick && !in_bracket => in_single = !in_single,
            '"' if !in_single && !in_backtick && !in_bracket => in_double = !in_double,
            '`' if !in_single && !in_double && !in_bracket => in_backtick = !in_backtick,
            '[' if !in_single && !in_double && !in_backtick => in_bracket = true,
            ']' if in_bracket => in_bracket = false,
            '(' if !in_single && !in_double && !in_backtick && !in_bracket => depth += 1,
            ')' if !in_single && !in_double && !in_backtick && !in_bracket => {
                depth = depth.saturating_sub(1)
            }
            ',' if depth == 0 && !in_single && !in_double && !in_backtick && !in_bracket => {
                defs.push(body[start..idx].trim());
                start = idx + 1;
            }
            _ => {}
        }
    }
    if start <= body.len() {
        defs.push(body[start..].trim());
    }

    let mut cols = Vec::new();
    for def in defs {
        if def.is_empty() {
            continue;
        }
        let upper = def.to_ascii_uppercase();
        if starts_with_sql_constraint(&upper) {
            continue;
        }
        let token = if let Some(rest) = def.strip_prefix('"') {
            rest.split('"').next().unwrap_or("")
        } else if let Some(rest) = def.strip_prefix('`') {
            rest.split('`').next().unwrap_or("")
        } else if let Some(rest) = def.strip_prefix('[') {
            rest.split(']').next().unwrap_or("")
        } else {
            def.split_whitespace().next().unwrap_or("")
        };
        if !token.is_empty() {
            cols.push(token.to_ascii_lowercase());
        }
    }
    cols
}
