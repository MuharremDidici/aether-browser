#![no_main]

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use aether_core::net::{
    extract_embedded_ipv4, is_blocked_ip, is_blocked_ipv4, is_blocked_ipv6, is_ssrf_blocked_ip,
    public_suffix_for_host, registrable_domain,
};
use aether_tunnel::security::{
    is_cloud_metadata_target, is_lan_or_local_host, is_self_loop_target, is_valid_hostname,
    parse_connect_target, parse_http_proxy_target, validate_custom_doh_url,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if data.len() >= 4 {
        let v4 = Ipv4Addr::new(data[0], data[1], data[2], data[3]);
        let blocked_v4 = is_blocked_ipv4(v4);
        assert_eq!(blocked_v4, is_blocked_ip(IpAddr::V4(v4)));
        if blocked_v4 {
            assert!(is_ssrf_blocked_ip(IpAddr::V4(v4)));
        }

        let mapped = v4.to_ipv6_mapped();
        assert_eq!(extract_embedded_ipv4(mapped), Some(v4));
        assert_eq!(is_blocked_ip(IpAddr::V6(mapped)), blocked_v4);
        if blocked_v4 {
            assert!(is_ssrf_blocked_ip(IpAddr::V6(mapped)));
        }

        let oct = v4.octets();
        let hi = u16::from_be_bytes([oct[0], oct[1]]);
        let lo = u16::from_be_bytes([oct[2], oct[3]]);

        let nat64 = Ipv6Addr::new(0x0064, 0xff9b, 0, 0, 0, 0, hi, lo);
        assert_eq!(extract_embedded_ipv4(nat64), Some(v4));
        assert!(is_ssrf_blocked_ip(IpAddr::V6(nat64)));
        if blocked_v4 {
            assert!(is_blocked_ip(IpAddr::V6(nat64)));
        }

        let six_to_four = Ipv6Addr::new(0x2002, hi, lo, 0, 0, 0, 0, 1);
        assert_eq!(extract_embedded_ipv4(six_to_four), Some(v4));
        assert!(is_ssrf_blocked_ip(IpAddr::V6(six_to_four)));
        if blocked_v4 {
            assert!(is_blocked_ip(IpAddr::V6(six_to_four)));
        }

        let teredo = Ipv6Addr::new(0x2001, 0x0000, 0x4136, 0xe378, 0x8000, 0x63bf, !hi, !lo);
        assert_eq!(extract_embedded_ipv4(teredo), Some(v4));
        assert!(is_blocked_ip(IpAddr::V6(teredo)));
        assert!(is_ssrf_blocked_ip(IpAddr::V6(teredo)));
    }

    if data.len() >= 16 {
        let mut raw = [0u8; 16];
        raw.copy_from_slice(&data[..16]);
        let v6 = Ipv6Addr::from(raw);
        let _ = extract_embedded_ipv4(v6);
        let blocked_v6 = is_blocked_ipv6(v6);
        assert_eq!(blocked_v6, is_blocked_ip(IpAddr::V6(v6)));
        if blocked_v6 {
            assert!(is_ssrf_blocked_ip(IpAddr::V6(v6)));
        }
    }

    let s = String::from_utf8_lossy(data);
    let trimmed = s.trim();

    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        if is_blocked_ip(ip) {
            assert!(is_ssrf_blocked_ip(ip));
        }
    }

    let lower = trimmed.to_ascii_lowercase();
    let _ = public_suffix_for_host(&lower);
    let _ = registrable_domain(&lower);
    let _ = is_valid_hostname(trimmed);
    let _ = is_cloud_metadata_target(trimmed);
    let _ = is_lan_or_local_host(trimmed);
    let _ = is_self_loop_target(trimmed, 47189, 47189);
    let _ = parse_connect_target(trimmed);
    let _ = parse_http_proxy_target(trimmed);

    if let Ok(doh) = validate_custom_doh_url(trimmed) {
        assert_eq!(doh.scheme(), "https");
        assert!(doh.username().is_empty());
        assert!(doh.password().is_none());
        assert!(doh.fragment().is_none());
        assert_ne!(doh.port(), Some(0));
        if let Some(host) = doh.host_str() {
            let unbracketed = host.trim_start_matches('[').trim_end_matches(']');
            if let Ok(ip) = unbracketed.parse::<IpAddr>() {
                assert!(
                    !is_blocked_ip(ip),
                    "validate_custom_doh_url accepted blocked IP {ip}"
                );
            }
        }
    }
});
