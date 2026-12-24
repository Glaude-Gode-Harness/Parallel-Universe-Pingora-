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
const ALLOWED_PREFIXES: &[&str] = &["/v1/responses", "/v1/files", "/v1/vector_stores"];

#[derive(Clone)]
struct GatewayConfig {
    listen: String,
    upstream: String,
    tls: bool,
    sni: String,
    host_header: String,
    api_key: String,
    client_token: Option<String>,
}

impl GatewayConfig {
    fn from_env() -> std::result::Result<Self, String> {
        let listen = env::var("AIOS_GATEWAY_LISTEN").unwrap_or_else(|_| DEFAULT_LISTEN.to_string());
        let upstream = env::var("OPENAI_UPSTREAM").unwrap_or_else(|_| DEFAULT_UPSTREAM.to_string());
        let tls = env_bool("OPENAI_TLS", true);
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
        })
    }
}

fn env_bool(name: &str, default: bool) -> bool {
    match env::var(name) {
        Ok(value) => match value.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => true,
            "0" | "false" | "no" | "off" => false,
            _ => default,
        },
        Err(_) => default,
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

/// Whether a request path is one the gateway may carry to OpenAI.
fn allowed_path(path: &str) -> bool {
    ALLOWED_PREFIXES.iter().any(|prefix| {
        path == *prefix
            || path
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('/'))
    })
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
        _session: &mut Session,
        upstream_request: &mut RequestHeader,
        _ctx: &mut Self::CTX,
    ) -> Result<()> {
        // Only this container's configured credential goes upstream. A caller's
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
    use super::{allowed_path, constant_time_eq, token_matches, upstream_host};

    #[test]
    fn accepts_only_the_allowed_openai_prefixes() {
        assert!(allowed_path("/v1/responses"));
        assert!(allowed_path("/v1/responses/resp_123"));
        assert!(allowed_path("/v1/files/file_123/content"));
        assert!(allowed_path("/v1/vector_stores"));

        assert!(!allowed_path("/v1/responsesx"));
        assert!(!allowed_path("/v1/chat/completions"));
        assert!(!allowed_path("/v1"));
        assert!(!allowed_path("/admin"));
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
