use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::net::TcpStream;

use crate::config::{TunnelMode, TunnelTestResult};
use crate::http_probe::{
    connect_tls_probe, probe_geo_stream, probe_ipify_stream, probe_tor_exit_info, probe_tor_exit_ip,
};
use crate::proxy::ProxySharedState;
use crate::runtime::TunnelRuntimeSlot;
use crate::upstream::{connect_via_upstream_ports, parse_upstream_proxy_url};

pub(crate) fn test_connection_sync(
    slot: &TunnelRuntimeSlot,
    state: &Arc<ProxySharedState>,
    shutdown_called: &Arc<AtomicBool>,
    proxy_port: &AtomicU16,
) -> TunnelTestResult {
    let mode = state.current_mode();
    let doh_provider = state.doh.provider_id();
    if shutdown_called.load(Ordering::Acquire) {
        return TunnelTestResult {
            ok: false,
            mode,
            latency_ms: None,
            doh_ok: false,
            message: "Tunnel manager has been shut down".into(),
            doh_latency_ms: None,
            doh_provider,
            proxy_reachable: false,
        };
    }
    if mode == TunnelMode::Off && slot.lazy_dormant.load(Ordering::Acquire) {
        return TunnelTestResult {
            ok: true,
            mode,
            latency_ms: None,
            doh_ok: false,
            message: "Tunnel idle (lazy Off, 0 background threads)".into(),
            doh_latency_ms: None,
            doh_provider,
            proxy_reachable: false,
        };
    }
    let rt_handle = match slot.ensure_runtime_handle() {
        Ok(h) => h,
        Err(err) => {
            return TunnelTestResult {
                ok: false,
                mode,
                latency_ms: None,
                doh_ok: false,
                message: err,
                doh_latency_ms: None,
                doh_provider,
                proxy_reachable: false,
            };
        }
    };

    let port = proxy_port.load(Ordering::Acquire);
    let state = Arc::clone(state);
    let shutdown_called = Arc::clone(shutdown_called);

    if tokio::runtime::Handle::try_current().is_ok() {
        match std::thread::Builder::new()
            .name("aether-tunnel-test".into())
            .spawn(move || rt_handle.block_on(run_test_connection(state, shutdown_called, port)))
        {
            Ok(join) => match join.join() {
                Ok(res) => res,
                Err(_) => TunnelTestResult {
                    ok: false,
                    mode,
                    latency_ms: None,
                    doh_ok: false,
                    message: "Connection test thread panicked".into(),
                    doh_latency_ms: None,
                    doh_provider,
                    proxy_reachable: false,
                },
            },
            Err(err) => TunnelTestResult {
                ok: false,
                mode,
                latency_ms: None,
                doh_ok: false,
                message: format!("Failed to spawn connection test thread: {err}"),
                doh_latency_ms: None,
                doh_provider,
                proxy_reachable: false,
            },
        }
    } else {
        rt_handle.block_on(run_test_connection(state, shutdown_called, port))
    }
}

pub(crate) async fn test_connection_async(
    slot: &TunnelRuntimeSlot,
    state: &Arc<ProxySharedState>,
    shutdown_called: &Arc<AtomicBool>,
    proxy_port: &AtomicU16,
) -> TunnelTestResult {
    let mode = state.current_mode();
    let doh_provider = state.doh.provider_id();
    if shutdown_called.load(Ordering::Acquire) {
        return TunnelTestResult {
            ok: false,
            mode,
            latency_ms: None,
            doh_ok: false,
            message: "Tunnel manager has been shut down".into(),
            doh_latency_ms: None,
            doh_provider,
            proxy_reachable: false,
        };
    }
    if mode == TunnelMode::Off && slot.lazy_dormant.load(Ordering::Acquire) {
        return TunnelTestResult {
            ok: true,
            mode,
            latency_ms: None,
            doh_ok: false,
            message: "Tunnel idle (lazy Off, 0 background threads)".into(),
            doh_latency_ms: None,
            doh_provider,
            proxy_reachable: false,
        };
    }
    if let Err(err) = slot.ensure_runtime_handle() {
        return TunnelTestResult {
            ok: false,
            mode,
            latency_ms: None,
            doh_ok: false,
            message: err,
            doh_latency_ms: None,
            doh_provider,
            proxy_reachable: false,
        };
    }
    run_test_connection(
        Arc::clone(state),
        Arc::clone(shutdown_called),
        proxy_port.load(Ordering::Acquire),
    )
    .await
}

async fn run_test_connection(
    state: Arc<ProxySharedState>,
    shutdown_called: Arc<AtomicBool>,
    port: u16,
) -> TunnelTestResult {
    let mode = state.current_mode();
    let doh_provider = state.doh.provider_id();
    if shutdown_called.load(Ordering::Acquire) {
        return TunnelTestResult {
            ok: false,
            mode,
            latency_ms: None,
            doh_ok: false,
            message: "Tunnel manager has been shut down".into(),
            doh_latency_ms: None,
            doh_provider,
            proxy_reachable: false,
        };
    }

    let started_proxy = Instant::now();
    let proxy_reachable = tokio::time::timeout(
        Duration::from_secs(2),
        TcpStream::connect(("127.0.0.1", port)),
    )
    .await
    .map(|r| r.is_ok())
    .unwrap_or(false);
    let proxy_latency = started_proxy.elapsed().as_millis() as u64;

    match mode {
        TunnelMode::Off => {
            let doh_res = state.doh.health_check().await;
            let (doh_ok, doh_latency_ms) = match doh_res {
                Ok(ms) => (true, Some(ms)),
                Err(_) => (false, None),
            };
            TunnelTestResult {
                ok: proxy_reachable,
                mode,
                latency_ms: if proxy_reachable {
                    Some(proxy_latency)
                } else {
                    None
                },
                doh_ok,
                message: if proxy_reachable {
                    "Direct loopback proxy ready".into()
                } else {
                    "Local proxy unreachable".into()
                },
                doh_latency_ms,
                doh_provider,
                proxy_reachable,
            }
        }
        TunnelMode::Doh => match state.doh.health_check().await {
            Ok(ms) => TunnelTestResult {
                ok: proxy_reachable,
                mode,
                latency_ms: Some(ms),
                doh_ok: true,
                message: if proxy_reachable {
                    format!("Secure DNS ({doh_provider}) healthy")
                } else {
                    "Local proxy unreachable".into()
                },
                doh_latency_ms: Some(ms),
                doh_provider,
                proxy_reachable,
            },
            Err(e) => TunnelTestResult {
                ok: false,
                mode,
                latency_ms: None,
                doh_ok: false,
                message: format!("DoH check failed: {e}"),
                doh_latency_ms: None,
                doh_provider,
                proxy_reachable,
            },
        },
        TunnelMode::FastDpi => match state.doh.health_check().await {
            Ok(ms) => TunnelTestResult {
                ok: proxy_reachable,
                mode,
                latency_ms: Some(ms),
                doh_ok: true,
                message: if proxy_reachable {
                    "Fast DPI + Bootstrapped DoH healthy".into()
                } else {
                    "Local proxy unreachable".into()
                },
                doh_latency_ms: Some(ms),
                doh_provider,
                proxy_reachable,
            },
            Err(e) => TunnelTestResult {
                ok: false,
                mode,
                latency_ms: None,
                doh_ok: false,
                message: format!("DoH check failed: {e}"),
                doh_latency_ms: None,
                doh_provider,
                proxy_reachable,
            },
        },
        TunnelMode::Tor => {
            if !state.tor.is_ready() {
                return TunnelTestResult {
                    ok: false,
                    mode,
                    latency_ms: None,
                    doh_ok: false,
                    message: "Tor is still bootstrapping (fail-closed)".into(),
                    doh_latency_ms: None,
                    doh_provider,
                    proxy_reachable,
                };
            }
            let block_lan = state.current_config().block_lan_in_tor;
            let started = Instant::now();
            if let Some((ip, cc, name)) = probe_tor_exit_info(&state.tor, block_lan).await {
                let ms = started.elapsed().as_millis() as u64;
                let msg = match (cc, name) {
                    (Some(c), Some(n)) => format!("Tor exit: {ip} ({c} · {n})"),
                    (Some(c), None) => format!("Tor exit: {ip} ({c})"),
                    _ => format!("Tor exit IP: {ip}"),
                };
                return TunnelTestResult {
                    ok: proxy_reachable,
                    mode,
                    latency_ms: Some(ms),
                    doh_ok: true,
                    message: if proxy_reachable {
                        msg
                    } else {
                        "Local proxy unreachable".into()
                    },
                    doh_latency_ms: None,
                    doh_provider,
                    proxy_reachable,
                };
            }
            if let Some(ip) = probe_tor_exit_ip(&state.tor, block_lan).await {
                let ms = started.elapsed().as_millis() as u64;
                return TunnelTestResult {
                    ok: proxy_reachable,
                    mode,
                    latency_ms: Some(ms),
                    doh_ok: true,
                    message: if proxy_reachable {
                        format!("Tor exit IP: {ip}")
                    } else {
                        "Local proxy unreachable".into()
                    },
                    doh_latency_ms: None,
                    doh_provider,
                    proxy_reachable,
                };
            }
            match state.tor.connect("example.com", 443, block_lan).await {
                Ok(_) => {
                    let ms = started.elapsed().as_millis() as u64;
                    TunnelTestResult {
                        ok: proxy_reachable,
                        mode,
                        latency_ms: Some(ms),
                        doh_ok: true,
                        message: if proxy_reachable {
                            "Tor circuit and remote DNS healthy".into()
                        } else {
                            "Local proxy unreachable".into()
                        },
                        doh_latency_ms: None,
                        doh_provider,
                        proxy_reachable,
                    }
                }
                Err(e) => TunnelTestResult {
                    ok: false,
                    mode,
                    latency_ms: None,
                    doh_ok: false,
                    message: format!("Tor connection check failed: {e}"),
                    doh_latency_ms: None,
                    doh_provider,
                    proxy_reachable,
                },
            }
        }
        TunnelMode::Proxy => {
            let raw_proxy = state.current_config().custom_proxy_url;
            let upstream_cfg = match parse_upstream_proxy_url(&raw_proxy) {
                Ok(c) => c,
                Err(e) => {
                    return TunnelTestResult {
                        ok: false,
                        mode,
                        latency_ms: None,
                        doh_ok: false,
                        message: e,
                        doh_latency_ms: None,
                        doh_provider,
                        proxy_reachable,
                    };
                }
            };
            let started = Instant::now();
            let local_ports = state.bound_proxy_ports_snapshot();
            if let Ok(stream) =
                connect_via_upstream_ports(&upstream_cfg, "ipwho.is", 443, &state.doh, &local_ports)
                    .await
            {
                if let Some(tls) = connect_tls_probe(stream, "ipwho.is").await {
                    if let Some((ip, cc, name)) = probe_geo_stream(tls, "ipwho.is", "/").await {
                        let ms = started.elapsed().as_millis() as u64;
                        let msg = match (cc, name) {
                            (Some(c), Some(n)) => format!("Proxy exit: {ip} ({c} · {n})"),
                            (Some(c), None) => format!("Proxy exit: {ip} ({c})"),
                            _ => format!("Proxy exit IP: {ip}"),
                        };
                        return TunnelTestResult {
                            ok: proxy_reachable,
                            mode,
                            latency_ms: Some(ms),
                            doh_ok: true,
                            message: if proxy_reachable {
                                msg
                            } else {
                                "Local proxy unreachable".into()
                            },
                            doh_latency_ms: None,
                            doh_provider,
                            proxy_reachable,
                        };
                    }
                }
            }
            if let Ok(stream) = connect_via_upstream_ports(
                &upstream_cfg,
                "api.ipify.org",
                443,
                &state.doh,
                &local_ports,
            )
            .await
            {
                if let Some(tls) = connect_tls_probe(stream, "api.ipify.org").await {
                    if let Some(ip) = probe_ipify_stream(tls, "api.ipify.org").await {
                        let ms = started.elapsed().as_millis() as u64;
                        return TunnelTestResult {
                            ok: proxy_reachable,
                            mode,
                            latency_ms: Some(ms),
                            doh_ok: true,
                            message: if proxy_reachable {
                                format!("Proxy exit IP: {ip}")
                            } else {
                                "Local proxy unreachable".into()
                            },
                            doh_latency_ms: None,
                            doh_provider,
                            proxy_reachable,
                        };
                    }
                }
            }
            match connect_via_upstream_ports(
                &upstream_cfg,
                "example.com",
                443,
                &state.doh,
                &local_ports,
            )
            .await
            {
                Ok(_) => {
                    let ms = started.elapsed().as_millis() as u64;
                    TunnelTestResult {
                        ok: proxy_reachable,
                        mode,
                        latency_ms: Some(ms),
                        doh_ok: true,
                        message: if proxy_reachable {
                            format!(
                                "Upstream proxy healthy ({})",
                                upstream_cfg.redacted_display()
                            )
                        } else {
                            "Local proxy unreachable".into()
                        },
                        doh_latency_ms: None,
                        doh_provider,
                        proxy_reachable,
                    }
                }
                Err(e) => TunnelTestResult {
                    ok: false,
                    mode,
                    latency_ms: None,
                    doh_ok: false,
                    message: format!("Upstream proxy check failed: {e}"),
                    doh_latency_ms: None,
                    doh_provider,
                    proxy_reachable,
                },
            }
        }
    }
}
