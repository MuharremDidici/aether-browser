use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const MAX_DNS_ANSWERS: usize = 256;

use crate::security::is_valid_hostname;

use super::cache::normalize_dns_key;
use super::DohError;

pub const DNS_RECORD_TYPE_A: u16 = 1;
pub const DNS_RECORD_TYPE_CNAME: u16 = 5;
pub const DNS_RECORD_TYPE_AAAA: u16 = 28;
pub const DNS_RECORD_TYPE_SVCB: u16 = 64;
pub const DNS_RECORD_TYPE_HTTPS: u16 = 65;
pub(super) const DNS_CLASS_IN: u16 = 1;

pub const SVCB_PARAM_MANDATORY: u16 = 0;
pub const SVCB_PARAM_ALPN: u16 = 1;
pub const SVCB_PARAM_NO_DEFAULT_ALPN: u16 = 2;
pub const SVCB_PARAM_PORT: u16 = 3;
pub const SVCB_PARAM_IPV4HINT: u16 = 4;
pub const SVCB_PARAM_ECH: u16 = 5;
pub const SVCB_PARAM_IPV6HINT: u16 = 6;

/// Decodes a DoH wire response accepting either the echoed `tx_id` or `0` (RFC 8484 §4.1),
/// validating answer RR names against `expected_host` and its CNAME chain.
#[cfg(test)]
pub(super) fn decode_dns_response_doh(
    packet: &[u8],
    expected_tx_id: u16,
    expected_host: &str,
) -> Result<(Vec<IpAddr>, u32), DohError> {
    let (ips, min_ttl, _) =
        decode_dns_response_doh_with_cnames(packet, expected_tx_id, expected_host)?;
    Ok((ips, min_ttl))
}

pub(super) fn decode_dns_response_doh_with_cnames(
    packet: &[u8],
    expected_tx_id: u16,
    expected_host: &str,
) -> Result<(Vec<IpAddr>, u32, Vec<String>), DohError> {
    let tx_id = if packet.len() >= 2 && u16::from_be_bytes([packet[0], packet[1]]) == 0 {
        Some(0)
    } else {
        Some(expected_tx_id)
    };
    decode_dns_response_for_host_with_cnames(packet, tx_id, Some(expected_host))
}

/// Encodes an RFC 1035 DNS wire query for `(host, record_type)` with recursion desired (RD=1).
pub fn encode_dns_query(host: &str, record_type: u16, tx_id: u16) -> Result<Vec<u8>, DohError> {
    let trimmed = host.trim().trim_end_matches('.');
    if !is_valid_hostname(trimmed) {
        return Err(DohError::InvalidHost(
            "invalid hostname for DNS query".into(),
        ));
    }

    let mut buf = Vec::with_capacity(32 + trimmed.len());
    // Header (12 bytes)
    buf.extend_from_slice(&tx_id.to_be_bytes());
    buf.extend_from_slice(&0x0100u16.to_be_bytes()); // Standard query, RD = 1
    buf.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT = 1
    buf.extend_from_slice(&0u16.to_be_bytes()); // ANCOUNT = 0
    buf.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT = 0
    buf.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT = 0

    for label in trimmed.split('.') {
        let bytes = label.as_bytes();
        if bytes.is_empty() || bytes.len() > 63 {
            return Err(DohError::InvalidHost("invalid DNS label length".into()));
        }
        buf.push(bytes.len() as u8);
        buf.extend_from_slice(bytes);
    }
    buf.push(0x00); // Root label terminator

    buf.extend_from_slice(&record_type.to_be_bytes());
    buf.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
    Ok(buf)
}

/// Decodes an RFC 1035 DNS wire response, validating answer RR names against the queried
/// domain (and any CNAME chain) and extracting `A` and `AAAA` IP addresses and the minimum TTL.
pub fn decode_dns_response(
    packet: &[u8],
    expected_tx_id: Option<u16>,
) -> Result<(Vec<IpAddr>, u32), DohError> {
    decode_dns_response_for_host(packet, expected_tx_id, None)
}

struct ParsedAnswer {
    owner: String,
    rtype: u16,
    rclass: u16,
    ttl: u32,
    rdata_start: usize,
    rdata_len: usize,
    cname_target: Option<String>,
}

/// Parsed RFC 9460 `HTTPS` (`Type 65`) / `SVCB` (`Type 64`) service binding record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpsSvcRecord {
    pub priority: u16,
    pub target_name: String,
    pub alpn: Vec<String>,
    pub no_default_alpn: bool,
    pub port: Option<u16>,
    pub ipv4_hints: Vec<Ipv4Addr>,
    pub ipv6_hints: Vec<Ipv6Addr>,
    pub ech_config_list: Option<Vec<u8>>,
    pub ttl: u32,
}

/// Validates wire-format RFC 9849 `ECHConfigList` framing (`uint16 total_len` followed by one or
/// more `ECHConfig { uint16 version; uint16 length; opaque contents[length]; }`).
pub fn validate_ech_config_list(raw: &[u8]) -> Result<(), DohError> {
    if raw.len() < 6 {
        return Err(DohError::WireFormat(
            "ECHConfigList shorter than minimum 6 bytes".into(),
        ));
    }
    let list_len = u16::from_be_bytes([raw[0], raw[1]]) as usize;
    if list_len < 4 || 2 + list_len != raw.len() {
        return Err(DohError::WireFormat(
            "ECHConfigList length prefix does not match payload length".into(),
        ));
    }
    let mut pos = 2usize;
    let mut config_count = 0usize;
    while pos < raw.len() {
        if pos + 4 > raw.len() {
            return Err(DohError::WireFormat("truncated ECHConfig header".into()));
        }
        let _version = u16::from_be_bytes([raw[pos], raw[pos + 1]]);
        let cfg_len = u16::from_be_bytes([raw[pos + 2], raw[pos + 3]]) as usize;
        pos += 4;
        if pos + cfg_len > raw.len() {
            return Err(DohError::WireFormat(
                "ECHConfig length exceeds ECHConfigList bounds".into(),
            ));
        }
        pos += cfg_len;
        config_count += 1;
    }
    if config_count == 0 {
        return Err(DohError::WireFormat("empty ECHConfigList".into()));
    }
    Ok(())
}

/// Parses an RFC 9460 `HTTPS`/`SVCB` RDATA section at `packet[rdata_start..rdata_start + rdata_len]`,
/// extracting `SvcPriority`, `TargetName`, and `SvcParam`s including `ech` (`key = 5`).
pub fn parse_svcb_rdata(
    packet: &[u8],
    rdata_start: usize,
    rdata_len: usize,
    ttl: u32,
) -> Result<HttpsSvcRecord, DohError> {
    let rdata_end = rdata_start
        .checked_add(rdata_len)
        .ok_or_else(|| DohError::WireFormat("SVCB RDATA length overflow".into()))?;
    if rdata_end > packet.len() || rdata_len < 3 {
        return Err(DohError::WireFormat("truncated HTTPS/SVCB RDATA".into()));
    }

    let priority = u16::from_be_bytes([packet[rdata_start], packet[rdata_start + 1]]);
    let (target_name, mut pos) = read_dns_name(packet, rdata_start + 2)?;
    if pos > rdata_end {
        return Err(DohError::WireFormat(
            "HTTPS/SVCB TargetName overflows RDATA".into(),
        ));
    }

    let mut rec = HttpsSvcRecord {
        priority,
        target_name,
        alpn: Vec::new(),
        no_default_alpn: false,
        port: None,
        ipv4_hints: Vec::new(),
        ipv6_hints: Vec::new(),
        ech_config_list: None,
        ttl,
    };

    if priority == 0 {
        // AliasMode records MUST NOT carry SvcParams per RFC 9460 §2.4.2 (ignore if empty, reject trailing garbage).
        if pos != rdata_end {
            return Err(DohError::WireFormat(
                "AliasMode HTTPS/SVCB record must not contain SvcParams".into(),
            ));
        }
        return Ok(rec);
    }

    let mut prev_key: Option<u16> = None;
    while pos < rdata_end {
        if pos + 4 > rdata_end {
            return Err(DohError::WireFormat("truncated HTTPS/SVCB SvcParam".into()));
        }
        let key = u16::from_be_bytes([packet[pos], packet[pos + 1]]);
        let val_len = u16::from_be_bytes([packet[pos + 2], packet[pos + 3]]) as usize;
        pos += 4;
        if let Some(prev) = prev_key {
            if key <= prev {
                return Err(DohError::WireFormat(
                    "HTTPS/SVCB SvcParam keys must be strictly ascending".into(),
                ));
            }
        }
        prev_key = Some(key);

        let val_end = pos
            .checked_add(val_len)
            .ok_or_else(|| DohError::WireFormat("SvcParam length overflow".into()))?;
        if val_end > rdata_end {
            return Err(DohError::WireFormat(
                "HTTPS/SVCB SvcParam value overflows RDATA".into(),
            ));
        }
        let val = &packet[pos..val_end];
        pos = val_end;

        match key {
            SVCB_PARAM_ALPN => {
                let mut apos = 0usize;
                while apos < val.len() {
                    let proto_len = val[apos] as usize;
                    apos += 1;
                    if proto_len == 0 || apos + proto_len > val.len() {
                        return Err(DohError::WireFormat(
                            "invalid ALPN SvcParam encoding".into(),
                        ));
                    }
                    let proto = std::str::from_utf8(&val[apos..apos + proto_len])
                        .map_err(|_| DohError::WireFormat("non-UTF8 ALPN SvcParam".into()))?;
                    rec.alpn.push(proto.to_string());
                    apos += proto_len;
                }
            }
            SVCB_PARAM_NO_DEFAULT_ALPN => {
                if !val.is_empty() {
                    return Err(DohError::WireFormat(
                        "no-default-alpn SvcParam must have empty value".into(),
                    ));
                }
                rec.no_default_alpn = true;
            }
            SVCB_PARAM_PORT => {
                if val.len() != 2 {
                    return Err(DohError::WireFormat("port SvcParam must be 2 bytes".into()));
                }
                rec.port = Some(u16::from_be_bytes([val[0], val[1]]));
            }
            SVCB_PARAM_IPV4HINT => {
                if val.is_empty() || !val.len().is_multiple_of(4) {
                    return Err(DohError::WireFormat(
                        "ipv4hint SvcParam length must be a non-zero multiple of 4".into(),
                    ));
                }
                for chunk in val.as_chunks::<4>().0 {
                    rec.ipv4_hints
                        .push(Ipv4Addr::new(chunk[0], chunk[1], chunk[2], chunk[3]));
                }
            }
            SVCB_PARAM_ECH => {
                validate_ech_config_list(val)?;
                rec.ech_config_list = Some(val.to_vec());
            }
            SVCB_PARAM_IPV6HINT => {
                if val.is_empty() || !val.len().is_multiple_of(16) {
                    return Err(DohError::WireFormat(
                        "ipv6hint SvcParam length must be a non-zero multiple of 16".into(),
                    ));
                }
                for chunk in val.as_chunks::<16>().0 {
                    rec.ipv6_hints.push(Ipv6Addr::from(*chunk));
                }
            }
            _ => {}
        }
    }

    Ok(rec)
}

/// Convenience helper parsing standalone `HTTPS`/`SVCB` RDATA and returning its `ech` SvcParam
/// (`ECHConfigList`) bytes when present.
pub fn extract_ech_from_svcb_rdata(rdata: &[u8]) -> Result<Option<Vec<u8>>, DohError> {
    Ok(parse_svcb_rdata(rdata, 0, rdata.len(), 0)?.ech_config_list)
}

/// Decodes a DNS wire response containing `HTTPS` (`Type 65`) and/or `SVCB` (`Type 64`) records,
/// validating CNAME chains and extracting parsed service binding records + minimum TTL.
pub fn decode_https_svcb_response(
    packet: &[u8],
    expected_tx_id: Option<u16>,
    expected_host: Option<&str>,
) -> Result<(Vec<HttpsSvcRecord>, u32), DohError> {
    let parsed = parse_dns_answers(packet, expected_tx_id, expected_host)?;
    let mut records = Vec::new();
    let mut min_ttl = u32::MAX;

    for ans in &parsed.answers {
        if ans.rclass == DNS_CLASS_IN
            && (ans.rtype == DNS_RECORD_TYPE_HTTPS || ans.rtype == DNS_RECORD_TYPE_SVCB)
        {
            if !parsed.allowed_names.contains(&ans.owner) {
                return Err(DohError::WireFormat(
                    "HTTPS/SVCB RR name does not match queried domain".into(),
                ));
            }
            let svc = parse_svcb_rdata(packet, ans.rdata_start, ans.rdata_len, ans.ttl)?;
            min_ttl = min_ttl.min(ans.ttl);
            records.push(svc);
        }
    }

    records.sort_by_key(|r| r.priority);
    if min_ttl == u32::MAX {
        min_ttl = 0;
    }
    Ok((records, min_ttl))
}

fn decode_dns_response_for_host(
    packet: &[u8],
    expected_tx_id: Option<u16>,
    expected_host: Option<&str>,
) -> Result<(Vec<IpAddr>, u32), DohError> {
    let (ips, min_ttl, _) =
        decode_dns_response_for_host_with_cnames(packet, expected_tx_id, expected_host)?;
    Ok((ips, min_ttl))
}

struct ParsedPacketAnswers {
    answers: Vec<ParsedAnswer>,
    allowed_names: HashSet<String>,
    cname_chain: Vec<String>,
}

fn parse_dns_answers(
    packet: &[u8],
    expected_tx_id: Option<u16>,
    expected_host: Option<&str>,
) -> Result<ParsedPacketAnswers, DohError> {
    if packet.len() < 12 {
        return Err(DohError::WireFormat(
            "DNS response shorter than 12 bytes".into(),
        ));
    }

    let tx_id = u16::from_be_bytes([packet[0], packet[1]]);
    if let Some(expected) = expected_tx_id {
        if tx_id != expected {
            return Err(DohError::WireFormat("DNS transaction ID mismatch".into()));
        }
    }

    let flags = u16::from_be_bytes([packet[2], packet[3]]);
    if (flags & 0x8000) == 0 {
        return Err(DohError::WireFormat("DNS packet is not a response".into()));
    }
    if (flags & 0x0200) != 0 {
        return Err(DohError::WireFormat(
            "DNS response is truncated (TC=1)".into(),
        ));
    }

    let rcode = (flags & 0x000F) as u8;
    if rcode == 3 {
        // NXDOMAIN
        return Ok(ParsedPacketAnswers {
            answers: Vec::new(),
            allowed_names: HashSet::new(),
            cname_chain: Vec::new(),
        });
    }
    if rcode != 0 {
        return Err(DohError::DnsFailure(rcode));
    }

    let qdcount = u16::from_be_bytes([packet[4], packet[5]]) as usize;
    let ancount = u16::from_be_bytes([packet[6], packet[7]]) as usize;
    if qdcount > 1 {
        return Err(DohError::WireFormat(format!(
            "DNS response has unsupported qdcount {qdcount} (> 1)"
        )));
    }

    let mut allowed_names: HashSet<String> = HashSet::new();
    let expected_norm = expected_host.map(normalize_dns_key);
    let mut root_name = expected_norm.clone();
    if let Some(ref exp) = expected_norm {
        allowed_names.insert(exp.clone());
    } else if qdcount == 0 {
        return Err(DohError::WireFormat(
            "DNS response missing question section".into(),
        ));
    }

    let mut pos = 12usize;
    for _ in 0..qdcount {
        let (qname, next_pos) = read_dns_name(packet, pos)?;
        pos = next_pos;
        if pos + 4 > packet.len() {
            return Err(DohError::WireFormat("truncated DNS question".into()));
        }
        pos += 4; // QTYPE + QCLASS
        if let Some(ref exp) = expected_norm {
            if &qname != exp {
                return Err(DohError::WireFormat("DNS question name mismatch".into()));
            }
        } else {
            if root_name.is_none() {
                root_name = Some(qname.clone());
            }
            allowed_names.insert(qname);
        }
    }

    if ancount > MAX_DNS_ANSWERS {
        return Err(DohError::WireFormat(
            "DNS answer count exceeds safety limit".into(),
        ));
    }
    let capped_capacity = (packet.len() / 12).min(MAX_DNS_ANSWERS);
    let mut answers = Vec::with_capacity(ancount.min(capped_capacity));
    for _ in 0..ancount {
        let (owner, next_pos) = read_dns_name(packet, pos)?;
        pos = next_pos;
        if pos + 10 > packet.len() {
            return Err(DohError::WireFormat("truncated DNS answer header".into()));
        }
        let rtype = u16::from_be_bytes([packet[pos], packet[pos + 1]]);
        let rclass = u16::from_be_bytes([packet[pos + 2], packet[pos + 3]]);
        let ttl = u32::from_be_bytes([
            packet[pos + 4],
            packet[pos + 5],
            packet[pos + 6],
            packet[pos + 7],
        ]);
        let rdlength = u16::from_be_bytes([packet[pos + 8], packet[pos + 9]]) as usize;
        pos += 10;

        if pos + rdlength > packet.len() {
            return Err(DohError::WireFormat("truncated DNS answer RDATA".into()));
        }
        let rdata_start = pos;
        pos += rdlength;

        let cname_target = if rclass == DNS_CLASS_IN && rtype == DNS_RECORD_TYPE_CNAME {
            let (target, end_pos) = read_dns_name(packet, rdata_start)?;
            if end_pos > rdata_start + rdlength {
                return Err(DohError::WireFormat(
                    "DNS CNAME RDATA overflows record length".into(),
                ));
            }
            Some(target)
        } else {
            None
        };

        answers.push(ParsedAnswer {
            owner,
            rtype,
            rclass,
            ttl,
            rdata_start,
            rdata_len: rdlength,
            cname_target,
        });
    }

    // Build O(N) CNAME adjacency map and follow chains via BFS/lookup (handles out-of-order CNAMEs).
    let mut cname_edges: HashMap<&str, Vec<&str>> = HashMap::new();
    for ans in &answers {
        if let Some(ref target) = ans.cname_target {
            cname_edges
                .entry(ans.owner.as_str())
                .or_default()
                .push(target.as_str());
        }
    }

    let mut queue: VecDeque<String> = allowed_names.iter().cloned().collect();
    while let Some(current) = queue.pop_front() {
        if let Some(targets) = cname_edges.get(current.as_str()) {
            for &target in targets {
                if allowed_names.insert(target.to_string()) {
                    queue.push_back(target.to_string());
                }
            }
        }
    }

    let mut cname_chain = Vec::new();
    if let Some(mut cursor) = root_name {
        let mut visited = HashSet::new();
        visited.insert(cursor.clone());
        while let Some(next_target) = cname_edges
            .get(cursor.as_str())
            .and_then(|targets| targets.first())
            .copied()
        {
            let next_owned = next_target.to_string();
            if !visited.insert(next_owned.clone()) {
                break;
            }
            cname_chain.push(next_owned.clone());
            cursor = next_owned;
        }
    }

    Ok(ParsedPacketAnswers {
        answers,
        allowed_names,
        cname_chain,
    })
}

fn decode_dns_response_for_host_with_cnames(
    packet: &[u8],
    expected_tx_id: Option<u16>,
    expected_host: Option<&str>,
) -> Result<(Vec<IpAddr>, u32, Vec<String>), DohError> {
    let parsed = parse_dns_answers(packet, expected_tx_id, expected_host)?;
    let mut ips = Vec::new();
    let mut min_ttl = u32::MAX;

    for ans in &parsed.answers {
        if ans.rclass == DNS_CLASS_IN {
            let rdata = &packet[ans.rdata_start..ans.rdata_start + ans.rdata_len];
            match ans.rtype {
                DNS_RECORD_TYPE_A if ans.rdata_len == 4 => {
                    if !parsed.allowed_names.contains(&ans.owner) {
                        return Err(DohError::WireFormat(
                            "DNS answer RR name does not match queried domain".into(),
                        ));
                    }
                    ips.push(IpAddr::V4(Ipv4Addr::new(
                        rdata[0], rdata[1], rdata[2], rdata[3],
                    )));
                    min_ttl = min_ttl.min(ans.ttl);
                }
                DNS_RECORD_TYPE_AAAA if ans.rdata_len == 16 => {
                    if !parsed.allowed_names.contains(&ans.owner) {
                        return Err(DohError::WireFormat(
                            "DNS answer RR name does not match queried domain".into(),
                        ));
                    }
                    let mut octets = [0u8; 16];
                    octets.copy_from_slice(rdata);
                    ips.push(IpAddr::V6(Ipv6Addr::from(octets)));
                    min_ttl = min_ttl.min(ans.ttl);
                }
                DNS_RECORD_TYPE_CNAME if !parsed.allowed_names.contains(&ans.owner) => {
                    return Err(DohError::WireFormat(
                        "DNS CNAME RR name does not match queried domain".into(),
                    ));
                }
                _ => {}
            }
        }
    }

    if min_ttl == u32::MAX {
        min_ttl = 0;
    }
    Ok((ips, min_ttl, parsed.cname_chain))
}

fn read_dns_name(packet: &[u8], mut pos: usize) -> Result<(String, usize), DohError> {
    let mut labels: Vec<String> = Vec::new();
    let mut end_pos: Option<usize> = None;
    let mut visited_ptrs: HashSet<usize> = HashSet::new();
    let mut jumps = 0u8;

    loop {
        if pos >= packet.len() {
            return Err(DohError::WireFormat("DNS name out of bounds".into()));
        }
        let len = packet[pos];
        if (len & 0xC0) == 0xC0 {
            if pos + 1 >= packet.len() {
                return Err(DohError::WireFormat(
                    "truncated DNS compression pointer".into(),
                ));
            }
            let ptr = (((len & 0x3F) as usize) << 8) | (packet[pos + 1] as usize);
            if ptr >= pos || ptr >= packet.len() {
                return Err(DohError::WireFormat(
                    "DNS compression pointer must point backward within packet".into(),
                ));
            }
            if !visited_ptrs.insert(ptr) {
                return Err(DohError::WireFormat("DNS compression pointer loop".into()));
            }
            if end_pos.is_none() {
                end_pos = Some(pos + 2);
            }
            jumps += 1;
            if jumps > 16 {
                return Err(DohError::WireFormat("DNS compression pointer loop".into()));
            }
            pos = ptr;
        } else if (len & 0xC0) != 0 {
            return Err(DohError::WireFormat("invalid DNS label prefix".into()));
        } else if len == 0 {
            let final_pos = end_pos.unwrap_or(pos + 1);
            return Ok((labels.join("."), final_pos));
        } else {
            let label_len = len as usize;
            let start = pos + 1;
            let next = start + label_len;
            if next > packet.len() {
                return Err(DohError::WireFormat("DNS label extends past packet".into()));
            }
            let label_str = std::str::from_utf8(&packet[start..next])
                .map_err(|_| DohError::WireFormat("non-UTF8 DNS label".into()))?
                .to_ascii_lowercase();
            let total_len: usize =
                labels.iter().map(|s| s.len() + 1).sum::<usize>() + label_str.len();
            if total_len > 255 {
                return Err(DohError::WireFormat("DNS name exceeds 255 bytes".into()));
            }
            labels.push(label_str);
            pos = next;
        }
    }
}
