//! HTTP connection lifecycle, header pre-validation, and route dispatch.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use http::{Method, StatusCode};
use tokio::io::BufReader;
use tokio::net::TcpStream;

use crate::http_proto::{
    extract_bearer_token, json_error, json_resp, max_body_limit_for_route, read_http_body,
    read_http_request_head_with_timeout, write_http_response, HttpResponse, ParsedRequest,
    ParsedRequestHead,
};
use crate::namespace::{
    check_checkpoint_if_match, handle_get_checkpoint, handle_get_send_tab, handle_post_send_tab,
    handle_pull_deltas, handle_push_delta, handle_put_checkpoint,
};
use crate::pairing::{
    handle_pair_create, handle_pair_delete, handle_pair_get_msg, handle_pair_post_msg,
};
use crate::rate_limit::extract_client_ip;
use crate::storage::validate_path_segment;
use crate::SyncServerState;

pub(crate) async fn send_503_and_drop(stream: TcpStream, reason: &str) {
    let (_, mut write_half) = stream.into_split();
    let mut resp = json_error(StatusCode::SERVICE_UNAVAILABLE, reason);
    resp.headers
        .push(("Retry-After".to_string(), "5".to_string()));
    let _ = tokio::time::timeout(
        Duration::from_millis(500),
        write_http_response(&mut write_half, resp, false),
    )
    .await;
}

fn method_not_allowed(allow: &str) -> HttpResponse {
    let mut resp = json_error(StatusCode::METHOD_NOT_ALLOWED, "method not allowed");
    resp.headers.push(("Allow".to_string(), allow.to_string()));
    resp
}

fn rate_limited_response(msg: &str, retry_secs: u64) -> HttpResponse {
    let mut resp = json_error(StatusCode::TOO_MANY_REQUESTS, msg);
    resp.headers
        .push(("Retry-After".to_string(), retry_secs.to_string()));
    resp
}

async fn prevalidate_request_head(
    head: &ParsedRequestHead,
    client_ip: IpAddr,
    state: &Arc<SyncServerState>,
) -> Result<(), HttpResponse> {
    if head.path == "/health" {
        return if head.method == Method::GET {
            Ok(())
        } else {
            Err(method_not_allowed("GET"))
        };
    }

    if head.path == "/v2/pair/create" {
        if head.method != Method::POST {
            return Err(method_not_allowed("POST"));
        }
        if let Err(retry_secs) = state.check_pair_create_ip_rate_limit(client_ip, state.now_ms()) {
            return Err(rate_limited_response(
                "pairing room creation rate limit exceeded",
                retry_secs,
            ));
        }
        let max_body =
            max_body_limit_for_route(&state.config, &head.method, &head.path, &head.headers);
        if head.content_length > max_body {
            return Err(json_error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "payload exceeds route size cap",
            ));
        }
        return Ok(());
    }

    if let Some(rest) = head.path.strip_prefix("/v2/pair/") {
        if let Some(room_id) = rest.strip_suffix("/msg") {
            if !validate_path_segment(room_id) {
                return Err(json_error(StatusCode::BAD_REQUEST, "invalid room_id"));
            }
            if let Err(retry_secs) = state.check_pair_ops_ip_rate_limit(client_ip, state.now_ms()) {
                return Err(rate_limited_response(
                    "pairing API rate limit exceeded",
                    retry_secs,
                ));
            }
            if head.headers.contains_key("x-pairing-code") {
                return Err(json_error(
                    StatusCode::BAD_REQUEST,
                    "legacy X-Pairing-Code header is rejected; authenticate with X-Pairing-Token",
                ));
            }
            match head.method {
                Method::GET | Method::POST => {
                    let has_tok = head
                        .headers
                        .get("x-pairing-token")
                        .and_then(|v| v.to_str().ok())
                        .is_some_and(|s| !s.trim().is_empty());
                    if !has_tok {
                        return Err(json_error(
                            StatusCode::UNAUTHORIZED,
                            "missing X-Pairing-Token",
                        ));
                    }
                }
                _ => return Err(method_not_allowed("GET, POST")),
            }
            let max_body =
                max_body_limit_for_route(&state.config, &head.method, &head.path, &head.headers);
            if head.content_length > max_body {
                return Err(json_error(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "payload exceeds route size cap",
                ));
            }
            return Ok(());
        } else if !rest.contains('/') {
            if !validate_path_segment(rest) {
                return Err(json_error(StatusCode::BAD_REQUEST, "invalid room_id"));
            }
            if let Err(retry_secs) = state.check_pair_ops_ip_rate_limit(client_ip, state.now_ms()) {
                return Err(rate_limited_response(
                    "pairing API rate limit exceeded",
                    retry_secs,
                ));
            }
            if head.method != Method::DELETE {
                return Err(method_not_allowed("DELETE"));
            }
            if head.headers.contains_key("x-pairing-code") {
                return Err(json_error(
                    StatusCode::BAD_REQUEST,
                    "legacy X-Pairing-Code header is rejected; authenticate with X-Pairing-Token",
                ));
            }
            let has_tok = head
                .headers
                .get("x-pairing-token")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|s| !s.trim().is_empty());
            if !has_tok {
                return Err(json_error(
                    StatusCode::UNAUTHORIZED,
                    "missing X-Pairing-Token",
                ));
            }
            return Ok(());
        }
    }

    if let Some(rest) = head.path.strip_prefix("/v2/ns/") {
        if let Some((ns, resource)) = rest.split_once('/') {
            if !validate_path_segment(ns) {
                return Err(json_error(StatusCode::BAD_REQUEST, "invalid namespace_id"));
            }
            if let Err(retry_secs) = state.check_ns_ip_rate_limit(client_ip, state.now_ms()) {
                return Err(rate_limited_response(
                    "namespace API rate limit exceeded",
                    retry_secs,
                ));
            }
            let allow_create = match (resource, &head.method) {
                ("deltas", &Method::POST)
                | ("checkpoint", &Method::PUT)
                | ("send-tab", &Method::POST) => true,
                ("deltas", &Method::GET)
                | ("checkpoint", &Method::GET)
                | ("send-tab", &Method::GET) => false,
                ("deltas", _) => return Err(method_not_allowed("GET, POST")),
                ("checkpoint", _) => return Err(method_not_allowed("GET, PUT")),
                ("send-tab", _) => return Err(method_not_allowed("GET, POST")),
                _ => return Err(json_error(StatusCode::NOT_FOUND, "not found")),
            };

            let Some(bearer) = extract_bearer_token(&head.headers) else {
                return Err(json_error(
                    StatusCode::UNAUTHORIZED,
                    "missing Bearer authorization",
                ));
            };
            let existing_meta = state.pre_authorize_ns(ns, &bearer, allow_create).await?;

            if resource == "checkpoint" && head.method == Method::PUT {
                check_checkpoint_if_match(
                    &head.headers,
                    existing_meta
                        .as_ref()
                        .and_then(|m| m.checkpoint_etag.as_deref()),
                )?;
            }

            let max_body =
                max_body_limit_for_route(&state.config, &head.method, &head.path, &head.headers);
            if head.content_length > max_body {
                return Err(json_error(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "payload exceeds route size cap",
                ));
            }
            return Ok(());
        }
    }

    Err(json_error(StatusCode::NOT_FOUND, "not found"))
}

pub(crate) async fn handle_connection(
    stream: TcpStream,
    peer_ip: IpAddr,
    state: Arc<SyncServerState>,
) -> std::io::Result<()> {
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut is_keep_alive_idle = false;
    loop {
        match read_http_request_head_with_timeout(&mut reader, is_keep_alive_idle).await {
            Ok(Some(head)) => {
                let client_ip =
                    extract_client_ip(peer_ip, &head.headers, &state.config.trusted_proxies);
                if let Err(err_resp) = prevalidate_request_head(&head, client_ip, &state).await {
                    // Reject before reading/buffering body; close connection so unread body bytes
                    // cannot be interpreted as a subsequent request.
                    write_http_response(&mut write_half, err_resp, false).await?;
                    break;
                }
                match read_http_body(&mut reader, head, &state.config).await {
                    Ok(req) => {
                        let keep_alive = req.keep_alive;
                        let resp = dispatch_request(req, &state).await;
                        write_http_response(&mut write_half, resp, keep_alive).await?;
                        if !keep_alive {
                            break;
                        }
                        is_keep_alive_idle = true;
                    }
                    Err(err_resp) => {
                        write_http_response(&mut write_half, err_resp, false).await?;
                        break;
                    }
                }
            }
            Ok(None) => break,
            Err(err_resp) => {
                write_http_response(&mut write_half, err_resp, false).await?;
                break;
            }
        }
    }
    Ok(())
}

async fn dispatch_request(req: ParsedRequest, state: &Arc<SyncServerState>) -> HttpResponse {
    if req.path == "/health" {
        return if req.method == Method::GET {
            json_resp(
                StatusCode::OK,
                serde_json::json!({
                    "status": "ok",
                    "service": "aether-sync-server",
                    "version": 2,
                    "timestampMs": state.now_ms(),
                }),
            )
        } else {
            method_not_allowed("GET")
        };
    }

    if req.path == "/v2/pair/create" {
        return if req.method == Method::POST {
            handle_pair_create(req, state).await
        } else {
            method_not_allowed("POST")
        };
    }

    if let Some(rest) = req.path.strip_prefix("/v2/pair/") {
        if let Some(room_id) = rest.strip_suffix("/msg") {
            let room_id = room_id.to_string();
            if !validate_path_segment(&room_id) {
                return json_error(StatusCode::BAD_REQUEST, "invalid room_id");
            }
            return match req.method {
                Method::POST => handle_pair_post_msg(req, state, &room_id).await,
                Method::GET => handle_pair_get_msg(req, state, &room_id).await,
                _ => method_not_allowed("GET, POST"),
            };
        } else if !rest.contains('/') {
            let room_id = rest.to_string();
            if !validate_path_segment(&room_id) {
                return json_error(StatusCode::BAD_REQUEST, "invalid room_id");
            }
            return if req.method == Method::DELETE {
                handle_pair_delete(req, state, &room_id).await
            } else {
                method_not_allowed("DELETE")
            };
        }
    }

    if let Some(rest) = req.path.strip_prefix("/v2/ns/") {
        if let Some((ns, resource)) = rest.split_once('/') {
            let ns = ns.to_string();
            let resource = resource.to_string();
            if !validate_path_segment(&ns) {
                return json_error(StatusCode::BAD_REQUEST, "invalid namespace_id");
            }
            return match (resource.as_str(), req.method.clone()) {
                ("deltas", Method::POST) => handle_push_delta(req, state, &ns).await,
                ("deltas", Method::GET) => handle_pull_deltas(req, state, &ns).await,
                ("checkpoint", Method::PUT) => handle_put_checkpoint(req, state, &ns).await,
                ("checkpoint", Method::GET) => handle_get_checkpoint(req, state, &ns).await,
                ("send-tab", Method::POST) => handle_post_send_tab(req, state, &ns).await,
                ("send-tab", Method::GET) => handle_get_send_tab(req, state, &ns).await,
                ("deltas", _) => method_not_allowed("GET, POST"),
                ("checkpoint", _) => method_not_allowed("GET, PUT"),
                ("send-tab", _) => method_not_allowed("GET, POST"),
                _ => json_error(StatusCode::NOT_FOUND, "not found"),
            };
        }
    }

    json_error(StatusCode::NOT_FOUND, "not found")
}
