use std::net::IpAddr;
use std::sync::atomic::Ordering;
use std::time::Duration;

use tokio::task::JoinSet;

use crate::security::is_blocked_ip;

use super::cache::MIN_CACHE_TTL_SECS;
use super::http::send_doh_with_fallback_inner;
use super::wire::{
    decode_dns_response_doh_with_cnames, encode_dns_query, DNS_RECORD_TYPE_A, DNS_RECORD_TYPE_AAAA,
};
use super::{DohEndpoint, DohError, DohResolver};

const DOH_STAGGER_DELAY: Duration = Duration::from_millis(250);

type DohRecordWithCnamesResult = Result<(Vec<IpAddr>, u32, Vec<String>), DohError>;

impl DohResolver {
    pub(super) async fn resolve_uncached(
        &self,
        endpoint: &DohEndpoint,
        host: &str,
    ) -> Result<(Vec<IpAddr>, u32), DohError> {
        let bootstrap_ips = self.resolve_bootstrap_ips(endpoint).await?;

        let effective = DohEndpoint {
            bootstrap_ips,
            ..endpoint.clone()
        };
        self.query_endpoint_ips(&effective, host).await
    }

    /// Resolves and caches custom DoH server IPs with multi-provider encrypted bootstrap fallback
    /// (Cloudflare -> Quad9 -> Google), rejecting private/loopback/metadata DNS rebinding results.
    pub(super) async fn resolve_bootstrap_ips(
        &self,
        endpoint: &DohEndpoint,
    ) -> Result<Vec<IpAddr>, DohError> {
        if !endpoint.bootstrap_ips.is_empty() {
            return Ok(endpoint.bootstrap_ips.clone());
        }

        for cached in [
            self.bootstrap_cache.get(&endpoint.hostname),
            self.cache.get(&endpoint.hostname),
        ]
        .into_iter()
        .flatten()
        {
            let public_ips: Vec<IpAddr> = cached
                .into_iter()
                .filter(|ip| !is_blocked_ip(*ip))
                .collect();
            if !public_ips.is_empty() {
                return Ok(public_ips);
            }
        }

        let bootstrap_providers = [
            DohEndpoint::cloudflare(),
            DohEndpoint::quad9(),
            DohEndpoint::google(),
        ];
        let mut last_err = DohError::Transport("custom DoH bootstrap failed".into());

        for provider in &bootstrap_providers {
            match Box::pin(self.query_endpoint_ips(provider, &endpoint.hostname)).await {
                Ok((resolved, ttl)) => {
                    let public_ips: Vec<IpAddr> = resolved
                        .into_iter()
                        .filter(|ip| !is_blocked_ip(*ip))
                        .collect();
                    if public_ips.is_empty() {
                        return Err(DohError::InvalidProviderUrl(
                            "custom DoH hostname resolved only to private/blocked IPs".into(),
                        ));
                    }
                    self.bootstrap_cache
                        .insert(&endpoint.hostname, public_ips.clone(), ttl);
                    return Ok(public_ips);
                }
                Err(err) => {
                    last_err = err;
                }
            }
        }

        Err(last_err)
    }

    async fn query_endpoint_ips(
        &self,
        endpoint: &DohEndpoint,
        host: &str,
    ) -> Result<(Vec<IpAddr>, u32), DohError> {
        let tx_a = self.next_tx_id.fetch_add(1, Ordering::Relaxed);
        let tx_aaaa = self.next_tx_id.fetch_add(1, Ordering::Relaxed);

        let (res_a, res_aaaa) = tokio::join!(
            self.query_record(endpoint, host, DNS_RECORD_TYPE_A, tx_a),
            self.query_record(endpoint, host, DNS_RECORD_TYPE_AAAA, tx_aaaa),
        );

        let mut v4_out = Vec::new();
        let mut v6_out = Vec::new();
        let mut min_ttl = u32::MAX;
        let mut last_err: Option<DohError> = None;

        match res_a {
            Ok((v4_ips, ttl)) => {
                if !v4_ips.is_empty() {
                    min_ttl = min_ttl.min(ttl);
                    v4_out.extend(v4_ips);
                }
            }
            Err(e) => last_err = Some(e),
        }

        match res_aaaa {
            Ok((v6_ips, ttl)) => {
                if !v6_ips.is_empty() {
                    min_ttl = min_ttl.min(ttl);
                    v6_out.extend(v6_ips);
                }
            }
            Err(e) => {
                if last_err.is_none() {
                    last_err = Some(e);
                }
            }
        }

        // Order IPv4 first, followed by IPv6; Happy Eyeballs in proxy.rs interleaves & races them.
        let mut ips = Vec::with_capacity(v4_out.len() + v6_out.len());
        ips.extend(v4_out);
        ips.extend(v6_out);

        filter_endpoint_ips(&endpoint.provider_id, &mut ips);

        if ips.is_empty() {
            return Err(last_err.unwrap_or(DohError::NoRecords));
        }

        if min_ttl == u32::MAX {
            min_ttl = MIN_CACHE_TTL_SECS;
        }
        Ok((ips, min_ttl))
    }

    async fn query_record(
        &self,
        endpoint: &DohEndpoint,
        host: &str,
        qtype: u16,
        tx_id: u16,
    ) -> Result<(Vec<IpAddr>, u32), DohError> {
        let wire_query = encode_dns_query(host, qtype, tx_id)?;
        if endpoint.bootstrap_ips.is_empty() {
            return Err(DohError::Transport("no DoH bootstrap IPs available".into()));
        }

        // Fast single-IP path
        if endpoint.bootstrap_ips.len() == 1 {
            let ip = endpoint.bootstrap_ips[0];
            let wire_resp = self
                .send_doh_with_fallback(
                    ip,
                    endpoint.port,
                    &endpoint.hostname,
                    &endpoint.path,
                    &wire_query,
                )
                .await?;
            let (ips, min_ttl, cname_chain) =
                decode_dns_response_doh_with_cnames(&wire_resp, tx_id, host)?;
            if !cname_chain.is_empty() && min_ttl > 0 {
                self.cname_cache.record_chain(host, cname_chain, min_ttl);
            }
            return Ok((ips, min_ttl));
        }

        // Staggered dual-stack racing across bootstrap IPs (250ms stagger so primary wins normally
        // while blackholed/blocked primary IPs fail over rapidly).
        let mut set: JoinSet<DohRecordWithCnamesResult> = JoinSet::new();
        let mut idx = 0usize;
        let ips = endpoint.bootstrap_ips.clone();
        let mut last_err = DohError::Transport("DoH query failed".into());

        loop {
            if idx < ips.len() {
                let ip = ips[idx];
                idx += 1;
                let tls = self.tls.clone();
                let pool = self.conn_pool.clone();
                let port = endpoint.port;
                let sni = endpoint.hostname.clone();
                let path = endpoint.path.clone();
                let q = wire_query.clone();
                let host_owned = host.to_string();
                set.spawn(async move {
                    let wire_resp =
                        send_doh_with_fallback_inner(&tls, &pool, ip, port, &sni, &path, &q)
                            .await?;
                    decode_dns_response_doh_with_cnames(&wire_resp, tx_id, &host_owned)
                });
            }

            if idx < ips.len() {
                tokio::select! {
                    maybe_res = set.join_next() => {
                        match maybe_res {
                            Some(Ok(Ok((ips_out, min_ttl, cname_chain)))) => {
                                set.abort_all();
                                if !cname_chain.is_empty() && min_ttl > 0 {
                                    self.cname_cache.record_chain(host, cname_chain, min_ttl);
                                }
                                return Ok((ips_out, min_ttl));
                            }
                            Some(Ok(Err(err))) => last_err = err,
                            Some(Err(_)) => {}
                            None => break,
                        }
                    }
                    _ = tokio::time::sleep(DOH_STAGGER_DELAY) => {}
                }
            } else {
                match set.join_next().await {
                    Some(Ok(Ok((ips_out, min_ttl, cname_chain)))) => {
                        set.abort_all();
                        if !cname_chain.is_empty() && min_ttl > 0 {
                            self.cname_cache.record_chain(host, cname_chain, min_ttl);
                        }
                        return Ok((ips_out, min_ttl));
                    }
                    Some(Ok(Err(err))) => last_err = err,
                    Some(Err(_)) => {}
                    None => break,
                }
            }
        }

        Err(last_err)
    }

    async fn send_doh_with_fallback(
        &self,
        bootstrap_ip: IpAddr,
        port: u16,
        sni_host: &str,
        path: &str,
        dns_wire: &[u8],
    ) -> Result<Vec<u8>, DohError> {
        send_doh_with_fallback_inner(
            &self.tls,
            &self.conn_pool,
            bootstrap_ip,
            port,
            sni_host,
            path,
            dns_wire,
        )
        .await
    }
}

/// Filters private/loopback/link-local/CGNAT/metadata IPs from answers returned by ALL DoH
/// endpoints (both built-in and custom providers) so public hostnames cannot rebind to local/LAN IPs.
pub(super) fn filter_endpoint_ips(_provider_id: &str, ips: &mut Vec<IpAddr>) {
    ips.retain(|ip| !is_blocked_ip(*ip));
}
