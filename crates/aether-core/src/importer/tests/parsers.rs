use crate::importer::firefox::{decompress_mozlz4, MOZLZ4_MAGIC};
use crate::importer::passwords::MAX_CSV_BYTES;
use crate::importer::sqlite_reader::parse_create_table_columns;
use crate::importer::sqlite_temp::{copy_file_shared, TempDbCopy};
use crate::importer::{
    parse_arc_storable_sidebar_json, parse_ardia_export_json, parse_chromium_bookmarks_json,
    parse_compass_export_json, parse_passwords_csv, parse_passwords_import,
    parse_zen_containers_json, parse_zen_workspaces_json,
};
use std::fs;
use uuid::Uuid;

#[test]
fn parse_passwords_csv_supports_chrome_firefox_bitwarden_and_rfc4180_quoting() {
    // Chrome / Edge / Brave with quoted commas, escaped quotes, embedded newlines, and UTF-8 BOM
    let chrome_csv = "\u{FEFF}name,url,username,password,note\r\n\
        \"GitHub, Inc.\",https://github.com/login,alice,\"p@ss\"\"word\",line1\r\n\
        \"Docs\",https://docs.example.com,bob,hunter2,\"multi\nline, note\"\r\n\
        EmptyPass,https://skip.example,carol,,ignored\r\n";

    let parsed = parse_passwords_csv(chrome_csv).unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].title, "GitHub, Inc.");
    assert_eq!(parsed[0].origin, "https://github.com/login");
    assert_eq!(parsed[0].username, "alice");
    assert_eq!(parsed[0].password, "p@ss\"word");
    assert_eq!(parsed[0].notes.as_deref(), Some("line1"));
    assert_eq!(parsed[1].notes.as_deref(), Some("multi\nline, note"));

    // Firefox export (no name column -> fallback from origin host)
    let firefox_csv = "url,username,password,httpRealm,formActionOrigin,guid\n\
        https://news.ycombinator.com,pg,yc123,,,{1}\n";
    let ff = parse_passwords_csv(firefox_csv).unwrap();
    assert_eq!(ff.len(), 1);
    assert_eq!(ff[0].title, "news.ycombinator.com");
    assert_eq!(ff[0].origin, "https://news.ycombinator.com");
    assert_eq!(ff[0].username, "pg");
    assert_eq!(ff[0].password, "yc123");

    // Bitwarden export (including login_totp)
    let bitwarden_csv = "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n\
        Work,0,login,Jira,team login,,0,https://jira.example.com,dev@ex.com,bw-pass!,otpauth://totp/Jira:dev?secret=JBSWY3DPEHPK3PXP\n\
        ,0,note,Secure Note,only a note,,0,,,,\n";
    let bw = parse_passwords_csv(bitwarden_csv).unwrap();
    assert_eq!(bw.len(), 1);
    assert_eq!(bw[0].title, "Jira");
    assert_eq!(bw[0].origin, "https://jira.example.com");
    assert_eq!(bw[0].username, "dev@ex.com");
    assert_eq!(bw[0].password, "bw-pass!");
    assert_eq!(bw[0].notes.as_deref(), Some("team login"));
    assert_eq!(
        bw[0].totp_secret.as_deref(),
        Some("otpauth://totp/Jira:dev?secret=JBSWY3DPEHPK3PXP")
    );

    // Invalid CSV cases return clean Err instead of panicking
    assert!(parse_passwords_csv("").is_err());
    assert!(parse_passwords_csv("url,username\nhttps://a.com,u\n").is_err());
    assert!(
        parse_passwords_csv("name,url,username,password\n\"unterminated,https://a.com,u,p")
            .is_err()
    );
}

#[test]
fn deeply_nested_bookmarks_and_unsafe_urls_are_handled_safely() {
    let mut nested = r#"{"type":"url","name":"Deep","url":"https://deep.example/"}"#.to_string();
    for _ in 0..50 {
        nested = format!(r#"{{"type":"folder","name":"F","children":[{nested}]}}"#);
    }
    let doc = format!(
        r#"{{"roots":{{"bookmark_bar":{{"type":"folder","name":"Bar","children":[{nested},{{"type":"url","name":"BadJs","url":"javascript:alert(1)"}},{{"type":"url","name":"BadCtrl","url":"https://evil.example/\nfoo"}},{{"type":"url","name":"Good","url":"https://good.example/"}}]}}}}}}"#
    );
    let bms = parse_chromium_bookmarks_json(&doc).unwrap();
    assert_eq!(bms.len(), 1);
    assert_eq!(bms[0].url, "https://good.example/");

    // Extreme nesting (> serde_json 128 limit) returns Err cleanly instead of panicking
    let mut extreme = r#"{"type":"url","name":"Deep","url":"https://deep.example/"}"#.to_string();
    for _ in 0..160 {
        extreme = format!(r#"{{"type":"folder","name":"F","children":[{extreme}]}}"#);
    }
    let extreme_doc = format!(
        r#"{{"roots":{{"bookmark_bar":{{"type":"folder","name":"Bar","children":[{extreme}]}}}}}}"#
    );
    assert!(parse_chromium_bookmarks_json(&extreme_doc).is_err());
}

#[test]
fn sqlite_column_parser_strips_comments_and_temp_copy_enforces_size_limit() {
    let sql = "CREATE TABLE urls(\n\
        -- id column, with (parens) and commas,\n\
        id INTEGER PRIMARY KEY,\n\
        /* block comment, with comma (and) parens */ url LONGVARCHAR DEFAULT 'a--b/*c*/',\n\
        title /* inline */ LONGVARCHAR,\n\
        visit_count INTEGER DEFAULT 0\n\
    )";
    let cols = parse_create_table_columns(sql);
    assert_eq!(cols, vec!["id", "url", "title", "visit_count"]);

    let tmp = std::env::temp_dir().join(format!("aether-db-cap-{}", Uuid::new_v4()));
    fs::create_dir_all(&tmp).unwrap();
    let big_db = tmp.join("History");
    fs::write(&big_db, vec![0u8; 256]).unwrap();
    let err = TempDbCopy::copy_from_bounded(&big_db, 100)
        .err()
        .expect("oversized DB must fail before copying");
    assert!(err.contains("exceeds maximum"));
    let _ = fs::remove_dir_all(&tmp);

    let oversized_csv = "a".repeat(MAX_CSV_BYTES + 1);
    let csv_err = parse_passwords_csv(&oversized_csv).unwrap_err();
    assert!(csv_err.contains("exceeds maximum"));

    let dangerous_csv = "name,url,username,password\n\
        BadJS,javascript:alert(1),u,p1\n\
        BadJSSlash,javascript://example.com/%0aalert(1),u,p2\n\
        BadJSNum,javascript:123,u,p2b\n\
        BadVb,vbscript:123,u,p2c\n\
        BadData,data:text/html,u,p3\n\
        BadDataNum,data:123/abc,u,p3b\n\
        BadFile,file:///etc/passwd,u,p4\n\
        BadAbout,about:123,u,p4b\n\
        BadBlob,blob:123,u,p4c\n\
        BadMailto,mailto:123,u,p4d\n\
        BadTel,tel:123456,u,p4e\n\
        Good,https://good.example,u,p5\n\
        GoodPort,localhost:3000/login,u,p6\n";
    let safe_parsed = parse_passwords_csv(dangerous_csv).unwrap();
    assert_eq!(safe_parsed.len(), 2);
    assert_eq!(safe_parsed[0].origin, "https://good.example");
    assert_eq!(safe_parsed[1].origin, "localhost:3000/login");

    // Word-boundary constraint check: columns named unique_id, check_flag, constraint_ver
    // must NOT be skipped, while table constraints UNIQUE/CHECK/CONSTRAINT/PRIMARY KEY/FOREIGN KEY ARE skipped.
    let boundary_sql = "CREATE TABLE logins(\n\
        id INTEGER PRIMARY KEY,\n\
        unique_id TEXT,\n\
        check_flag INTEGER,\n\
        constraint_ver INTEGER,\n\
        primary_key_name TEXT,\n\
        UNIQUE(unique_id),\n\
        CHECK(check_flag >= 0),\n\
        CONSTRAINT pk_id PRIMARY KEY (id),\n\
        FOREIGN KEY(id) REFERENCES other(id)\n\
    )";
    assert_eq!(
        parse_create_table_columns(boundary_sql),
        vec![
            "id",
            "unique_id",
            "check_flag",
            "constraint_ver",
            "primary_key_name"
        ]
    );

    // Bracket-quoted column names containing commas or parens must stay intact
    let bracket_sql = "CREATE TABLE t([col,with,comma] TEXT, [other(1)] INTEGER, url TEXT)";
    assert_eq!(
        parse_create_table_columns(bracket_sql),
        vec!["col,with,comma", "other(1)", "url"]
    );

    // Crafted mozLz4 header claiming 64 MiB uncompressed with empty body errors cleanly without OOM
    let mut crafted_lz4 = Vec::new();
    crafted_lz4.extend_from_slice(MOZLZ4_MAGIC);
    crafted_lz4.extend_from_slice(&(64 * 1024 * 1024u32).to_le_bytes());
    assert!(decompress_mozlz4(&crafted_lz4).is_err());

    // copy_file_shared removes partial destination file if source is missing/fails
    let partial_dir = std::env::temp_dir().join(format!("aether-partial-copy-{}", Uuid::new_v4()));
    fs::create_dir_all(&partial_dir).unwrap();
    let dst = partial_dir.join("dest.db");
    assert!(copy_file_shared(&partial_dir.join("nonexistent.db"), &dst).is_err());
    assert!(!dst.exists());
    let _ = fs::remove_dir_all(&partial_dir);
}

#[test]
fn universal_importers_zen_arc_ardia_compass_and_password_managers() {
    let zen_containers = r#"{
        "identities": [
            { "userContextId": 1, "name": "Work", "icon": "briefcase", "color": "blue", "public": true },
            { "userContextId": 2, "name": "Internal", "icon": "circle", "color": "red", "public": false }
        ]
    }"#;
    let containers = parse_zen_containers_json(zen_containers).unwrap();
    assert_eq!(containers.len(), 1);
    assert_eq!(containers[0].name, "Work");

    let zen_ws = r#"{
        "workspaces": [
            { "uuid": "w1", "name": "Engineering", "containerTabId": 1 }
        ]
    }"#;
    let workspaces = parse_zen_workspaces_json(zen_ws, &containers).unwrap();
    assert_eq!(workspaces.len(), 1);
    assert_eq!(workspaces[0].id, "zen-w1");
    assert_eq!(workspaces[0].icon, "briefcase");

    let arc_json = r#"{
        "sidebar": {
            "containers": [{
                "spaces": [{ "id": "sp1", "title": "Research", "customInfo": { "iconType": { "icon": "book" } } }],
                "items": [
                    { "id": "folder1", "title": "Papers", "parentID": null, "childrenIds": ["tab1", "tab2"] },
                    { "id": "tab1", "parentID": "folder1", "data": { "tab": { "savedTitle": "arXiv", "savedURL": "https://arxiv.org" } } },
                    { "id": "tab2", "parentID": "folder1", "data": { "tab": { "savedTitle": "Bad", "savedURL": "javascript:alert(1)" } } }
                ]
            }]
        }
    }"#;
    let arc = parse_arc_storable_sidebar_json(arc_json).unwrap();
    assert_eq!(arc.workspaces.len(), 1);
    assert_eq!(arc.workspaces[0].name, "Research");
    assert_eq!(arc.tab_folders.len(), 1);
    assert_eq!(arc.bookmarks.len(), 1);
    assert_eq!(arc.bookmarks[0].url, "https://arxiv.org");
    assert_eq!(arc.bookmarks[0].folder, "Papers");

    let ardia_json = r#"{
        "spaces": [{ "id": "dev", "name": "Dev" }],
        "bookmarks": [{ "title": "Aether", "url": "https://aether.example", "folder": "Pinned" }]
    }"#;
    let ardia = parse_ardia_export_json(ardia_json).unwrap();
    assert_eq!(ardia.workspaces.len(), 1);
    assert_eq!(ardia.bookmarks.len(), 1);

    let compass_json = r#"{
        "spaces": [{ "id": "c1", "name": "Reading" }],
        "pinnedTabs": [{ "title": "LWN", "url": "https://lwn.net" }]
    }"#;
    let compass = parse_compass_export_json(compass_json).unwrap();
    assert_eq!(compass.workspaces.len(), 1);
    assert_eq!(compass.bookmarks.len(), 1);

    let bw_json = r#"{
        "encrypted": false,
        "items": [{
            "name": "GitHub",
            "notes": "work",
            "login": {
                "username": "alice",
                "password": "bw-json-password",
                "totp": "JBSWY3DPEHPK3PXP",
                "uris": [{ "uri": "https://github.com" }]
            }
        }]
    }"#;
    let bw_creds = parse_passwords_import(bw_json).unwrap();
    assert_eq!(bw_creds.len(), 1);
    assert_eq!(bw_creds[0].totp_secret.as_deref(), Some("JBSWY3DPEHPK3PXP"));

    let onepass_json = r#"{
        "accounts": [{
            "vaults": [{
                "items": [{
                    "overview": { "title": "Linear", "url": "https://linear.app" },
                    "details": {
                        "loginFields": [
                            { "designation": "username", "value": "bob@ex.com" },
                            { "designation": "password", "value": "1p-secret" }
                        ],
                        "notesPlain": "team"
                    }
                }]
            }]
        }]
    }"#;
    let op_creds = parse_passwords_import(onepass_json).unwrap();
    assert_eq!(op_creds.len(), 1);
    assert_eq!(op_creds[0].origin, "https://linear.app");
    assert_eq!(op_creds[0].password, "1p-secret");

    let keepass_csv = "\"Account\",\"Login Name\",\"Password\",\"Web Site\",\"Comments\"\n\
        \"Router\",\"admin\",\"kp-pass\",\"https://router.example\",\"home\"";
    let kp_csv_creds = parse_passwords_import(keepass_csv).unwrap();
    assert_eq!(kp_csv_creds.len(), 1);
    assert_eq!(kp_csv_creds[0].username, "admin");

    let keepass_json = r#"{"root":{"groups":[{"entries":[{"title":"SSH","username":"root","password":"kp-json-pass","url":"https://ssh.example"}]}]}}"#;
    let kp_json_creds = parse_passwords_import(keepass_json).unwrap();
    assert_eq!(kp_json_creds.len(), 1);
    assert_eq!(kp_json_creds[0].password, "kp-json-pass");
}
