//! Repeatable local end-to-end test for the Pingora AI OS gateway.
//!
//! No real OpenAI call is made. A local mock HTTP upstream stands in for
//! `api.openai.com` and the gateway binary is started with a dummy
//! `OPENAI_API_KEY`, `OPENAI_TLS=false` and an ephemeral loopback listener.
//! Every gateway child process is killed and waited on before the test
//! returns (including on panic, through the `Drop` guard).
//!
//! Run from the workspace root:
//!
//! ```sh
//! cargo test -p pingora-aios-gateway --no-default-features --test e2e_mock_upstream -- --nocapture
//! cargo test -p pingora-aios-gateway --features tls --test e2e_mock_upstream -- --nocapture
//! ```
//!
//! What is proven:
//! - `GET /health` answers locally and never reaches the upstream.
//! - Only `/v1/responses`, `/v1/files` and `/v1/vector_stores` prefixes are
//!   carried; other paths and a wrong/missing gateway client token are refused
//!   before the upstream is contacted.
//! - Path traversal is refused (owner review, 2026-12-24): raw `.`/`..`
//!   segments, encoded dot segments (`%2e%2e`), encoded separators (`..%2f`,
//!   `%2f`), double-encoded forms, backslashes, control characters and `//`
//!   never pass the allowlist, and allowed prefixes with query strings still
//!   work.
//! - Hop-by-hop request fields (`Connection`, `Keep-Alive`, `Proxy-Connection`,
//!   `Proxy-Authenticate`, `Proxy-Authorization`, `TE`, `Trailer`,
//!   `Transfer-Encoding`, `Upgrade`) and any field nominated by `Connection`
//!   never reach the upstream; a buffered body is framed with Content-Length and
//!   a chunked caller body is forwarded intact without the caller's framing
//!   headers.
//! - A request body over `AIOS_GATEWAY_MAX_BODY_BYTES` (default 16 MiB) gets a
//!   413 before the upstream is contacted (Content-Length declared, actual
//!   Content-Length or chunked); `AIOS_GATEWAY_MAX_BODY_BYTES=0` disables the cap
//!   (unlimited, streamed) and logs that explicitly.
//! - Unrecognized `OPENAI_TLS` / `AIOS_GATEWAY_MAX_BODY_BYTES` values warn and
//!   fall back to the documented default without echoing the raw value.
//! - The caller's `Authorization`, `Cookie`, `Proxy-Authorization` and
//!   `x-aios-gateway-token` never reach the upstream; the configured
//!   `OPENAI_API_KEY` is substituted as `Authorization: Bearer ...`.
//! - The configured `OPENAI_HOST` is sent upstream instead of the caller's
//!   `Host`; ordinary caller headers, query strings and bodies are forwarded.
//! - Normal JSON responses, SSE responses (incrementally, before the upstream
//!   finishes), upstream error statuses and an unavailable upstream (502) all
//!   return to the caller.
//! - Gateway logs contain method/path/status only: no key, token, caller
//!   credential, cookie or prompt text.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const DUMMY_API_KEY: &str = "dummy-openai-key-not-a-real-secret-7f3a";
const CLIENT_TOKEN: &str = "test-client-token-not-a-real-secret-9c2e";
const OPENAI_HOST: &str = "api.openai.test";
const CLIENT_COOKIE: &str = "aios_session=cookie-secret-4b8d";
const CALLER_AUTH: &str = "Bearer caller-supplied-secret-1d5f";
const PROXY_AUTH: &str = "Basic cHJveHk6c2VjcmV0";

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    listener.local_addr().expect("local addr").port()
}

/// Ephemeral port that is not one of `excluded`. Callers hold `TEST_SERIAL`,
/// so two tests cannot pick the same loopback port while starting gateways.
fn free_port_excluding(excluded: &[u16]) -> u16 {
    for _ in 0..100 {
        let port = free_port();
        if !excluded.contains(&port) {
            return port;
        }
    }
    panic!("could not find a free loopback port distinct from {excluded:?}");
}

/// A loopback port known to refuse connections right now.
fn closed_port(excluded: &[u16]) -> u16 {
    let mut candidate = free_port_excluding(excluded);
    for _ in 0..50 {
        let addr: SocketAddr = format!("127.0.0.1:{candidate}").parse().unwrap();
        if TcpStream::connect_timeout(&addr, Duration::from_millis(100)).is_err() {
            return candidate;
        }
        candidate = free_port_excluding(&[excluded, &[candidate]].concat());
    }
    panic!("could not find a closed loopback port");
}

/// Gateways bind to ports picked before spawn. Running the four tests in
/// parallel lets two tests pick the same ephemeral port, so one gateway fails
/// to bind and health checks can hit the other test's gateway (observed as a
/// spurious 502 / wrong status). Serialising the tests keeps port selection and
/// process startup deterministic; each test still binds only loopback ports.
static TEST_SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    TEST_SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

// ---------------------------------------------------------------------------
// Mock upstream
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct CapturedRequest {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl CapturedRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn header_count(&self, name: &str) -> usize {
        self.headers
            .iter()
            .filter(|(key, _)| key.eq_ignore_ascii_case(name))
            .count()
    }
}

const MOCK_JSON: &str =
    "{\"id\":\"resp_mock_1\",\"object\":\"response\",\"output_text\":\"mock-ok\"}\n";
const MOCK_FILE_JSON: &str =
    "{\"id\":\"file_mock_123\",\"object\":\"file\",\"content\":\"mock-file-content\"}\n";
const MOCK_ERROR_JSON: &str =
    "{\"error\":{\"type\":\"mock_upstream_error\",\"message\":\"rate limited by mock\"}}\n";

struct MockUpstream {
    addr: SocketAddr,
    captured: Arc<Mutex<Vec<CapturedRequest>>>,
    stop: Arc<AtomicBool>,
    /// Set by the test client as soon as it has decoded the first SSE event.
    sse_first_seen: Arc<AtomicBool>,
    /// Set by the mock when the client saw the first event before the mock
    /// sent the second one, i.e. the gateway streamed instead of buffering.
    sse_ack_observed: Arc<AtomicBool>,
    /// Transient `accept()` errors seen by the mock loop (Windows can report a
    /// reset from a client that closed before accept). Recorded for diagnostics.
    accept_errors: Arc<Mutex<Vec<String>>>,
    join: Option<JoinHandle<()>>,
}

impl MockUpstream {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock upstream");
        let addr = listener.local_addr().expect("mock local addr");
        listener.set_nonblocking(true).expect("nonblocking mock");

        let captured = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let sse_first_seen = Arc::new(AtomicBool::new(false));
        let sse_ack_observed = Arc::new(AtomicBool::new(false));
        let accept_errors = Arc::new(Mutex::new(Vec::new()));

        let thread_captured = Arc::clone(&captured);
        let thread_stop = Arc::clone(&stop);
        let thread_first_seen = Arc::clone(&sse_first_seen);
        let thread_ack = Arc::clone(&sse_ack_observed);
        let thread_errors = Arc::clone(&accept_errors);
        let join = thread::spawn(move || {
            while !thread_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _peer)) => handle_mock_connection(
                        stream,
                        &thread_captured,
                        &thread_first_seen,
                        &thread_ack,
                    ),
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => {
                        // A non-blocking accept on Windows can report a reset from
                        // a client that closed before accept. That is transient:
                        // record it and keep serving instead of dropping the mock.
                        thread_errors
                            .lock()
                            .expect("accept errors lock")
                            .push(format!("{:?}: {error}", error.kind()));
                        thread::sleep(Duration::from_millis(5));
                    }
                }
            }
        });

        Self {
            addr,
            captured,
            stop,
            sse_first_seen,
            sse_ack_observed,
            accept_errors,
            join: Some(join),
        }
    }

    fn requests(&self) -> Vec<CapturedRequest> {
        self.captured.lock().expect("captured lock").clone()
    }

    fn count(&self) -> usize {
        self.captured.lock().expect("captured lock").len()
    }

    fn sse_ack_observed(&self) -> bool {
        self.sse_ack_observed.load(Ordering::SeqCst)
    }

    fn sse_first_seen(&self) -> &AtomicBool {
        &self.sse_first_seen
    }

    fn accept_errors(&self) -> Vec<String> {
        self.accept_errors
            .lock()
            .expect("accept errors lock")
            .clone()
    }
}

impl Drop for MockUpstream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn write_chunk(stream: &mut TcpStream, data: &str) {
    let _ = write!(stream, "{:x}\r\n{}\r\n", data.len(), data);
    let _ = stream.flush();
}

fn write_json_response(stream: &mut TcpStream, status_line: &str, payload: &str, extra: &str) {
    let response = format!(
        "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}X-Mock-Upstream: yes\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

fn handle_mock_connection(
    mut stream: TcpStream,
    captured: &Mutex<Vec<CapturedRequest>>,
    sse_first_seen: &AtomicBool,
    sse_ack_observed: &AtomicBool,
) {
    // The listener is non-blocking so the mock can stop; on Windows an accepted
    // socket inherits that mode. A non-blocking read then returns WouldBlock
    // before the request bytes arrive, and closing the connection with no
    // response makes the gateway correctly report 502. Force the accepted
    // socket back to blocking before reading the request (on Unix accepted
    // sockets are already blocking, so this is a no-op there).
    stream
        .set_nonblocking(false)
        .expect("mock accepted socket must be blocking");
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let Ok(clone) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(clone);

    let mut request_line = String::new();
    match reader.read_line(&mut request_line) {
        Ok(0) => return,
        Ok(_) => {}
        Err(error) => {
            eprintln!("note: mock request-line read failed: {error}");
            return;
        }
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();

    let mut headers = Vec::new();
    let mut content_length = 0usize;
    let mut chunked = false;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) => {
                eprintln!("note: mock header read failed: {error}");
                break;
            }
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim().to_string();
            if name == "content-length" {
                content_length = value.parse().unwrap_or(0);
            } else if name == "transfer-encoding" {
                chunked = value.to_ascii_lowercase().contains("chunked");
            }
            headers.push((name, value));
        }
    }
    // The gateway forwards buffered bodies with Content-Length; with the body cap
    // disabled (streaming) it may re-frame a body as chunked. Support both so the
    // hop-by-hop and body-cap tests can inspect the exact bytes that arrived.
    let body = if chunked {
        match read_chunked(&mut reader, |_| {}) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(error) => {
                eprintln!("note: mock chunked body read failed: {error}");
                return;
            }
        }
    } else {
        let mut body = vec![0u8; content_length];
        if content_length > 0 {
            if let Err(error) = reader.read_exact(&mut body) {
                eprintln!("note: mock body read failed: {error}");
                return;
            }
        }
        String::from_utf8_lossy(&body).into_owned()
    };

    captured
        .lock()
        .expect("captured lock")
        .push(CapturedRequest {
            method,
            target: target.clone(),
            headers,
            body: body.clone(),
        });

    if body.contains("\"stream\":true") {
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nTransfer-Encoding: chunked\r\nX-Mock-Upstream: yes\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(head.as_bytes());
        write_chunk(
            &mut stream,
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"hel\"}\n\n",
        );
        // Only send the rest after the client has decoded the first event. If
        // the gateway buffered the whole upstream response this wait times out
        // and the test fails on `sse_acked`.
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut acked = false;
        while Instant::now() < deadline {
            if sse_first_seen.load(Ordering::SeqCst) {
                acked = true;
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        sse_ack_observed.store(acked, Ordering::SeqCst);
        write_chunk(
            &mut stream,
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"lo\"}\n\n",
        );
        write_chunk(&mut stream, "data: [DONE]\n\n");
        let _ = stream.write_all(b"0\r\n\r\n");
        let _ = stream.flush();
    } else if body.contains("\"mock_error\":true") {
        write_json_response(
            &mut stream,
            "429 Too Many Requests",
            MOCK_ERROR_JSON,
            "Retry-After: 1\r\n",
        );
    } else if target.starts_with("/v1/files/") {
        write_json_response(&mut stream, "200 OK", MOCK_FILE_JSON, "");
    } else {
        write_json_response(&mut stream, "200 OK", MOCK_JSON, "");
    }
}

// ---------------------------------------------------------------------------
// Minimal HTTP client (std only)
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct HttpResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl HttpResponse {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

fn open_request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
    timeout: Duration,
) -> std::io::Result<(u16, Vec<(String, String)>, BufReader<TcpStream>)> {
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5))?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;

    // The caller's Host is the gateway's own address; the gateway is expected
    // to replace it with OPENAI_HOST before the request reaches the upstream.
    let mut request = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
    if let Some(body) = body {
        request.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    if let Some(body) = body {
        request.push_str(body);
    }
    stream.write_all(request.as_bytes())?;
    stream.flush()?;

    let mut reader = BufReader::new(stream);
    let (status, response_headers) = read_head(&mut reader)?;
    Ok((status, response_headers, reader))
}

fn read_head(reader: &mut BufReader<TcpStream>) -> std::io::Result<(u16, Vec<(String, String)>)> {
    let mut status_line = String::new();
    if reader.read_line(&mut status_line)? == 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "empty HTTP response",
        ));
    }
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|value| value.parse::<u16>().ok())
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("bad status line: {status_line:?}"),
            )
        })?;
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    Ok((status, headers))
}

fn is_chunked(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(name, value)| {
        name == "transfer-encoding" && value.to_ascii_lowercase().contains("chunked")
    })
}

fn read_chunked(
    reader: &mut BufReader<TcpStream>,
    mut on_chunk: impl FnMut(&str),
) -> std::io::Result<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let mut size_line = String::new();
        if reader.read_line(&mut size_line)? == 0 {
            break;
        }
        let size_text = size_line
            .trim()
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        let size = usize::from_str_radix(&size_text, 16).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("bad chunk size {size_text:?}"),
            )
        })?;
        if size == 0 {
            loop {
                let mut trailer = String::new();
                if reader.read_line(&mut trailer)? == 0 {
                    break;
                }
                if trailer.trim_end_matches(['\r', '\n']).is_empty() {
                    break;
                }
            }
            break;
        }
        let mut chunk = vec![0u8; size];
        reader.read_exact(&mut chunk)?;
        let mut crlf = [0u8; 2];
        reader.read_exact(&mut crlf)?;
        body.extend_from_slice(&chunk);
        on_chunk(&String::from_utf8_lossy(&chunk));
    }
    Ok(body)
}

fn read_body(
    reader: &mut BufReader<TcpStream>,
    headers: &[(String, String)],
) -> std::io::Result<Vec<u8>> {
    if is_chunked(headers) {
        read_chunked(reader, |_| {})
    } else if let Some(length) = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse::<usize>().ok())
    {
        let mut body = vec![0u8; length];
        reader.read_exact(&mut body)?;
        Ok(body)
    } else {
        let mut body = Vec::new();
        reader.read_to_end(&mut body)?;
        Ok(body)
    }
}

fn http_request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
    timeout: Duration,
) -> std::io::Result<HttpResponse> {
    let (status, response_headers, mut reader) =
        open_request(addr, method, path, headers, body, timeout)?;
    let body = read_body(&mut reader, &response_headers)?;
    Ok(HttpResponse {
        status,
        headers: response_headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

/// Send an exact raw HTTP/1.1 request and read the response. Used where the
/// request needs control over the raw request-target, hop-by-hop headers,
/// `Transfer-Encoding: chunked`, or headers with no body (declared-length
/// fast-fail of the body cap).
fn raw_request(
    addr: SocketAddr,
    request: &[u8],
    timeout: Duration,
) -> std::io::Result<HttpResponse> {
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5))?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    stream.write_all(request)?;
    stream.flush()?;
    let mut reader = BufReader::new(stream);
    let (status, response_headers) = read_head(&mut reader)?;
    let body = read_body(&mut reader, &response_headers)?;
    Ok(HttpResponse {
        status,
        headers: response_headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

/// Sends a streaming request and decodes the SSE events as chunks arrive. Sets
/// `first_seen` the moment the first `data:` event is decoded.
fn sse_request(
    addr: SocketAddr,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
    first_seen: &AtomicBool,
) -> std::io::Result<(HttpResponse, Vec<String>)> {
    let (status, response_headers, mut reader) = open_request(
        addr,
        "POST",
        path,
        headers,
        Some(body),
        Duration::from_secs(15),
    )?;
    let mut events: Vec<String> = Vec::new();
    let mut pending = String::new();
    let mut body_text = String::new();

    let drain_events = |pending: &mut String, events: &mut Vec<String>, first_seen: &AtomicBool| {
        while let Some(index) = pending.find("\n\n") {
            let event: String = pending.drain(..index + 2).collect();
            if event.contains("data:") {
                first_seen.store(true, Ordering::SeqCst);
                events.push(event);
            }
        }
    };

    if is_chunked(&response_headers) {
        let raw = read_chunked(&mut reader, |chunk| {
            body_text.push_str(chunk);
            pending.push_str(chunk);
            drain_events(&mut pending, &mut events, first_seen);
        })?;
        let _ = raw;
    } else {
        let raw = read_body(&mut reader, &response_headers)?;
        let text = String::from_utf8_lossy(&raw).into_owned();
        body_text.push_str(&text);
        pending.push_str(&text);
        drain_events(&mut pending, &mut events, first_seen);
    }

    Ok((
        HttpResponse {
            status,
            headers: response_headers,
            body: body_text,
        },
        events,
    ))
}

// ---------------------------------------------------------------------------
// Gateway process guard
// ---------------------------------------------------------------------------

struct GatewayProcess {
    child: Option<Child>,
    addr: SocketAddr,
}

impl GatewayProcess {
    fn start(upstream: SocketAddr, listen_port: u16) -> Self {
        Self::start_with_env(upstream, listen_port, &[])
    }

    /// Like `start`, with extra/overriding environment variables (e.g. the body
    /// cap or an intentionally unrecognized value for the warning tests).
    fn start_with_env(upstream: SocketAddr, listen_port: u16, extra_env: &[(&str, &str)]) -> Self {
        let exe = env!("CARGO_BIN_EXE_pingora-aios-gateway");
        let mut command = Command::new(exe);
        command
            .env("AIOS_GATEWAY_LISTEN", format!("127.0.0.1:{listen_port}"))
            .env("OPENAI_UPSTREAM", upstream.to_string())
            .env("OPENAI_TLS", "false")
            .env("OPENAI_HOST", OPENAI_HOST)
            .env("OPENAI_API_KEY", DUMMY_API_KEY)
            .env("AIOS_GATEWAY_CLIENT_TOKEN", CLIENT_TOKEN)
            .env("RUST_LOG", "info")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (name, value) in extra_env {
            command.env(name, value);
        }
        let child = command.spawn().expect("spawn pingora-aios-gateway binary");
        let addr: SocketAddr = format!("127.0.0.1:{listen_port}")
            .parse()
            .expect("gateway addr");
        let mut gateway = Self {
            child: Some(child),
            addr,
        };
        gateway.wait_ready();
        gateway
    }

    fn wait_ready(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut last = String::from("not started");
        while Instant::now() < deadline {
            if let Some(child) = self.child.as_mut() {
                if let Ok(Some(status)) = child.try_wait() {
                    panic!("gateway exited before becoming ready: {status}");
                }
            }
            match http_request(
                self.addr,
                "GET",
                "/health",
                &[],
                None,
                Duration::from_secs(2),
            ) {
                Ok(response) if response.status == 200 => {
                    // A port collision could let another gateway answer /health
                    // while this child exited after failing to bind. Confirm the
                    // child is still running before declaring readiness.
                    thread::sleep(Duration::from_millis(50));
                    if let Some(child) = self.child.as_mut() {
                        if let Ok(Some(status)) = child.try_wait() {
                            panic!("gateway answered health but exited: {status}");
                        }
                    }
                    return;
                }
                Ok(response) => last = format!("health returned {}", response.status),
                Err(error) => last = error.to_string(),
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!("gateway on {} never became ready: {last}", self.addr);
    }

    /// Kills and reaps the gateway process, then returns its stdout + stderr.
    fn stop(mut self) -> String {
        // Give the proxy's logging callback a moment to run after the last
        // response was written, so the captured log is complete.
        thread::sleep(Duration::from_millis(200));
        let mut child = self.child.take().expect("gateway child present");
        let _ = child.kill();
        let _ = child.wait();
        let mut logs = String::new();
        if let Some(mut stdout) = child.stdout.take() {
            let _ = stdout.read_to_string(&mut logs);
        }
        if let Some(mut stderr) = child.stderr.take() {
            let mut error_log = String::new();
            let _ = stderr.read_to_string(&mut error_log);
            logs.push_str(&error_log);
        }
        logs
    }
}

impl Drop for GatewayProcess {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn assert_logs_clean(logs: &str, forbidden: &[&str]) {
    for secret in [
        DUMMY_API_KEY,
        CLIENT_TOKEN,
        "caller-supplied-secret",
        "cookie-secret",
        "cHJveHk6c2VjcmV0",
        "Bearer ",
        "x-aios-gateway-token",
        "authorization",
        "cookie",
    ] {
        assert!(
            !logs.contains(secret),
            "gateway logs must not contain {secret:?}; logs:\n{logs}"
        );
    }
    for item in forbidden {
        assert!(
            !logs.contains(item),
            "gateway logs must not contain request body/prompt {item:?}; logs:\n{logs}"
        );
    }
}

fn token_header() -> [(&'static str, &'static str); 1] {
    [("x-aios-gateway-token", CLIENT_TOKEN)]
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn health_allowlist_and_token_gate_never_reach_upstream() {
    let _serial = serial();
    let mock = MockUpstream::start();
    let listen = free_port();
    let gateway = GatewayProcess::start(mock.addr, listen);

    // /health is answered locally and does not touch the upstream.
    let health = http_request(
        gateway.addr,
        "GET",
        "/health",
        &[],
        None,
        Duration::from_secs(5),
    )
    .expect("GET /health");
    assert_eq!(health.status, 200);
    assert!(
        health.body.contains("\"ok\":true"),
        "unexpected health body: {}",
        health.body
    );
    assert_eq!(health.header("cache-control"), Some("no-store"));
    assert_eq!(mock.count(), 0, "/health must not contact the upstream");

    // Disallowed paths are refused even with a valid gateway token.
    for (method, path) in [
        ("POST", "/v1/chat/completions"),
        ("GET", "/admin"),
        ("GET", "/v1/responsesx"),
        ("GET", "/v1"),
        ("POST", "/v1/vector_storesx/1"),
    ] {
        let response = http_request(
            gateway.addr,
            method,
            path,
            &token_header(),
            (method == "POST").then_some("{}"),
            Duration::from_secs(5),
        )
        .unwrap_or_else(|error| panic!("{method} {path}: {error}"));
        assert_eq!(response.status, 404, "{method} {path} should be 404");
        assert!(
            response.body.contains("not_found"),
            "{method} {path} body: {}",
            response.body
        );
    }

    // Allowed path without the gateway token is refused before the upstream.
    let missing = http_request(
        gateway.addr,
        "POST",
        "/v1/responses",
        &[("content-type", "application/json")],
        Some("{\"model\":\"gpt-mock\",\"input\":\"no-token\"}"),
        Duration::from_secs(5),
    )
    .expect("missing token");
    assert_eq!(missing.status, 401, "missing token must be 401");

    let wrong = http_request(
        gateway.addr,
        "POST",
        "/v1/responses",
        &[("x-aios-gateway-token", "wrong-token")],
        Some("{\"model\":\"gpt-mock\",\"input\":\"wrong-token\"}"),
        Duration::from_secs(5),
    )
    .expect("wrong token");
    assert_eq!(wrong.status, 401, "wrong token must be 401");

    let empty = http_request(
        gateway.addr,
        "POST",
        "/v1/responses",
        &[("x-aios-gateway-token", "")],
        Some("{\"model\":\"gpt-mock\",\"input\":\"empty-token\"}"),
        Duration::from_secs(5),
    )
    .expect("empty token");
    assert_eq!(empty.status, 401, "empty token must be 401");

    assert_eq!(mock.count(), 0, "no refused request may reach the upstream");

    let logs = gateway.stop();
    assert!(
        logs.contains("GET /health -> 200"),
        "expected health log line; logs:\n{logs}"
    );
    assert!(
        logs.contains("POST /v1/responses -> 401"),
        "expected 401 log line; logs:\n{logs}"
    );
    assert!(
        logs.contains("GET /admin -> 404"),
        "expected 404 log line; logs:\n{logs}"
    );
    assert_logs_clean(&logs, &["no-token", "wrong-token", "empty-token"]);
}

#[test]
fn path_traversal_is_refused_before_upstream() {
    let _serial = serial();
    let mock = MockUpstream::start();
    let listen = free_port();
    let gateway = GatewayProcess::start(mock.addr, listen);

    // Raw request targets as they arrive on the wire (not normalised by a client
    // URL parser): the gateway itself must refuse dot segments, encoded dot
    // segments, encoded separators and non-clean paths. This is the PR #1
    // security fix: `/v1/responses/../chat/completions` used to pass the prefix
    // check and could be normalised to `/v1/chat/completions` upstream.
    let traversal_paths = [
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
        "/v1/responses/%2e%2e/chat/completions",
        "/v1/responses/%2E%2E/chat/completions",
        "/v1/responses/..%2fchat/completions",
        "/v1/responses/%2e%2e%2fchat/completions",
        "/v1/responses/%2e./chat/completions",
        "/v1/responses/.%2e/chat/completions",
        "/v1/responses/%252e%252e/chat/completions",
        "/v1/responses/%2f",
        "/v1/responses/chat%2fcompletions",
        "/v1/responses//chat/completions",
        "//v1/responses",
        "../v1/responses",
    ];
    for path in traversal_paths {
        for (method, body) in [
            ("GET", None),
            (
                "POST",
                Some("{\"model\":\"gpt-mock\",\"input\":\"traversal\"}"),
            ),
        ] {
            let response = http_request(
                gateway.addr,
                method,
                path,
                &token_header(),
                body,
                Duration::from_secs(5),
            )
            .unwrap_or_else(|error| panic!("{method} {path}: {error}"));
            assert_eq!(
                response.status, 404,
                "{method} {path} must be 404 before the upstream; body: {}",
                response.body
            );
            assert!(
                response.body.contains("not_found"),
                "{method} {path} body: {}",
                response.body
            );
        }
    }
    assert_eq!(
        mock.count(),
        0,
        "no traversal request may reach the upstream"
    );

    // The allowed prefixes (including subpaths and query strings) still work.
    for (method, path, body) in [
        (
            "POST",
            "/v1/responses",
            Some("{\"model\":\"gpt-mock\",\"input\":\"ok\"}"),
        ),
        ("GET", "/v1/responses/resp_123?include=output_text", None),
        ("GET", "/v1/files/file_123/content", None),
        ("GET", "/v1/vector_stores/vs_123", None),
    ] {
        let response = http_request(
            gateway.addr,
            method,
            path,
            &token_header(),
            body,
            Duration::from_secs(10),
        )
        .unwrap_or_else(|error| panic!("{method} {path}: {error}"));
        assert_eq!(
            response.status, 200,
            "{method} {path}: status {} body {:?}",
            response.status, response.body
        );
    }
    assert_eq!(
        mock.count(),
        4,
        "the four allowed requests reach the upstream"
    );
    let captured = mock.requests();
    assert_eq!(captured[0].target, "/v1/responses");
    assert_eq!(
        captured[1].target, "/v1/responses/resp_123?include=output_text",
        "query string preserved for an allowed path"
    );
    assert_eq!(captured[2].target, "/v1/files/file_123/content");
    assert_eq!(captured[3].target, "/v1/vector_stores/vs_123");

    let logs = gateway.stop();
    assert!(
        logs.contains("POST /v1/responses/../chat/completions -> 404"),
        "expected traversal 404 log; logs:\n{logs}"
    );
    assert!(
        logs.contains("POST /v1/responses -> 200"),
        "expected allowed 200 log; logs:\n{logs}"
    );
    assert_logs_clean(&logs, &["traversal"]);
}

#[test]
fn hop_by_hop_headers_are_stripped_before_upstream() {
    let _serial = serial();
    let mock = MockUpstream::start();
    let listen = free_port();
    let gateway = GatewayProcess::start(mock.addr, listen);

    // 1. Content-Length request carrying the standard hop-by-hop fields, a
    //    Connection-nominated custom field, and an ordinary custom field.
    let body = "{\"model\":\"gpt-mock\",\"input\":\"hop-test\"}";
    let hop_request = format!(
        "POST /v1/responses HTTP/1.1\r\nHost: {}\r\nx-aios-gateway-token: {}\r\nConnection: keep-alive, x-hop-custom\r\nKeep-Alive: timeout=5\r\nProxy-Connection: keep-alive\r\nProxy-Authenticate: Basic abc\r\nProxy-Authorization: Basic def\r\nTE: trailers\r\nTrailer: x-trailer\r\nUpgrade: websocket\r\nX-Hop-Custom: hop-secret\r\nX-Keep: kept-value\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        gateway.addr,
        CLIENT_TOKEN,
        body.len(),
        body
    );
    let response = raw_request(
        gateway.addr,
        hop_request.as_bytes(),
        Duration::from_secs(10),
    )
    .expect("hop-by-hop request");
    assert_eq!(
        response.status, 200,
        "hop-by-hop request status {} body {:?}",
        response.status, response.body
    );

    // 2. Chunked request with its own Transfer-Encoding/Trailer. Under the body
    //    cap the body is buffered, so upstream gets an explicit Content-Length
    //    and neither the caller's Transfer-Encoding nor Trailer is forwarded.
    let chunked_body = "{\"model\":\"gpt-mock\",\"input\":\"chunked-body\"}";
    let (part1, part2) = chunked_body.split_at(chunked_body.len() / 2);
    let chunked_request = format!(
        "POST /v1/responses HTTP/1.1\r\nHost: {}\r\nx-aios-gateway-token: {}\r\nConnection: close\r\nTransfer-Encoding: chunked\r\nTrailer: x-trailer\r\nContent-Type: application/json\r\n\r\n{:x}\r\n{}\r\n{:x}\r\n{}\r\n0\r\n\r\n",
        gateway.addr,
        CLIENT_TOKEN,
        part1.len(),
        part1,
        part2.len(),
        part2
    );
    let chunked_response = raw_request(
        gateway.addr,
        chunked_request.as_bytes(),
        Duration::from_secs(10),
    )
    .expect("chunked request");
    assert_eq!(
        chunked_response.status, 200,
        "chunked request status {} body {:?}",
        chunked_response.status, chunked_response.body
    );

    let logs = gateway.stop();
    let requests = mock.requests();
    assert_eq!(requests.len(), 2, "both requests reached the upstream");

    let first = &requests[0];
    assert_eq!(first.method, "POST");
    assert_eq!(first.target, "/v1/responses");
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
        assert_eq!(
            first.header(name),
            None,
            "{name} must be stripped before the upstream"
        );
    }
    assert_eq!(
        first.header("x-keep"),
        Some("kept-value"),
        "ordinary caller headers are preserved"
    );
    assert!(
        first
            .header("content-type")
            .is_some_and(|value| value.starts_with("application/json")),
        "content-type preserved"
    );
    assert_eq!(
        first.header("authorization"),
        Some(format!("Bearer {DUMMY_API_KEY}").as_str()),
        "configured key replaces caller credentials"
    );
    assert_eq!(first.header("host"), Some(OPENAI_HOST));
    assert_eq!(first.body, body, "body forwarded byte-for-byte");

    let second = &requests[1];
    assert_eq!(second.method, "POST");
    assert_eq!(second.target, "/v1/responses");
    assert_eq!(second.body, chunked_body, "chunked body forwarded intact");
    for name in [
        "connection",
        "keep-alive",
        "proxy-connection",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ] {
        assert_eq!(
            second.header(name),
            None,
            "{name} must not be forwarded from the chunked caller"
        );
    }
    assert_eq!(
        second.header("content-length"),
        Some(chunked_body.len().to_string().as_str()),
        "buffered body is framed with an explicit Content-Length upstream"
    );
    assert_eq!(
        second.header("authorization"),
        Some(format!("Bearer {DUMMY_API_KEY}").as_str())
    );
    assert_eq!(second.header("host"), Some(OPENAI_HOST));

    assert!(
        logs.contains("POST /v1/responses -> 200"),
        "expected 200 log; logs:\n{logs}"
    );
    assert_logs_clean(&logs, &["hop-secret", "chunked-body", "hop-test"]);
}

#[test]
fn request_body_cap_returns_413_before_upstream_and_zero_disables_the_cap() {
    let _serial = serial();
    let mock = MockUpstream::start();
    let cap_listen = free_port();
    let cap_gateway = GatewayProcess::start_with_env(
        mock.addr,
        cap_listen,
        &[("AIOS_GATEWAY_MAX_BODY_BYTES", "64")],
    );

    let prefix = "{\"input\":\"";
    let suffix = "\"}";
    let ok_body = format!(
        "{}{}{}",
        prefix,
        "a".repeat(64 - prefix.len() - suffix.len()),
        suffix
    );
    assert_eq!(ok_body.len(), 64);
    let too_big = format!("{}{}{}", prefix, "b".repeat(64), suffix);
    assert!(too_big.len() > 64);

    // A body exactly at the cap is accepted and reaches the upstream intact.
    let ok_response = http_request(
        cap_gateway.addr,
        "POST",
        "/v1/responses",
        &token_header(),
        Some(&ok_body),
        Duration::from_secs(10),
    )
    .expect("at-cap body");
    assert_eq!(
        ok_response.status, 200,
        "at-cap body: status {} body {:?}",
        ok_response.status, ok_response.body
    );
    assert_eq!(mock.count(), 1);

    // One byte over the cap: 413, and the upstream is never contacted.
    let big_response = http_request(
        cap_gateway.addr,
        "POST",
        "/v1/responses",
        &token_header(),
        Some(&too_big),
        Duration::from_secs(10),
    )
    .expect("oversized body");
    assert_eq!(
        big_response.status, 413,
        "oversized body must be 413; body: {}",
        big_response.body
    );
    assert_eq!(mock.count(), 1, "413 must not reach the upstream");

    // A declared Content-Length above the cap fails fast before the body is
    // read: only headers are sent, the gateway still answers 413.
    let declared = format!(
        "POST /v1/responses HTTP/1.1\r\nHost: {}\r\nx-aios-gateway-token: {}\r\nContent-Type: application/json\r\nContent-Length: 100000\r\n\r\n",
        cap_gateway.addr, CLIENT_TOKEN
    );
    let declared_response = raw_request(
        cap_gateway.addr,
        declared.as_bytes(),
        Duration::from_secs(10),
    )
    .expect("declared oversized Content-Length");
    assert_eq!(
        declared_response.status, 413,
        "declared oversized Content-Length must be 413; body: {}",
        declared_response.body
    );
    assert_eq!(mock.count(), 1);

    // A chunked body above the cap is also refused with 413 and not forwarded.
    let chunked_big = format!("{}{}{}", prefix, "c".repeat(80), suffix);
    let chunked_request = format!(
        "POST /v1/responses HTTP/1.1\r\nHost: {}\r\nx-aios-gateway-token: {}\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
        cap_gateway.addr,
        CLIENT_TOKEN,
        chunked_big.len(),
        chunked_big
    );
    let chunked_response = raw_request(
        cap_gateway.addr,
        chunked_request.as_bytes(),
        Duration::from_secs(10),
    )
    .expect("chunked oversized body");
    assert_eq!(
        chunked_response.status, 413,
        "chunked oversized body must be 413; body: {}",
        chunked_response.body
    );
    assert_eq!(
        mock.count(),
        1,
        "no oversized body (declared or chunked) may reach the upstream"
    );

    let forbidden_b = "b".repeat(64);
    let forbidden_c = "c".repeat(80);
    let cap_logs = cap_gateway.stop();
    assert!(
        cap_logs.contains("POST /v1/responses -> 200"),
        "expected 200 log; logs:\n{cap_logs}"
    );
    assert!(
        cap_logs.contains("POST /v1/responses -> 413"),
        "expected 413 log; logs:\n{cap_logs}"
    );
    assert_logs_clean(&cap_logs, &[forbidden_b.as_str(), forbidden_c.as_str()]);

    // AIOS_GATEWAY_MAX_BODY_BYTES=0 disables the cap (unlimited, streaming):
    // a body well over the 64-byte cap and a chunked body are forwarded.
    let unlimited_listen = free_port_excluding(&[cap_listen]);
    let unlimited_gateway = GatewayProcess::start_with_env(
        mock.addr,
        unlimited_listen,
        &[("AIOS_GATEWAY_MAX_BODY_BYTES", "0")],
    );
    let large_body = format!("{}{}{}", prefix, "d".repeat(1024), suffix);
    let large_response = http_request(
        unlimited_gateway.addr,
        "POST",
        "/v1/responses",
        &token_header(),
        Some(&large_body),
        Duration::from_secs(10),
    )
    .expect("large body with cap disabled");
    assert_eq!(
        large_response.status, 200,
        "cap 0 must allow a large body; status {} body {:?}",
        large_response.status, large_response.body
    );
    let chunked_unlimited = format!(
        "POST /v1/responses HTTP/1.1\r\nHost: {}\r\nx-aios-gateway-token: {}\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
        unlimited_gateway.addr,
        CLIENT_TOKEN,
        large_body.len(),
        large_body
    );
    let chunked_unlimited_response = raw_request(
        unlimited_gateway.addr,
        chunked_unlimited.as_bytes(),
        Duration::from_secs(10),
    )
    .expect("chunked body with cap disabled");
    assert_eq!(
        chunked_unlimited_response.status, 200,
        "cap 0 must forward a chunked body; status {} body {:?}",
        chunked_unlimited_response.status, chunked_unlimited_response.body
    );

    let forbidden_d = "d".repeat(1024);
    let unlimited_logs = unlimited_gateway.stop();
    assert!(
        unlimited_logs.contains(
            "AIOS_GATEWAY_MAX_BODY_BYTES=0: request body size cap disabled (unlimited; bodies are streamed)"
        ),
        "expected explicit unlimited warning; logs:\n{unlimited_logs}"
    );
    assert_logs_clean(&unlimited_logs, &[forbidden_d.as_str()]);

    let requests = mock.requests();
    assert_eq!(
        requests.len(),
        3,
        "at-cap, large (cap 0) and chunked (cap 0) reach the upstream; 413s do not"
    );
    assert_eq!(requests[0].body, ok_body);
    assert_eq!(requests[1].body, large_body);
    assert_eq!(requests[2].body, large_body);
}

#[test]
fn unrecognized_env_values_warn_and_fall_back_without_echoing_values() {
    let _serial = serial();
    let mock = MockUpstream::start();
    let listen = free_port();
    // OPENAI_TLS is intentionally not a recognized boolean: env_bool must warn
    // and use its documented default (true). Only /health is requested, so the
    // default TLS setting never needs a TLS upstream.
    let gateway = GatewayProcess::start_with_env(
        mock.addr,
        listen,
        &[
            ("OPENAI_TLS", "definitely-not-a-bool"),
            ("AIOS_GATEWAY_MAX_BODY_BYTES", "not-a-number"),
        ],
    );

    let health = http_request(
        gateway.addr,
        "GET",
        "/health",
        &[],
        None,
        Duration::from_secs(5),
    )
    .expect("GET /health");
    assert_eq!(health.status, 200);
    assert_eq!(mock.count(), 0, "/health must not contact the upstream");

    let logs = gateway.stop();
    assert!(
        logs.contains("OPENAI_TLS has an unrecognized boolean value; using default true"),
        "expected env_bool warning; logs:\n{logs}"
    );
    assert!(
        logs.contains(
            "AIOS_GATEWAY_MAX_BODY_BYTES has an unrecognized byte count; using default 16777216 bytes"
        ),
        "expected body-cap default warning; logs:\n{logs}"
    );
    assert!(
        !logs.contains("definitely-not-a-bool"),
        "raw unrecognized env value must not be echoed; logs:\n{logs}"
    );
    assert!(
        !logs.contains("not-a-number"),
        "raw unrecognized env value must not be echoed; logs:\n{logs}"
    );
    assert_logs_clean(&logs, &[]);
}

#[test]
fn allowed_request_forwards_with_credential_substitution_and_stripping() {
    let _serial = serial();
    let mock = MockUpstream::start();
    let listen = free_port();
    let gateway = GatewayProcess::start(mock.addr, listen);

    let prompt_body = "{\"model\":\"gpt-mock\",\"input\":\"hello-mock\",\"stream\":false}";
    let headers = [
        ("x-aios-gateway-token", CLIENT_TOKEN),
        ("authorization", CALLER_AUTH),
        ("cookie", CLIENT_COOKIE),
        ("proxy-authorization", PROXY_AUTH),
        ("openai-beta", "assistants=v2"),
        ("x-caller-trace", "trace-123"),
        ("content-type", "application/json"),
    ];
    let response = http_request(
        gateway.addr,
        "POST",
        "/v1/responses",
        &headers,
        Some(prompt_body),
        Duration::from_secs(10),
    )
    .expect("POST /v1/responses");

    // A second allowed prefix forwarded unchanged (Files content path).
    let file_response = http_request(
        gateway.addr,
        "GET",
        "/v1/files/file_123/content",
        &token_header(),
        None,
        Duration::from_secs(10),
    )
    .expect("GET /v1/files/...");

    // Query string preserved on the Responses read path.
    let query_response = http_request(
        gateway.addr,
        "GET",
        "/v1/responses/resp_123?include=output_text",
        &token_header(),
        None,
        Duration::from_secs(10),
    )
    .expect("GET /v1/responses/resp_123");

    let logs = gateway.stop();
    let accept_errors = mock.accept_errors();
    if !accept_errors.is_empty() {
        eprintln!("note: mock accept errors: {accept_errors:?}");
    }
    for (label, result) in [
        ("POST /v1/responses", &response),
        ("GET /v1/files/...", &file_response),
        ("GET /v1/responses/resp_123", &query_response),
    ] {
        assert_eq!(
            result.status, 200,
            "{label}: status {} body {:?}; mock accept errors: {accept_errors:?}; gateway logs:\n{logs}",
            result.status, result.body
        );
    }
    assert_eq!(
        response.body, MOCK_JSON,
        "upstream JSON body must pass through"
    );
    assert_eq!(response.header("content-type"), Some("application/json"));
    assert_eq!(response.header("x-mock-upstream"), Some("yes"));
    assert_eq!(file_response.body, MOCK_FILE_JSON);

    let requests = mock.requests();
    assert_eq!(requests.len(), 3, "expected 3 upstream requests");

    let first = &requests[0];
    assert_eq!(first.method, "POST");
    assert_eq!(first.target, "/v1/responses");
    assert_eq!(
        first.header("authorization"),
        Some(format!("Bearer {DUMMY_API_KEY}").as_str()),
        "server key must replace the caller Authorization"
    );
    assert_eq!(
        first.header_count("authorization"),
        1,
        "exactly one Authorization header upstream"
    );
    assert_eq!(
        first.header("host"),
        Some(OPENAI_HOST),
        "OPENAI_HOST must replace the caller Host"
    );
    assert_eq!(first.header_count("host"), 1);
    assert_eq!(first.header("cookie"), None, "Cookie must be stripped");
    assert_eq!(
        first.header("proxy-authorization"),
        None,
        "Proxy-Authorization must be stripped"
    );
    assert_eq!(
        first.header("x-aios-gateway-token"),
        None,
        "gateway client token must not reach the upstream"
    );
    assert_eq!(
        first.header("openai-beta"),
        Some("assistants=v2"),
        "ordinary caller headers are preserved"
    );
    assert_eq!(
        first.header("x-caller-trace"),
        Some("trace-123"),
        "ordinary caller headers are preserved"
    );
    assert!(
        first
            .header("content-type")
            .is_some_and(|value| value.starts_with("application/json")),
        "content-type preserved"
    );
    for (name, value) in &first.headers {
        for forbidden in [
            "caller-supplied-secret",
            "cookie-secret",
            "cHJveHk6c2VjcmV0",
            "test-client-token",
            "127.0.0.1",
        ] {
            assert!(
                !value.contains(forbidden),
                "upstream header {name} leaked {forbidden:?}: {value}"
            );
        }
    }
    assert_eq!(
        first.body, prompt_body,
        "request body must be forwarded byte-for-byte"
    );

    let second = &requests[1];
    assert_eq!(second.method, "GET");
    assert_eq!(second.target, "/v1/files/file_123/content");
    assert_eq!(
        second.header("authorization"),
        Some(format!("Bearer {DUMMY_API_KEY}").as_str())
    );
    assert_eq!(second.header("host"), Some(OPENAI_HOST));

    let third = &requests[2];
    assert_eq!(third.method, "GET");
    assert_eq!(
        third.target, "/v1/responses/resp_123?include=output_text",
        "query string must be forwarded"
    );

    assert!(
        logs.contains("POST /v1/responses -> 200"),
        "expected log line; logs:\n{logs}"
    );
    assert_logs_clean(&logs, &["hello-mock", "trace-123"]);
}

#[test]
fn upstream_error_and_unavailable_upstream_return_errors() {
    let _serial = serial();
    let mock = MockUpstream::start();
    let listen = free_port();
    let gateway = GatewayProcess::start(mock.addr, listen);

    // Upstream HTTP error status and body pass back to the caller.
    let error_response = http_request(
        gateway.addr,
        "POST",
        "/v1/responses",
        &[
            ("x-aios-gateway-token", CLIENT_TOKEN),
            ("content-type", "application/json"),
        ],
        Some("{\"model\":\"gpt-mock\",\"input\":\"boom\",\"mock_error\":true}"),
        Duration::from_secs(10),
    )
    .expect("upstream error response");
    assert_eq!(error_response.status, 429);
    assert_eq!(error_response.body, MOCK_ERROR_JSON);
    assert_eq!(error_response.header("retry-after"), Some("1"));
    assert_eq!(error_response.header("x-mock-upstream"), Some("yes"));

    let requests = mock.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].header("authorization"),
        Some(format!("Bearer {DUMMY_API_KEY}").as_str())
    );

    // A gateway pointed at a closed port must return an upstream-failure
    // status and keep serving /health.
    let closed = closed_port(&[listen]);
    let unavailable_upstream: SocketAddr = format!("127.0.0.1:{closed}").parse().unwrap();
    let unavailable_listen = free_port_excluding(&[listen, closed]);
    let unavailable_gateway = GatewayProcess::start(unavailable_upstream, unavailable_listen);

    let health = http_request(
        unavailable_gateway.addr,
        "GET",
        "/health",
        &[],
        None,
        Duration::from_secs(5),
    )
    .expect("health on unavailable gateway");
    assert_eq!(health.status, 200);

    let failed = http_request(
        unavailable_gateway.addr,
        "POST",
        "/v1/responses",
        &[
            ("x-aios-gateway-token", CLIENT_TOKEN),
            ("content-type", "application/json"),
        ],
        Some("{\"model\":\"gpt-mock\",\"input\":\"unavailable\"}"),
        Duration::from_secs(15),
    )
    .expect("unavailable upstream response");
    assert_eq!(
        failed.status, 502,
        "closed upstream port must surface as 502; body: {}",
        failed.body
    );
    assert!(
        !failed.body.contains("resp_mock_1"),
        "failure must not look like a successful mock response"
    );

    let logs = gateway.stop();
    let unavailable_logs = unavailable_gateway.stop();
    assert!(
        logs.contains("POST /v1/responses -> 429"),
        "expected 429 log line; logs:\n{logs}"
    );
    assert_logs_clean(&logs, &["boom"]);
    assert_logs_clean(&unavailable_logs, &["unavailable"]);
}

#[test]
fn sse_stream_is_forwarded_incrementally() {
    let _serial = serial();
    let mock = MockUpstream::start();
    let listen = free_port();
    let gateway = GatewayProcess::start(mock.addr, listen);

    let headers = [
        ("x-aios-gateway-token", CLIENT_TOKEN),
        ("authorization", CALLER_AUTH),
        ("cookie", CLIENT_COOKIE),
        ("content-type", "application/json"),
    ];
    let body = "{\"model\":\"gpt-mock\",\"input\":\"stream-test\",\"stream\":true}";
    // The client sets the mock's shared flag when it decodes the first event;
    // the mock only sends the second event after seeing that flag.
    let (response, events) = sse_request(
        gateway.addr,
        "/v1/responses",
        &headers,
        body,
        mock.sse_first_seen(),
    )
    .expect("SSE request");

    assert_eq!(response.status, 200, "SSE status; body: {}", response.body);
    assert!(
        response
            .header("content-type")
            .is_some_and(|value| value.starts_with("text/event-stream")),
        "SSE content-type must pass through; got {:?}",
        response.header("content-type")
    );
    assert_eq!(response.header("x-mock-upstream"), Some("yes"));
    let joined = events.join("");
    assert!(
        joined.contains("\"delta\":\"hel\"") && joined.contains("\"delta\":\"lo\""),
        "both delta events must arrive; events: {events:?}"
    );
    assert!(
        joined.contains("[DONE]"),
        "SSE terminator must arrive; events: {events:?}"
    );
    assert!(
        mock.sse_ack_observed(),
        "the client must receive the first event before the mock sends the second one"
    );

    let requests = mock.requests();
    assert_eq!(requests.len(), 1);
    let captured = &requests[0];
    assert_eq!(captured.target, "/v1/responses");
    assert_eq!(
        captured.header("authorization"),
        Some(format!("Bearer {DUMMY_API_KEY}").as_str())
    );
    assert_eq!(captured.header("host"), Some(OPENAI_HOST));
    assert_eq!(captured.header("cookie"), None);
    assert_eq!(captured.header("x-aios-gateway-token"), None);
    assert!(
        captured.body.contains("\"stream\":true"),
        "streaming request body forwarded"
    );

    let logs = gateway.stop();
    assert!(
        logs.contains("POST /v1/responses -> 200"),
        "expected log line; logs:\n{logs}"
    );
    assert_logs_clean(&logs, &["stream-test"]);
}
