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

Every other path is rejected before the credential is added. The caller's `Authorization`, cookies,
proxy-authorization and gateway token are removed upstream; the configured `OPENAI_API_KEY` is
inserted as `Authorization: Bearer ...`, and the configured `OPENAI_HOST` replaces the caller's
`Host`. Prompts, bodies, headers and the key are never logged.

## Scope: single-tenant, network-plane only

- **Single-tenant (Phase 1).** One owner / OpenAI organization key is configured in the container.
  There is no per-tenant key, organization, project or file/vector-store namespace isolation.
  `/v1/files` and `/v1/vector_stores` are stateful in that one OpenAI org, so every caller allowed
  through shares that state. Per-tenant key and namespace isolation is future work; do not deploy
  this as a multi-tenant proxy.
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

No secret belongs in this repository, a Dockerfile, a test or a log. The container receives the key
through its runtime secret environment. When `AIOS_GATEWAY_CLIENT_TOKEN` is unset, any caller that
can reach the container port can spend the configured key; the Cloudflare wrapper always sets and
requires it.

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
