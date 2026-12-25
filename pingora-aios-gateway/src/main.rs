//! Pingora request-manager container for the AI OS OpenAI Responses path.
//!
//! This is the network-plane slice: it holds the OpenAI credential, limits which
//! calls may cross the container, sets the upstream Host/TLS identity, and lets
//! Pingora manage downstream/upstream connections and streaming. The gated
//! worker sequence and the database/commit steps belong to the control plane
//! that calls this gateway.

use async_trait::async_trait;
use bytes::Bytes;
use log::{info, warn};
use std::env;
use std::time::Duration;

use pingora_core::server::Server;
use pingora_core::upstreams::peer::HttpPeer;
use pingora_core::Result;
use pingora_http::{RequestHeader, ResponseHeader};
use pingora_proxy::{http_proxy_service, ProxyHttp, Session};

const DEFAULT_LISTEN: &str = "0.0.0.0:8080";
const DEFAULT_UPSTREAM: &str = "api.openai.com:443";
const HEALTH_PATH: &str = "/health";
const CLIENT_TOKEN_HEADER: &str = "x-aios-gateway-token";
const HEALTH_BODY: &str =
    "{\"ok\":true,\"service\":\"pingora-aios-gateway\",\"responses_api\":true}\n";
const NOT_FOUND_BODY: &str =
    "{\"error\":\"not_found\",\"message\":\"only the OpenAI Responses path is exposed\"}\n";
const UNAUTHORIZED_BODY: &str = "{\"error\":\"unauthorized\"}\n";

// OpenAI paths this gateway is allowed to carry. The Responses API is the core
// language path; Files and Vector Stores are needed when a Response refers to
// uploaded files. Everything else is refused before the credential is added.
//
// Files and Vector Stores are shared state in the single OpenAI organization:
// any caller with the gateway token can list/read every file and vector store
// there, including GET /v1/files/{id}/content. This gateway is single-tenant
// (Phase 1) and must not be exposed to multiple callers.
const ALLOWED_PREFIXES: &[&str] = &["/v1/responses", "/v1/files", "/v1/vector_stores"];

// Largest request body accepted before Pingora buffers it and before any byte
// is forwarded to OpenAI. `AIOS_GATEWAY_MAX_BODY_BYTES=0` disables the cap
// (unlimited; the body is streamed instead of buffered).
const DEFAULT_MAX_BODY_BYTES: usize = 16 * 1024 * 1024;
// Deadline for reading/buffering a request body under the cap. Pingora answers
// 408 when it expires. (No upstream exists yet during buffering.)
const BODY_BUFFER_TIMEOUT: Duration = Duration::from_secs(60);

// Hop-by-hop request fields that must never be forwarded upstream. Fields
// nominated by the caller's `Connection` header are stripped too. Pingora's
// standard upstream request policy strips these as well; the gateway keeps its
// own explicit list so the boundary guarantee does not depend on that policy.
const HOP_BY_HOP_HEADERS: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-connection",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

#[derive(Clone)]
struct GatewayConfig {
    listen: String,
    upstream: String,
    tls: bool,
    sni: String,
    host_header: String,
    api_key: String,
    client_token: Option<String>,
    /// `None` means unlimited (AIOS_GATEWAY_MAX_BODY_BYTES=0): no buffering, no cap.
    max_body_bytes: Option<usize>,
}

impl GatewayConfig {
    fn from_env() -> std::result::Result<Self, String> {
        let listen = env::var("AIOS_GATEWAY_LISTEN").unwrap_or_else(|_| DEFAULT_LISTEN.to_string());
        let upstream = env::var("OPENAI_UPSTREAM").unwrap_or_else(|_| DEFAULT_UPSTREAM.to_string());
        let tls = env_bool("OPENAI_TLS", true);
        let max_body_bytes =
            env_max_body_bytes("AIOS_GATEWAY_MAX_BODY_BYTES", DEFAULT_MAX_BODY_BYTES);
        let host = upstream_host(&upstream)
            .ok_or_else(|| "OPENAI_UPSTREAM must be a host:port pair".to_string())?;
        let sni = env::var("OPENAI_SNI").unwrap_or_else(|_| host.clone());
        let host_header = env::var("OPENAI_HOST").unwrap_or(host);
        let api_key = env::var("OPENAI_API_KEY")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| {
                "OPENAI_API_KEY is required; provide it through the host credential seam"
                    .to_string()
            })?;
        let client_token = env::var("AIOS_GATEWAY_CLIENT_TOKEN")
            .ok()
            .filter(|value| !value.is_empty());

        Ok(Self {
            listen,
            upstream,
            tls,
            sni,
            host_header,
            api_key,
            client_token,
            max_body_bytes,
        })
    }
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Read a boolean env var. An unrecognized value is a configuration typo: warn
/// and keep the documented default instead of silently treating it as `false`.
/// The raw value is not echoed (only the variable name and the fallback), so no
/// credential or deployment detail can leak into the logs.
fn env_bool(name: &str, default: bool) -> bool {
    match env::var(name) {
        Ok(value) => match parse_bool(&value) {
            Some(parsed) => parsed,
            None => {
                warn!("{name} has an unrecognized boolean value; using default {default}");
                default
            }
        },
        Err(_) => default,
    }
}

/// Read the request body cap. Absent -> default; `0` -> `None` (unlimited, body
/// streamed, no cap); a malformed value warns and falls back to the default
/// (never to "unlimited" by accident).
fn env_max_body_bytes(name: &str, default: usize) -> Option<usize> {
    match env::var(name) {
        Err(_) => Some(default),
        Ok(value) => match value.trim().parse::<usize>() {
            Ok(0) => {
                warn!("{name}=0: request body size cap disabled (unlimited; bodies are streamed)");
                None
            }
            Ok(bytes) => Some(bytes),
            Err(_) => {
                warn!("{name} has an unrecognized byte count; using default {default} bytes");
                Some(default)
            }
        },
    }
}

/// The registration part of a host:port upstream, without brackets or a port.
fn upstream_host(upstream: &str) -> Option<String> {
    let trimmed = upstream.trim();
    if trimmed.is_empty() || trimmed.contains('/') {
        return None;
    }
    let host = trimmed
        .strip_prefix('[')
        .and_then(|rest| rest.split(']').next())
        .or_else(|| trimmed.rsplit_once(':').map(|(host, _)| host))?;
    (!host.is_empty()).then(|| host.to_string())
}

/// Whether a path is a literal, un-normalizable path segment sequence.
///
/// Traversal defence (owner review, 2026-12-24): the allowlist is checked on a
/// literal path — no `.` or `..` segment, no percent-encoding (`%2e%2e`, `..%2f`,
/// `%2f`, double-encoded chains, ...), no backslash, no control character and no
/// empty interior segment (`//`). This is what stops `/v1/responses/../chat/completions`
/// (and encoded variants) from passing the prefix check here and then being
/// normalised to a different OpenAI route by an upstream server. Query strings
/// are not part of `uri.path()` and are unaffected.
fn path_is_clean(path: &str) -> bool {
    if !path.starts_with('/') {
        return false;
    }
    if path.contains("//") {
        return false;
    }
    if path
        .bytes()
        .any(|byte| byte < 0x20 || byte == 0x7f || byte == b'\\' || byte == b'%')
    {
        return false;
    }
    !path
        .split('/')
        .any(|segment| segment == "." || segment == "..")
}

/// Whether a request path is one the gateway may carry to OpenAI.
fn allowed_path(path: &str) -> bool {
    path_is_clean(path)
        && ALLOWED_PREFIXES.iter().any(|prefix| {
            path == *prefix
                || path
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
}

/// Remove hop-by-hop request fields, and every field nominated by the caller's
/// `Connection` header, before the request goes upstream. The configured
/// `Authorization` and `Host` are inserted afterwards, so a nomination of those
/// names cannot survive either.
fn strip_hop_by_hop_headers(req: &mut RequestHeader) {
    let mut nominated: Vec<String> = Vec::new();
    for value in req.headers.get_all("connection").iter() {
        if let Ok(text) = value.to_str() {
            for token in text.split(',') {
                let name = token.trim().to_ascii_lowercase();
                // Skip empty tokens and pseudo-headers (HTTP/2 only, never valid here).
                if !name.is_empty() && !name.starts_with(':') {
                    nominated.push(name);
                }
            }
        }
    }
    for name in HOP_BY_HOP_HEADERS
        .iter()
        .copied()
        .chain(nominated.iter().map(String::as_str))
    {
        req.remove_header(name);
    }
}

/// Constant-time byte comparison for the optional caller token.
fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut different = 0u8;
    for (a, b) in left.iter().zip(right) {
        different |= a ^ b;
    }
    different == 0
}

/// Constant-time token check. The token is an optional container-side guard;
/// the Cloudflare Worker/Container binding remains the primary access boundary.
fn token_matches(provided: Option<&str>, expected: &str) -> bool {
    !expected.is_empty()
        && provided.is_some_and(|value| constant_time_eq(value.as_bytes(), expected.as_bytes()))
}

fn client_token_from(req: &RequestHeader) -> Option<&str> {
    req.headers
        .get(CLIENT_TOKEN_HEADER)
        .and_then(|value| value.to_str().ok())
}

async fn write_json(session: &mut Session, status: u16, body: Bytes) -> Result<()> {
    let mut header = ResponseHeader::build(status, None).unwrap();
    header
        .insert_header("Content-Type", "application/json; charset=utf-8")
        .unwrap();
    header
        .insert_header("Content-Length", body.len().to_string())
        .unwrap();
    header.insert_header("Cache-Control", "no-store").unwrap();
    session
        .write_response_header(Box::new(header), false)
        .await?;
    session.write_response_body(Some(body), true).await
}

struct Gateway {
    config: GatewayConfig,
}

#[async_trait]
impl ProxyHttp for Gateway {
    type CTX = ();

    fn new_ctx(&self) -> Self::CTX {}

    /// Buffer the full request body up to `AIOS_GATEWAY_MAX_BODY_BYTES` before
    /// `request_filter` / `upstream_peer`, so an oversized body is answered with
    /// 413 before any upstream connection or byte is made. `None` (cap 0 /
    /// unlimited) streams the body without buffering or a cap.
    fn early_request_body_buffer_limit(
        &self,
        _session: &Session,
        _ctx: &Self::CTX,
    ) -> Option<usize> {
        self.config.max_body_bytes
    }

    /// Bound the body-buffering phase so a slow upload under the cap cannot hold
    /// a request open forever; Pingora answers 408 when the deadline expires.
    fn early_request_body_buffer_timeout(
        &self,
        _session: &Session,
        _ctx: &Self::CTX,
    ) -> Option<Duration> {
        self.config.max_body_bytes.map(|_| BODY_BUFFER_TIMEOUT)
    }

    async fn request_filter(&self, session: &mut Session, _ctx: &mut Self::CTX) -> Result<bool> {
        let path = session.req_header().uri.path().to_string();
        if path == HEALTH_PATH {
            write_json(session, 200, Bytes::from_static(HEALTH_BODY.as_bytes())).await?;
            return Ok(true);
        }

        if !allowed_path(&path) {
            write_json(session, 404, Bytes::from_static(NOT_FOUND_BODY.as_bytes())).await?;
            return Ok(true);
        }

        if let Some(expected) = &self.config.client_token {
            let provided = client_token_from(session.req_header());
            if !token_matches(provided, expected) {
                write_json(
                    session,
                    401,
                    Bytes::from_static(UNAUTHORIZED_BODY.as_bytes()),
                )
                .await?;
                return Ok(true);
            }
        }

        Ok(false)
    }

    async fn upstream_peer(
        &self,
        _session: &mut Session,
        _ctx: &mut Self::CTX,
    ) -> Result<Box<HttpPeer>> {
        let peer = HttpPeer::new(
            self.config.upstream.as_str(),
            self.config.tls,
            self.config.sni.clone(),
        )?;
        Ok(Box::new(peer))
    }

    async fn upstream_request_filter(
        &self,
        session: &mut Session,
        upstream_request: &mut RequestHeader,
        _ctx: &mut Self::CTX,
    ) -> Result<()> {
        // 1. Explicitly strip hop-by-hop fields and Connection nominations. This
        //    does not rely on Pingora's upstream request policy alone.
        strip_hop_by_hop_headers(upstream_request);

        // 2. Under the body cap the request body was buffered before the filters,
        //    so send an explicit Content-Length and never forward the caller's
        //    Transfer-Encoding/Trailer. With the cap disabled (streaming) Pingora
        //    re-frames the body with its own chunked Transfer-Encoding.
        if let Some(body) = session.get_buffered_body() {
            if !body.is_empty() {
                upstream_request.remove_header("transfer-encoding");
                upstream_request.remove_header("trailer");
                upstream_request
                    .insert_header("content-length", body.len().to_string())
                    .unwrap();
            }
        }

        // 3. Only this container's configured credential goes upstream. A caller's
        // Authorization, cookies and container token never reach OpenAI.
        upstream_request.remove_header("authorization");
        upstream_request.remove_header("cookie");
        upstream_request.remove_header("proxy-authorization");
        upstream_request.remove_header(CLIENT_TOKEN_HEADER);
        upstream_request
            .insert_header("authorization", format!("Bearer {}", self.config.api_key))
            .unwrap();
        upstream_request
            .insert_header("host", self.config.host_header.as_str())
            .unwrap();
        Ok(())
    }

    async fn logging(
        &self,
        session: &mut Session,
        _error: Option<&pingora_core::Error>,
        _ctx: &mut Self::CTX,
    ) {
        // Never log headers, prompts, request bodies or the credential.
        let status = session
            .response_written()
            .map_or(0, |response| response.status.as_u16());
        let method = session.req_header().method.as_str();
        let path = session.req_header().uri.path();
        if status >= 500 {
            warn!("{method} {path} -> {status}");
        } else {
            info!("{method} {path} -> {status}");
        }
    }
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let config = match GatewayConfig::from_env() {
        Ok(config) => config,
        Err(error) => {
            eprintln!("aios-gateway: {error}");
            std::process::exit(2);
        }
    };

    info!(
        "starting Pingora Responses gateway on {} -> {} (tls={})",
        config.listen, config.upstream, config.tls
    );

    let listen = config.listen.clone();
    let mut server = Server::new(None).expect("failed to create Pingora server");
    server.bootstrap();

    let mut proxy = http_proxy_service(&server.configuration, Gateway { config });
    proxy.add_tcp(&listen);
    server.add_service(proxy);
    server.run_forever();
}

#[cfg(test)]
mod tests {
    use super::{
        allowed_path, constant_time_eq, parse_bool, strip_hop_by_hop_headers, token_matches,
        upstream_host,
    };
    use pingora_http::RequestHeader;

    #[test]
    fn accepts_only_the_allowed_openai_prefixes() {
        assert!(allowed_path("/v1/responses"));
        assert!(allowed_path("/v1/responses/"));
        assert!(allowed_path("/v1/responses/resp_123"));
        assert!(allowed_path("/v1/files"));
        assert!(allowed_path("/v1/files/file_123/content"));
        assert!(allowed_path("/v1/vector_stores"));
        assert!(allowed_path("/v1/vector_stores/vs_123/files"));

        assert!(!allowed_path("/v1/responsesx"));
        assert!(!allowed_path("/v1/chat/completions"));
        assert!(!allowed_path("/v1"));
        assert!(!allowed_path("/admin"));

        // Traversal (owner review 2026-12-24): a prefix match is not enough when
        // the path contains `.`/`..` segments or encoded dot segments/separators.
        for path in [
            "/v1/responses/../chat/completions",
            "/v1/responses/./chat/completions",
            "/v1/responses/..%2fchat/completions",
            "/v1/responses/%2e%2e/chat/completions",
            "/v1/responses/%2E%2E/chat/completions",
            "/v1/responses/%252e%252e/chat/completions",
            "/v1/files/../responses",
            "/v1/responses//chat/completions",
        ] {
            assert!(!allowed_path(path), "{path:?} must be refused");
        }
    }

    #[test]
    fn refuses_dot_segment_and_encoded_path_traversal() {
        // Owner review 2026-12-24: `/v1/responses/../chat/completions` used to
        // pass the prefix check. No path that a URL parser, proxy or upstream
        // decoder could normalise into a different route may pass.
        for path in [
            "/v1/responses/../chat/completions",
            "/v1/responses/../../chat/completions",
            "/v1/responses/./chat/completions",
            "/v1/responses/a/../chat/completions",
            "/v1/responses/..",
            "/v1/responses/.",
            "/v1/files/../responses",
            "/v1/files/file_123/../../chat/completions",
            "/v1/vector_stores/../files",
            "/v1/responses/../v1/files/foo",
            // Percent-encoded dot segments / separators (single and double encoded).
            "/v1/responses/%2e%2e/chat/completions",
            "/v1/responses/%2E%2E/chat/completions",
            "/v1/responses/..%2fchat/completions",
            "/v1/responses/%2e%2e%2fchat/completions",
            "/v1/responses/%2e./chat/completions",
            "/v1/responses/.%2e/chat/completions",
            "/v1/responses/%252e%252e/chat/completions",
            "/v1/responses/%2f",
            "/v1/responses/chat%2fcompletions",
            "/v1/responses/%00",
            "/v1/responses/%2e%2e%5cchat/completions",
            // Backslash, control characters, duplicate slashes, no leading slash.
            "/v1/responses\\..\\chat\\completions",
            "/v1/responses//chat/completions",
            "//v1/responses",
            "v1/responses",
            "../v1/responses",
            "/v1/responses/\u{0000}",
        ] {
            assert!(!allowed_path(path), "{path:?} must be refused");
        }
    }

    #[test]
    fn parses_booleans_and_treats_unknown_values_as_none() {
        for value in ["1", "true", "TRUE", " yes ", "On"] {
            assert_eq!(parse_bool(value), Some(true), "{value:?}");
        }
        for value in ["0", "false", "FALSE", " no ", "Off"] {
            assert_eq!(parse_bool(value), Some(false), "{value:?}");
        }
        for value in ["", "maybe", "2", "truthy", "yesno"] {
            assert_eq!(parse_bool(value), None, "{value:?}");
        }
    }

    #[test]
    fn strips_hop_by_hop_headers_and_connection_nominations() {
        let mut req = RequestHeader::build("POST", b"/v1/responses", None).expect("request header");
        for (name, value) in [
            ("connection", "keep-alive, x-hop-custom"),
            ("keep-alive", "timeout=5"),
            ("proxy-connection", "keep-alive"),
            ("proxy-authenticate", "Basic abc"),
            ("proxy-authorization", "Basic def"),
            ("te", "trailers"),
            ("trailer", "x-trailer"),
            ("transfer-encoding", "chunked"),
            ("upgrade", "websocket"),
            ("x-hop-custom", "nominated-by-connection"),
            ("x-keep", "kept"),
        ] {
            req.insert_header(name, value).expect("insert test header");
        }

        strip_hop_by_hop_headers(&mut req);

        for name in [
            "connection",
            "keep-alive",
            "proxy-connection",
            "proxy-authenticate",
            "proxy-authorization",
            "te",
            "trailer",
            "transfer-encoding",
            "upgrade",
            "x-hop-custom",
        ] {
            assert!(
                req.headers.get(name).is_none(),
                "{name} must be stripped before upstream"
            );
        }
        assert_eq!(
            req.headers
                .get("x-keep")
                .and_then(|value| value.to_str().ok()),
            Some("kept"),
            "ordinary caller headers are preserved"
        );
    }

    #[test]
    fn extracts_upstream_hosts_and_refuses_urls() {
        assert_eq!(
            upstream_host("api.openai.com:443").as_deref(),
            Some("api.openai.com")
        );
        assert_eq!(
            upstream_host("127.0.0.1:8081").as_deref(),
            Some("127.0.0.1")
        );
        assert_eq!(upstream_host("[::1]:8081").as_deref(), Some("::1"));
        assert_eq!(upstream_host("no-port"), None);
        assert_eq!(upstream_host("https://api.openai.com/v1"), None);
        assert_eq!(upstream_host(""), None);
    }

    #[test]
    fn compares_the_optional_client_token_without_defaulting_to_allow() {
        assert!(token_matches(Some("secret"), "secret"));
        assert!(!token_matches(Some("secret"), "other"));
        assert!(!token_matches(Some("secret"), "secreT"));
        assert!(!token_matches(Some("short"), "longer"));
        assert!(!token_matches(None, "secret"));
        assert!(!token_matches(Some(""), ""));
    }

    #[test]
    fn compares_token_bytes_in_constant_time_shape() {
        assert!(constant_time_eq(b"same-length", b"same-length"));
        assert!(!constant_time_eq(b"same-length", b"same-lengtH"));
        assert!(!constant_time_eq(b"short", b"longer"));
        assert!(!constant_time_eq(b"", b"x"));
    }
}
