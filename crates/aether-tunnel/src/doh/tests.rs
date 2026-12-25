use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tokio::sync::watch;

use super::cache::{
    CnameChainCache, DnsCache, EchConfigCache, EchConfigEntry, MAX_CNAME_CACHE_ENTRIES,
    MAX_ECH_CACHE_ENTRIES,
};
use super::http::{
    base64url_encode_no_pad, decode_chunked_body, inspect_http_framing, IncrementalChunkedTracker,
    MAX_DOH_RESPONSE_BYTES,
};
use super::query::filter_endpoint_ips;
use super::wire::{
    decode_dns_response, decode_dns_response_doh, decode_dns_response_doh_with_cnames,
    decode_https_svcb_response, encode_dns_query, extract_ech_from_svcb_rdata, parse_svcb_rdata,
    validate_ech_config_list, DNS_CLASS_IN, DNS_RECORD_TYPE_A, DNS_RECORD_TYPE_CNAME,
    DNS_RECORD_TYPE_HTTPS, SVCB_PARAM_ALPN, SVCB_PARAM_ECH, SVCB_PARAM_IPV4HINT, SVCB_PARAM_PORT,
};
use super::{DohEndpoint, DohError, DohResolver, InFlightDnsMap, InFlightGuard};

#[test]
fn bootstrap_ips_match_hardcoded_providers_including_google_and_ipv6() {
    let cf = DohEndpoint::from_config("cloudflare", "").unwrap();
    assert_eq!(cf.hostname, "cloudflare-dns.com");
    assert!(cf.bootstrap_ips.contains(&"1.1.1.1".parse().unwrap()));
    assert!(cf.bootstrap_ips.contains(&"1.0.0.1".parse().unwrap()));
    assert!(cf
        .bootstrap_ips
        .contains(&"2606:4700:4700::1111".parse().unwrap()));

    let q9 = DohEndpoint::from_config("quad9", "").unwrap();
    assert_eq!(q9.hostname, "dns.quad9.net");
    assert!(q9.bootstrap_ips.contains(&"9.9.9.9".parse().unwrap()));
    assert!(q9
        .bootstrap_ips
        .contains(&"149.112.112.112".parse().unwrap()));

    let gg = DohEndpoint::from_config("google", "").unwrap();
    assert_eq!(gg.provider_id, "google");
    assert_eq!(gg.hostname, "dns.google");
    assert!(gg.bootstrap_ips.contains(&"8.8.8.8".parse().unwrap()));
    assert!(gg.bootstrap_ips.contains(&"8.8.4.4".parse().unwrap()));
    assert!(gg
        .bootstrap_ips
        .contains(&"2001:4860:4860::8888".parse().unwrap()));

    let mv = DohEndpoint::from_config("mullvad", "").unwrap();
    assert!(mv.bootstrap_ips.contains(&"194.242.2.2".parse().unwrap()));

    let ag = DohEndpoint::from_config("adguard", "").unwrap();
    assert!(ag.bootstrap_ips.contains(&"94.140.14.14".parse().unwrap()));
    assert!(ag.bootstrap_ips.contains(&"94.140.15.15".parse().unwrap()));

    let nd = DohEndpoint::from_config("nextdns", "").unwrap();
    assert!(nd.bootstrap_ips.contains(&"45.90.28.0".parse().unwrap()));
    assert!(nd.bootstrap_ips.contains(&"45.90.30.0".parse().unwrap()));

    assert!(DohEndpoint::from_config("custom", "http://insecure.example/dns-query").is_err());
    let custom =
        DohEndpoint::from_config("custom", "https://doh.example.org/dns-query{?dns}").unwrap();
    assert_eq!(custom.hostname, "doh.example.org");
    assert_eq!(custom.path, "/dns-query");
    assert_eq!(custom.raw_custom_url, "https://doh.example.org/dns-query");
}

#[test]
fn encodes_and_decodes_dns_wire_packets_and_base64url() {
    let query = encode_dns_query("example.com", DNS_RECORD_TYPE_A, 0x1234).unwrap();
    assert_eq!(&query[0..2], &[0x12, 0x34]);
    assert_eq!(&query[2..4], &[0x01, 0x00]); // RD=1
                                             // Question: 7example3com0 + QTYPE(1) + QCLASS(1)
    assert_eq!(&query[12..], b"\x07example\x03com\x00\x00\x01\x00\x01");

    // RFC 4648 base64url no-padding vector
    assert_eq!(base64url_encode_no_pad(b""), "");
    assert_eq!(base64url_encode_no_pad(b"f"), "Zg");
    assert_eq!(base64url_encode_no_pad(b"fo"), "Zm8");
    assert_eq!(base64url_encode_no_pad(b"foo"), "Zm9v");
    assert_eq!(base64url_encode_no_pad(&[0xfb, 0xff]), "-_8");

    // Construct synthetic DNS response reusing the question + compressed A & AAAA answers
    let mut resp = query.clone();
    resp[2] = 0x81; // QR=1, RD=1
    resp[3] = 0x80; // RA=1, RCODE=0
    resp[6..8].copy_from_slice(&2u16.to_be_bytes()); // ANCOUNT = 2

    // Answer 1: pointer to offset 12 (0xC00C), Type A (1), Class IN (1), TTL 120, RDLEN 4, 93.184.216.34
    resp.extend_from_slice(&[0xC0, 0x0C]);
    resp.extend_from_slice(&1u16.to_be_bytes());
    resp.extend_from_slice(&1u16.to_be_bytes());
    resp.extend_from_slice(&120u32.to_be_bytes());
    resp.extend_from_slice(&4u16.to_be_bytes());
    resp.extend_from_slice(&[93, 184, 216, 34]);

    // Answer 2: pointer to offset 12 (0xC00C), Type AAAA (28), Class IN (1), TTL 60, RDLEN 16
    resp.extend_from_slice(&[0xC0, 0x0C]);
    resp.extend_from_slice(&28u16.to_be_bytes());
    resp.extend_from_slice(&1u16.to_be_bytes());
    resp.extend_from_slice(&60u32.to_be_bytes());
    resp.extend_from_slice(&16u16.to_be_bytes());
    let v6: Ipv6Addr = "2606:2800:220:1:248:1893:25c8:1946".parse().unwrap();
    resp.extend_from_slice(&v6.octets());

    let (ips, min_ttl) = decode_dns_response(&resp, Some(0x1234)).unwrap();
    assert_eq!(min_ttl, 60);
    assert_eq!(
        ips,
        vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)), IpAddr::V6(v6),]
    );

    // RFC 8484 ID=0 normalization works via decode_dns_response_doh
    let mut resp_zero_id = resp.clone();
    resp_zero_id[0] = 0;
    resp_zero_id[1] = 0;
    let (ips_zero, _) = decode_dns_response_doh(&resp_zero_id, 0x1234, "example.com").unwrap();
    assert_eq!(ips_zero, ips);
}

#[test]
fn cache_expires_entries_after_ttl_and_provider_switch_flushes() {
    let cache = DnsCache::new();
    let t0 = Instant::now();
    let ip = vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))];
    cache.insert_exact_at("Example.COM.", ip.clone(), Duration::from_secs(10), t0);

    assert_eq!(
        cache.get_at("example.com", t0 + Duration::from_secs(5)),
        Some(ip)
    );
    assert_eq!(
        cache.get_at("example.com", t0 + Duration::from_secs(10)),
        None
    );
    assert_eq!(
        cache.get_at("example.com", t0 + Duration::from_secs(15)),
        None
    );

    let resolver = DohResolver::new("cloudflare", "");
    resolver
        .cache
        .insert("cached.example", vec!["1.2.3.4".parse().unwrap()], 120);
    assert_eq!(resolver.stats_snapshot().cache_entries, 1);
    resolver.update_provider("google", "").unwrap();
    assert_eq!(resolver.provider_id(), "google");
    assert_eq!(resolver.stats_snapshot().cache_entries, 0);
}

#[test]
fn in_flight_guard_removes_entry_on_drop_without_finish() {
    let map: Mutex<InFlightDnsMap> = Mutex::new(HashMap::new());
    {
        let (tx, rx) = watch::channel(None);
        let key = (1, "aborted.example".to_string());
        map.lock().unwrap().insert(key.clone(), rx);
        let _guard = InFlightGuard {
            map: &map,
            key,
            tx: Some(tx),
        };
        assert_eq!(map.lock().unwrap().len(), 1);
    }
    assert!(map.lock().unwrap().is_empty());
}

#[tokio::test]
async fn custom_doh_bootstrap_ips_use_dns_cache_and_filter_blocked_ips() {
    let resolver = DohResolver::new("custom", "https://doh.example.org/dns-query");
    let endpoint = DohEndpoint::from_config("custom", "https://doh.example.org/dns-query").unwrap();
    assert!(endpoint.bootstrap_ips.is_empty());

    let expected_ip: IpAddr = "93.184.216.34".parse().unwrap();
    let private_ip: IpAddr = "127.0.0.1".parse().unwrap();
    // Seed DnsCache with both a private IP (must be filtered) and public IP
    resolver
        .cache
        .insert("doh.example.org", vec![private_ip, expected_ip], 120);

    // Must resolve from DnsCache without touching external network
    let resolved = resolver.resolve_bootstrap_ips(&endpoint).await.unwrap();
    assert_eq!(resolved, vec![expected_ip]);
}

#[tokio::test]
async fn resolve_host_rejects_lan_local_and_onion_hostnames() {
    let resolver = DohResolver::new("cloudflare", "");
    for host in [
        "printer.local",
        "router.lan",
        "server.internal",
        "nas.home.arpa",
        "intranet",
        "duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion",
    ] {
        let err = resolver.resolve_host(host).await.unwrap_err();
        assert!(
            matches!(err, DohError::InvalidHost(_)),
            "expected InvalidHost for {host}, got: {err:?}"
        );
    }
}

#[test]
fn decode_dns_response_validates_cname_chain_rejects_mismatched_rr_and_filters_custom() {
    let encode_labels = |name: &str| -> Vec<u8> {
        let mut out = Vec::new();
        for label in name.split('.') {
            out.push(label.len() as u8);
            out.extend_from_slice(label.as_bytes());
        }
        out.push(0);
        out
    };

    // 1. Valid CNAME chain: www.example.com -> edge.cdn.example -> A 93.184.216.34
    let mut cname_resp = encode_dns_query("www.example.com", DNS_RECORD_TYPE_A, 0x4242).unwrap();
    cname_resp[2] = 0x81;
    cname_resp[3] = 0x80;
    cname_resp[6..8].copy_from_slice(&2u16.to_be_bytes());
    // Answer 1: www.example.com CNAME edge.cdn.example
    let target_wire = encode_labels("edge.cdn.example");
    cname_resp.extend_from_slice(&[0xC0, 0x0C]);
    cname_resp.extend_from_slice(&DNS_RECORD_TYPE_CNAME.to_be_bytes());
    cname_resp.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
    cname_resp.extend_from_slice(&120u32.to_be_bytes());
    cname_resp.extend_from_slice(&(target_wire.len() as u16).to_be_bytes());
    let cname_rdata_offset = cname_resp.len();
    cname_resp.extend_from_slice(&target_wire);
    // Answer 2: pointer to edge.cdn.example at cname_rdata_offset, A 93.184.216.34
    let ptr = 0xC000u16 | (cname_rdata_offset as u16);
    cname_resp.extend_from_slice(&ptr.to_be_bytes());
    cname_resp.extend_from_slice(&DNS_RECORD_TYPE_A.to_be_bytes());
    cname_resp.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
    cname_resp.extend_from_slice(&90u32.to_be_bytes());
    cname_resp.extend_from_slice(&4u16.to_be_bytes());
    cname_resp.extend_from_slice(&[93, 184, 216, 34]);

    let (ips, ttl) = decode_dns_response(&cname_resp, Some(0x4242)).unwrap();
    assert_eq!(ttl, 90);
    assert_eq!(ips, vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))]);

    // 2. Unrelated answer RR name (attacker.com) must be rejected
    let mut spoofed = encode_dns_query("example.com", DNS_RECORD_TYPE_A, 0x5555).unwrap();
    spoofed[2] = 0x81;
    spoofed[3] = 0x80;
    spoofed[6..8].copy_from_slice(&1u16.to_be_bytes());
    spoofed.extend_from_slice(&encode_labels("attacker.com"));
    spoofed.extend_from_slice(&DNS_RECORD_TYPE_A.to_be_bytes());
    spoofed.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
    spoofed.extend_from_slice(&60u32.to_be_bytes());
    spoofed.extend_from_slice(&4u16.to_be_bytes());
    spoofed.extend_from_slice(&[1, 2, 3, 4]);
    assert!(matches!(
        decode_dns_response(&spoofed, Some(0x5555)),
        Err(DohError::WireFormat(_))
    ));

    // 3. Built-in AND custom DoH endpoints filter blocked IPs from answer set
    for provider in ["cloudflare", "quad9", "google", "custom"] {
        let mut ips = vec![
            "127.0.0.1".parse().unwrap(),
            "10.0.0.1".parse().unwrap(),
            "100.64.0.1".parse().unwrap(),
            "169.254.169.254".parse().unwrap(),
            "93.184.216.34".parse().unwrap(),
        ];
        filter_endpoint_ips(provider, &mut ips);
        assert_eq!(ips, vec!["93.184.216.34".parse::<IpAddr>().unwrap()]);
    }
}

#[test]
fn chunked_decoder_requires_crlf_terminator_and_rejects_conflicting_framing() {
    assert_eq!(
        decode_chunked_body(b"3\r\nabc\r\n0\r\n\r\n").unwrap(),
        b"abc"
    );
    assert_eq!(
        decode_chunked_body(b"3\r\nabc\r\n0\r\nX-Trailer: 1\r\nX-Two: 2\r\n\r\n").unwrap(),
        b"abc"
    );
    assert!(decode_chunked_body(b"3\r\nabcXX0\r\n\r\n").is_err());
    assert!(decode_chunked_body(b"3\r\nabc\r\n0\r\nXX").is_err());
    assert!(decode_chunked_body(b"3\r\nabc\r\n0\r\nInvalidTrailer\r\n\r\n").is_err());
    assert!(inspect_http_framing(
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 3"
    )
    .is_err());

    // Incremental tracker validates partial chunks in O(N) without full re-decode
    let full = b"3\r\nabc\r\n2\r\nde\r\n0\r\nX-End: ok\r\n\r\n";
    let mut tracker = IncrementalChunkedTracker::new(MAX_DOH_RESPONSE_BYTES);
    for end in 1..full.len() {
        assert!(!tracker.advance(&full[..end]).unwrap());
    }
    assert!(tracker.advance(full).unwrap());
}

fn build_synthetic_ech_config_list(version: u16, payload: &[u8]) -> Vec<u8> {
    let mut cfg = Vec::new();
    cfg.extend_from_slice(&version.to_be_bytes());
    cfg.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    cfg.extend_from_slice(payload);

    let mut list = Vec::new();
    list.extend_from_slice(&(cfg.len() as u16).to_be_bytes());
    list.extend_from_slice(&cfg);
    list
}

#[test]
fn parses_https_svcb_ech_svcparam_and_bounds_ech_cache() {
    let ech_bytes = build_synthetic_ech_config_list(0xfe0d, b"ech-hpke-public-key-payload");
    let mut rdata = Vec::new();
    // Priority = 1
    rdata.extend_from_slice(&1u16.to_be_bytes());
    // TargetName = cloudflare-ech.com
    for label in ["cloudflare-ech", "com"] {
        rdata.push(label.len() as u8);
        rdata.extend_from_slice(label.as_bytes());
    }
    rdata.push(0);
    // SvcParam 1: alpn = ["h3", "h2"]
    let alpn_val = b"\x02h3\x02h2";
    rdata.extend_from_slice(&SVCB_PARAM_ALPN.to_be_bytes());
    rdata.extend_from_slice(&(alpn_val.len() as u16).to_be_bytes());
    rdata.extend_from_slice(alpn_val);
    // SvcParam 3: port = 8443
    rdata.extend_from_slice(&SVCB_PARAM_PORT.to_be_bytes());
    rdata.extend_from_slice(&2u16.to_be_bytes());
    rdata.extend_from_slice(&8443u16.to_be_bytes());
    // SvcParam 4: ipv4hint = 104.16.132.229
    rdata.extend_from_slice(&SVCB_PARAM_IPV4HINT.to_be_bytes());
    rdata.extend_from_slice(&4u16.to_be_bytes());
    rdata.extend_from_slice(&[104, 16, 132, 229]);
    // SvcParam 5: ech
    rdata.extend_from_slice(&SVCB_PARAM_ECH.to_be_bytes());
    rdata.extend_from_slice(&(ech_bytes.len() as u16).to_be_bytes());
    rdata.extend_from_slice(&ech_bytes);

    let parsed = parse_svcb_rdata(&rdata, 0, rdata.len(), 300).unwrap();
    assert_eq!(parsed.priority, 1);
    assert_eq!(parsed.target_name, "cloudflare-ech.com");
    assert_eq!(parsed.alpn, vec!["h3", "h2"]);
    assert_eq!(parsed.port, Some(8443));
    assert_eq!(parsed.ipv4_hints, vec![Ipv4Addr::new(104, 16, 132, 229)]);
    assert_eq!(
        parsed.ech_config_list.as_deref(),
        Some(ech_bytes.as_slice())
    );
    assert_eq!(
        extract_ech_from_svcb_rdata(&rdata).unwrap().as_deref(),
        Some(ech_bytes.as_slice())
    );

    // Full Type 65 DNS wire response parsing
    let mut dns_resp =
        encode_dns_query("crypto.cloudflare.com", DNS_RECORD_TYPE_HTTPS, 0x9988).unwrap();
    dns_resp[2] = 0x81;
    dns_resp[3] = 0x80;
    dns_resp[6..8].copy_from_slice(&1u16.to_be_bytes());
    dns_resp.extend_from_slice(&[0xC0, 0x0C]);
    dns_resp.extend_from_slice(&DNS_RECORD_TYPE_HTTPS.to_be_bytes());
    dns_resp.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
    dns_resp.extend_from_slice(&180u32.to_be_bytes());
    dns_resp.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
    dns_resp.extend_from_slice(&rdata);

    let (records, min_ttl) =
        decode_https_svcb_response(&dns_resp, Some(0x9988), Some("crypto.cloudflare.com")).unwrap();
    assert_eq!(min_ttl, 180);
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0].ech_config_list.as_deref(),
        Some(ech_bytes.as_slice())
    );

    // Out-of-order SvcParam keys must be rejected per RFC 9460 §2.2
    let mut bad_order = vec![0, 1, 0]; // priority=1, target="."
    bad_order.extend_from_slice(&SVCB_PARAM_ECH.to_be_bytes());
    bad_order.extend_from_slice(&(ech_bytes.len() as u16).to_be_bytes());
    bad_order.extend_from_slice(&ech_bytes);
    bad_order.extend_from_slice(&SVCB_PARAM_PORT.to_be_bytes());
    bad_order.extend_from_slice(&2u16.to_be_bytes());
    bad_order.extend_from_slice(&443u16.to_be_bytes());
    assert!(parse_svcb_rdata(&bad_order, 0, bad_order.len(), 60).is_err());

    // Malformed ECHConfigList rejected
    assert!(validate_ech_config_list(&[0x00, 0x10, 0xfe, 0x0d]).is_err());

    // Bounded EchConfigCache (MAX_ECH_CACHE_ENTRIES = 2048) & TTL expiration
    let cache = EchConfigCache::new();
    let t0 = Instant::now();
    for i in 0..(MAX_ECH_CACHE_ENTRIES + 64) {
        cache.insert_exact_at(
            &format!("site-{i}.example"),
            EchConfigEntry {
                ech_config_list: ech_bytes.clone(),
                target_name: "cloudflare-ech.com".into(),
                alpn: vec!["h2".into()],
                port: Some(443),
            },
            Duration::from_secs(60 + (i as u64 % 30)),
            t0,
        );
    }
    assert!(cache.len() <= MAX_ECH_CACHE_ENTRIES);
    assert!(cache
        .get_at("site-2111.example", t0 + Duration::from_secs(10))
        .is_some());
    assert!(cache
        .get_at("site-2111.example", t0 + Duration::from_secs(120))
        .is_none());
}

#[test]
fn cname_chain_cache_records_extracts_from_wire_and_bounds_entries() {
    let resolver = DohResolver::new("cloudflare", "");
    resolver.record_cname_chain(
        "Metrics.Publisher.COM.",
        vec![
            "alias.publisher.com.".into(),
            "tracker.adtech.example".into(),
            "alias.publisher.com".into(), // duplicate hop deduplicated
        ],
        120,
    );
    assert_eq!(
        resolver.lookup_cname_chain("metrics.publisher.com"),
        Some(vec![
            "alias.publisher.com".to_string(),
            "tracker.adtech.example".to_string(),
        ])
    );

    // Multi-hop CNAME extraction from DNS wire response
    let encode_labels = |name: &str| -> Vec<u8> {
        let mut out = Vec::new();
        for label in name.split('.') {
            out.push(label.len() as u8);
            out.extend_from_slice(label.as_bytes());
        }
        out.push(0);
        out
    };
    let mut pkt = encode_dns_query("tr.site.example", DNS_RECORD_TYPE_A, 0x7711).unwrap();
    pkt[2] = 0x81;
    pkt[3] = 0x80;
    pkt[6..8].copy_from_slice(&3u16.to_be_bytes());
    // Hop 1: tr.site.example -> CNAME hop1.cdn.example
    let hop1 = encode_labels("hop1.cdn.example");
    pkt.extend_from_slice(&encode_labels("tr.site.example"));
    pkt.extend_from_slice(&DNS_RECORD_TYPE_CNAME.to_be_bytes());
    pkt.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
    pkt.extend_from_slice(&120u32.to_be_bytes());
    pkt.extend_from_slice(&(hop1.len() as u16).to_be_bytes());
    pkt.extend_from_slice(&hop1);
    // Hop 2: hop1.cdn.example -> CNAME tracker.evil.example
    let hop2 = encode_labels("tracker.evil.example");
    pkt.extend_from_slice(&encode_labels("hop1.cdn.example"));
    pkt.extend_from_slice(&DNS_RECORD_TYPE_CNAME.to_be_bytes());
    pkt.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
    pkt.extend_from_slice(&90u32.to_be_bytes());
    pkt.extend_from_slice(&(hop2.len() as u16).to_be_bytes());
    pkt.extend_from_slice(&hop2);
    // Final A record
    pkt.extend_from_slice(&encode_labels("tracker.evil.example"));
    pkt.extend_from_slice(&DNS_RECORD_TYPE_A.to_be_bytes());
    pkt.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
    pkt.extend_from_slice(&90u32.to_be_bytes());
    pkt.extend_from_slice(&4u16.to_be_bytes());
    pkt.extend_from_slice(&[93, 184, 216, 34]);

    let (ips, ttl, chain) =
        decode_dns_response_doh_with_cnames(&pkt, 0x7711, "tr.site.example").unwrap();
    assert_eq!(ttl, 90);
    assert_eq!(ips, vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))]);
    assert_eq!(
        chain,
        vec![
            "hop1.cdn.example".to_string(),
            "tracker.evil.example".to_string(),
        ]
    );

    // Bounded eviction at MAX_CNAME_CACHE_ENTRIES
    let cname_cache = CnameChainCache::new();
    let t0 = Instant::now();
    for i in 0..(MAX_CNAME_CACHE_ENTRIES + 50) {
        cname_cache.insert_exact_at(
            &format!("sub-{i}.example"),
            vec![format!("target-{i}.tracker.example")],
            Duration::from_secs(120),
            t0,
        );
    }
    assert!(cname_cache.len() <= MAX_CNAME_CACHE_ENTRIES);

    resolver.flush_cache();
    assert!(resolver
        .lookup_cname_chain("metrics.publisher.com")
        .is_none());
}

#[test]
fn doh_wire_rejects_tc_truncation_excessive_ancount_and_forward_pointers() {
    // 1. TC=1 truncated DNS response must be rejected
    let mut tc_pkt = encode_dns_query("example.com", DNS_RECORD_TYPE_A, 0x1234).unwrap();
    tc_pkt[2] = 0x83; // QR=1, TC=1, RD=1
    tc_pkt[3] = 0x80;
    assert!(decode_dns_response_doh_with_cnames(&tc_pkt, 0x1234, "example.com").is_err());

    // 2. Crafted huge ANCOUNT on tiny packet must fail without large allocation
    let mut huge_an = vec![0u8; 12];
    huge_an[0..2].copy_from_slice(&0x1234u16.to_be_bytes());
    huge_an[2..4].copy_from_slice(&0x8180u16.to_be_bytes());
    huge_an[6..8].copy_from_slice(&u16::MAX.to_be_bytes());
    assert!(decode_dns_response_doh_with_cnames(&huge_an, 0x1234, "example.com").is_err());

    // 3. Forward compression pointer (ptr >= pos) must be rejected
    let mut fwd_ptr = vec![
        0x12, 0x34, 0x81, 0x80, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x14, 0x00,
        0x01, 0x00, 0x01, 0x00, 0x00, 0x03, b'c', b'o', b'm', 0x00,
    ];
    assert!(decode_dns_response(&fwd_ptr, Some(0x1234)).is_err());

    // 4. Self-referencing compression pointer (ptr == pos) must be rejected
    fwd_ptr[12] = 0xC0;
    fwd_ptr[13] = 0x0C;
    assert!(decode_dns_response(&fwd_ptr, Some(0x1234)).is_err());

    // 5. HTTP chunk size rejects leading '+' and non-hex chars
    assert!(super::http::decode_chunked_body(b"+4\r\ntest\r\n0\r\n\r\n").is_err());
    assert!(super::http::decode_chunked_body(b"4\r\ntest\r\n0\r\n\r\n").is_ok());

    // 6. DoH tx_id uses CSPRNG rather than strictly incrementing 1, 2, 3...
    let resolver = DohResolver::new("cloudflare", "");
    let ids: Vec<u16> = (0..8).map(|_| resolver.next_random_tx_id()).collect();
    assert_ne!(ids, vec![1, 2, 3, 4, 5, 6, 7, 8]);
}

#[tokio::test]
async fn s1_14_doh_fails_closed_on_unknown_provider_or_invalid_custom_url() {
    assert!(DohEndpoint::from_config("nonexistent-provider", "").is_err());
    assert!(DohResolver::try_new("nonexistent-provider", "").is_err());
    assert!(DohResolver::try_new("custom", "http://insecure.example/dns-query").is_err());

    let bad_provider = DohResolver::new("nonexistent-provider", "");
    assert!(bad_provider.resolve_host("example.com").await.is_err());
    assert!(bad_provider.health_check().await.is_err());

    let bad_custom = DohResolver::new("custom", "http://insecure.example/dns-query");
    assert!(bad_custom.resolve_host("example.com").await.is_err());
}
