# Pingora AI OS gateway

This is the Phase 1 container/network-plane slice for the AI OS OpenAI Responses path. It is a
Pingora proxy that holds the OpenAI credential, limits which calls cross the container, sets the
upstream Host/TLS identity, and lets Pingora manage downstream and upstream connections, headers,
streaming and retries.

It is deliberately narrow. It does **not** implement the worker pipeline, gates, schema
validation, database post or commit; those are the control plane's steps and must run through the
existing Cloudflare OS workers/gatekeepers and MCP boundary rather than being duplicated here.
See [`docs/MCP-BOUNDARY.md`](docs/MCP-BOUNDARY.md) for the thin structured MCP boundary and what
exists vs what is still needed.

## What it exposes

- `POST /v1/responses` and `GET /v1/responses/{id}` (and the other Responses methods) — the OpenAI
  Responses path; the path is passed through unchanged.
- `/v1/files/**` and `/v1/vector_stores/**` — only for file/vector-store references used by a
  Response.
- `GET /health` — local health response; it never contacts OpenAI.

Every other path is rejected before the credential is added.

**Path allowlist is literal and clean (traversal-safe).** An allowed path must be a literal path
under one of the prefixes above with no `.` or `..` segment, no percent-encoding (`%2e%2e`,
`..%2f`, `%2f`, double-encoded chains, ...), no backslash, no control character and no empty
interior segment (`//`). This closes PR #1's `/v1/responses/../chat/completions` bypass: neither the
gateway nor an upstream URL normaliser can turn an allowed prefix into a different OpenAI route.
Query strings are not part of the path and pass through unchanged (a query may contain `..` or
percent-encoding). The Cloudflare wrapper applies the same policy before dispatch and in its
outbound handler.

**Hop-by-hop and caller credentials never go upstream.** The caller's `Authorization`, `Cookie`,
`Proxy-Authorization` and `x-aios-gateway-token` are removed; the configured `OPENAI_API_KEY` is
inserted as `Authorization: Bearer ...` and `OPENAI_HOST` replaces the caller's `Host`. Hop-by-hop
fields (`Connection`, `Keep-Alive`, `Proxy-Connection`, `Proxy-Authenticate`, `Proxy-Authorization`,
`TE`, `Trailer`, `Transfer-Encoding`, `Upgrade`, plus any field nominated by `Connection`) are
stripped explicitly before the upstream request. Under the body cap the request body is buffered, so
upstream framing is an explicit `Content-Length`; the caller's `Transfer-Encoding`/`Trailer` never
reach OpenAI and a chunked caller body is forwarded intact. With the cap disabled
(`AIOS_GATEWAY_MAX_BODY_BYTES=0`) the body streams and Pingora adds its own `Transfer-Encoding:
chunked` to the upstream request. Prompts, bodies, headers and the key are never logged.

## Scope: single-tenant, network-plane only

- **Single-tenant (Phase 1) — shared OpenAI org state; do not expose to multiple callers.** One
  owner / OpenAI organization key is configured in the container. There is no per-tenant key,
  organization, project or file/vector-store namespace isolation. `/v1/files` and
  `/v1/vector_stores` are stateful and **shared across that single OpenAI org**: any caller that
  presents the gateway token (`x-aios-gateway-token` at the wrapper, or direct access to the
  container port when `AIOS_GATEWAY_CLIENT_TOKEN` is unset) can list, read, create, modify and delete
  **every** file and vector store in the org, including reading file content through
  `GET /v1/files/{id}/content`. There is no per-caller or per-runbook ownership check on those
  objects, and a response can reference any file/vector store in the org. Do **not** give this
  gateway token to multiple callers, tenants or independent runbooks, and never deploy it as a
  multi-tenant proxy. Per-tenant key and namespace isolation is future work.
- **Network plane only.** Capability gating, ordered runbook steps, structured input/output
  validation and receipts stay with the existing MCP boundary and runbooks. Raw `/v1/responses` is
  internal to this plane and is not the product contract.
- `/health` is unauthenticated on the container port by design (the wrapper's readiness loop calls
  it directly). The Cloudflare Worker in front requires the gateway token for `/health` too.

## Configuration (container environment)

| Variable | Meaning | Default |
| --- | --- | --- |
| `AIOS_GATEWAY_LISTEN` | listen address | `0.0.0.0:8080` |
| `OPENAI_UPSTREAM` | `host:port` upstream | `api.openai.com:443` |
| `OPENAI_TLS` | TLS to upstream | `true` |
| `OPENAI_SNI` | upstream SNI | upstream host |
| `OPENAI_HOST` | upstream `Host` header | upstream host |
| `OPENAI_API_KEY` | required; supply through the host credential seam | — |
| `AIOS_GATEWAY_CLIENT_TOKEN` | optional caller guard, sent as `x-aios-gateway-token`; set it in the wrapper | unset |
| `AIOS_GATEWAY_MAX_BODY_BYTES` | request body cap in bytes; `0` disables the cap (unlimited, body streamed); malformed/negative falls back to the default with a warning | `16777216` (16 MiB) |

An unrecognized `OPENAI_TLS` value logs a warning and uses the default `true`; the raw value is not
echoed. An unrecognized or negative `AIOS_GATEWAY_MAX_BODY_BYTES` value logs a warning and falls
back to the default (never to unlimited by accident); `0` logs that the cap is disabled.

No secret belongs in this repository, a Dockerfile, a test or a log. The container receives the key
through its runtime secret environment. When `AIOS_GATEWAY_CLIENT_TOKEN` is unset, any caller that
can reach the container port can spend the configured key; the Cloudflare wrapper always sets and
requires it.

## Request body cap and buffering

`AIOS_GATEWAY_MAX_BODY_BYTES` bounds memory/abuse from large request bodies. With the default
(16 MiB) or any non-zero value, Pingora buffers the complete request body before the route/token
checks and before any upstream connection, and answers **413** (`Payload Too Large`) when:

- the declared `Content-Length` is over the cap (fail fast, before the body is read);
- the actual body bytes exceed the cap (including a chunked body); or
- the body is still streaming after the 60 s buffering deadline (`408`).

An oversized body never reaches OpenAI and no upstream connection is opened for it. Because
buffering happens before the path/token checks, a request with an oversized body can receive 413
even if its path or token would otherwise be refused (the Cloudflare wrapper rejects disallowed
paths and bad tokens first). `AIOS_GATEWAY_MAX_BODY_BYTES=0` disables the cap: the body is streamed
without buffering (Pingora's own chunked framing may then appear upstream) and no 413/408 body-cap
response is produced; use it only when a trusted caller needs to upload large `/v1/files` payloads.
The default 16 MiB cap may be too small for large file uploads via `/v1/files`; raise the cap (or
set `0` with the single-tenant risk understood) for that use. `GET /health` has no body and is
unaffected.

## Build and run

```sh
# unit tests + mock-upstream end-to-end test (no native TLS toolchain required)
cargo test -p pingora-aios-gateway --no-default-features

# same with the rustls TLS feature the container image builds with
cargo test -p pingora-aios-gateway --features tls

docker build -f pingora-aios-gateway/Dockerfile -t aios-pingora-gateway .
docker run --rm -p 8080:8080 \
  -e OPENAI_API_KEY \
  -e AIOS_GATEWAY_CLIENT_TOKEN \
  aios-pingora-gateway
```

The container image is the `aios-pingora-gateway`; the Cloudflare Worker/Container wrapper in
[`cloudflare/`](cloudflare/README.md) provides the Cloudflare Containers binding and is the only
caller allowed to reach it. Deploying that wrapper still requires Docker, Wrangler authentication
and the Worker secrets `OPENAI_API_KEY` and `AIOS_GATEWAY_CLIENT_TOKEN`.

## Local end-to-end mock test

`tests/e2e_mock_upstream.rs` makes **no real OpenAI call**. It starts the built gateway binary
with a dummy `OPENAI_API_KEY`, `OPENAI_TLS=false`, `OPENAI_HOST=api.openai.test` and an ephemeral
loopback listener, and points it at a local mock HTTP upstream:

```sh
cargo test -p pingora-aios-gateway --no-default-features --test e2e_mock_upstream -- --nocapture
cargo test -p pingora-aios-gateway --features tls --test e2e_mock_upstream -- --nocapture
```

It proves:

- `GET /health` answers locally (200, `no-store`) and never reaches the upstream;
- only `/v1/responses`, `/v1/files` and `/v1/vector_stores` prefixes are carried; other paths are
  404 and a missing, empty or wrong gateway token is 401, all before the upstream is contacted;
- raw path traversal is refused with 404 before the upstream: `.`/`..` segments,
  `/v1/responses/../chat/completions`, encoded dot segments (`%2e%2e`), encoded separators
  (`..%2f`, `%2f`), double-encoded forms and `//`; allowed prefixes with query strings still work;
- hop-by-hop fields (`Connection`, `Keep-Alive`, `Proxy-Connection`, `Proxy-Authenticate`,
  `Proxy-Authorization`, `TE`, `Trailer`, `Transfer-Encoding`, `Upgrade`) and Connection-nominated
  custom fields never reach the upstream; a chunked caller body is forwarded intact with an explicit
  upstream `Content-Length` and no caller `Transfer-Encoding`/`Trailer`;
- a body over `AIOS_GATEWAY_MAX_BODY_BYTES` gets 413 before the upstream (declared Content-Length
  fail-fast, actual Content-Length or chunked); a body at the cap is forwarded; `0` disables the cap
  (a large/chunked body is forwarded) and logs the unlimited mode explicitly;
- unrecognized `OPENAI_TLS` / `AIOS_GATEWAY_MAX_BODY_BYTES` values warn and use the documented
  default without echoing the raw value;
- the caller's `Authorization`, `Cookie`, `Proxy-Authorization` and `x-aios-gateway-token` never
  reach the upstream; the configured key is substituted as `Authorization: Bearer ...` exactly
  once; the configured `OPENAI_HOST` replaces the caller's `Host`; ordinary caller headers, query
  strings and bodies are forwarded;
- a normal JSON response, an upstream 429/error body and headers, an unavailable upstream (502),
  and an SSE/streamed response are all returned; the SSE test only lets the mock send its second
  event after the client has decoded the first, so it fails if the gateway buffers the stream;
- gateway logs contain method/path/status only: no key, token, caller credential, cookie, header
  value or prompt text.

The test kills and reaps every gateway child process before returning (including on panic, via a
`Drop` guard) and binds only `127.0.0.1` ephemeral ports. It does **not** cover a live TLS
connection to OpenAI, the Docker image build or a Cloudflare Containers deployment.

## Current slice

Built and locally verified: credential boundary, path allowlist, Host/SNI, Pingora request
management and streaming. Next: deploy the Cloudflare Containers wrapper through the owner/Host
route, connect runbook steps to the container through the MCP boundary, then the gated worker
sequence (`Classifier`, `Researcher`, `Validator`, `Coding Agent`, `Tester`, `Publisher`) and the
structured DB post/commit steps.
