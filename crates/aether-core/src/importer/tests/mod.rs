mod browsers;
mod parsers;

use crate::importer::sqlite_reader::SqlValue;

fn encode_sqlite_varint(mut v: u64) -> Vec<u8> {
    if v == 0 {
        return vec![0];
    }
    let mut bytes = Vec::new();
    while v > 0 {
        bytes.push((v & 0x7f) as u8);
        v >>= 7;
    }
    bytes.reverse();
    for i in 0..bytes.len() - 1 {
        bytes[i] |= 0x80;
    }
    bytes
}

fn encode_sqlite_record(cols: &[SqlValue]) -> Vec<u8> {
    let mut header_types = Vec::new();
    let mut body = Vec::new();
    for col in cols {
        match col {
            SqlValue::Null => header_types.extend(encode_sqlite_varint(0)),
            SqlValue::Int(0) => header_types.extend(encode_sqlite_varint(8)),
            SqlValue::Int(1) => header_types.extend(encode_sqlite_varint(9)),
            SqlValue::Int(n) => {
                header_types.extend(encode_sqlite_varint(6));
                body.extend_from_slice(&n.to_be_bytes());
            }
            SqlValue::Float(f) => {
                header_types.extend(encode_sqlite_varint(7));
                body.extend_from_slice(&f.to_be_bytes());
            }
            SqlValue::Text(s) => {
                let st = (s.len() as u64) * 2 + 13;
                header_types.extend(encode_sqlite_varint(st));
                body.extend_from_slice(s.as_bytes());
            }
            SqlValue::Blob => {
                header_types.extend(encode_sqlite_varint(12));
            }
        }
    }
    // Header length varint (assume < 127 bytes for test fixture)
    let mut hdr_len = 1 + header_types.len();
    if hdr_len >= 128 {
        hdr_len += 1;
    }
    let mut out = encode_sqlite_varint(hdr_len as u64);
    out.extend(header_types);
    out.extend(body);
    out
}

fn write_leaf_table_page(page: &mut [u8], is_page_one: bool, rows: &[(u64, Vec<u8>)]) {
    let hdr_off = if is_page_one { 100 } else { 0 };
    page[hdr_off] = 0x0d; // leaf table B-tree
    page[hdr_off + 3..hdr_off + 5].copy_from_slice(&(rows.len() as u16).to_be_bytes());

    let mut content_cursor = page.len();
    let ptr_base = hdr_off + 8;

    for (i, (rowid, payload)) in rows.iter().enumerate() {
        let mut cell = Vec::new();
        cell.extend(encode_sqlite_varint(payload.len() as u64));
        cell.extend(encode_sqlite_varint(*rowid));
        cell.extend_from_slice(payload);

        content_cursor -= cell.len();
        page[content_cursor..content_cursor + cell.len()].copy_from_slice(&cell);
        let ptr_off = ptr_base + i * 2;
        page[ptr_off..ptr_off + 2].copy_from_slice(&(content_cursor as u16).to_be_bytes());
    }
    page[hdr_off + 5..hdr_off + 7].copy_from_slice(&(content_cursor as u16).to_be_bytes());
}

pub(super) fn build_minimal_sqlite_fixture(
    table_name: &str,
    create_sql: &str,
    table_rows: Vec<(u64, Vec<SqlValue>)>,
) -> Vec<u8> {
    let page_size = 4096usize;
    let mut db = vec![0u8; page_size * 2];

    // Page 1 header
    db[..16].copy_from_slice(b"SQLite format 3\0");
    db[16..18].copy_from_slice(&(page_size as u16).to_be_bytes());
    db[18] = 1;
    db[19] = 1;
    db[56..60].copy_from_slice(&1u32.to_be_bytes()); // UTF-8

    let schema_payload = encode_sqlite_record(&[
        SqlValue::Text("table".into()),
        SqlValue::Text(table_name.into()),
        SqlValue::Text(table_name.into()),
        SqlValue::Int(2),
        SqlValue::Text(create_sql.into()),
    ]);
    write_leaf_table_page(&mut db[..page_size], true, &[(1, schema_payload)]);

    let encoded_rows: Vec<(u64, Vec<u8>)> = table_rows
        .into_iter()
        .map(|(id, cols)| (id, encode_sqlite_record(&cols)))
        .collect();
    write_leaf_table_page(&mut db[page_size..page_size * 2], false, &encoded_rows);

    db
}
