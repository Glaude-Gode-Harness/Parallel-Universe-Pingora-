# Cloudflare Containers wrapper

This Worker is the Cloudflare boundary for the `pingora-aios-gateway` container. It:

- exposes only `/health` and the OpenAI Responses/Files/Vector Stores path prefixes;
- requires `x-aios-gateway-token` to equal the Worker secret `AIOS_GATEWAY_CLIENT_TOKEN`
  (constant-time comparison; missing/empty token configuration fails closed);
- starts the single Durable Object container (`idFromName("aios-gateway")`) with the OpenAI key
  passed only through `ctx.container.start().env`, and requires both secrets to be configured;
- starts the container with `enableInternet: false` and registers one HTTPS outbound intercept for
  `api.openai.com`; every other destination is refused. The intercept is re-registered before each
  new container and for a restarted Durable Object;
- forwards requests to the container on port 8080, removing the caller's `Host` header; the
  container replaces it with `OPENAI_HOST` (default `api.openai.com`);
- sets a 10-minute inactivity timeout and restores it in the Durable Object constructor when a
  restarted object finds the container running;
- returns a generic `503 {"error":"gateway_unavailable"}` when startup or the readiness loop
  fails (it never echoes the cause);
- never logs request headers, prompts, bodies or secrets (the Worker contains no `console.*` calls).

The container is **single-tenant (Phase 1)**: one owner / OpenAI organization key. There is no
per-tenant key or file/vector-store namespace isolation; `/v1/files` and `/v1/vector_stores` are
stateful in that one org. Do not deploy this as a multi-tenant proxy.

## Outbound egress

`OpenAiOutbound` is a `WorkerEntrypoint` used as the intercept handler. It only forwards
`https://api.openai.com` on the default port; anything else gets `403`. Because the container runs
with `enableInternet: false`, DNS/HTTP(S) to other hosts is denied before the handler is reached.

The Rust gateway connects to `api.openai.com:443` through rustls. `pingora-core` loads platform
root certificates via `rustls-native-certs`, which honors `SSL_CERT_FILE`; the wrapper therefore
sets `SSL_CERT_FILE=/etc/cloudflare/certs/cloudflare-containers-ca.crt`, the interception CA the
platform creates at runtime. If `OPENAI_UPSTREAM`/`OPENAI_SNI` is changed away from
`api.openai.com`, update `ALLOWED_OPENAI_HOST` in `src/index.js` too, or the container will have no
allowed egress.

This egress policy has been validated against the Cloudflare documentation and the local logic
test, **not** against a live deployed container. The first owner/Host deploy must confirm that the
intercepted TLS handshake to `api.openai.com` succeeds with the CA file.

## Prerequisites

- Docker running locally (Cloudflare builds and pushes the container image during deploy).
- Wrangler authenticated to the Cloudflare account with Containers enabled.
- The Worker secrets set through the host/owner deployment route:

```sh
wrangler secret put OPENAI_API_KEY
wrangler secret put AIOS_GATEWAY_CLIENT_TOKEN
```

Do not put either value in `wrangler.jsonc`, `.dev.vars`, source, logs or a chat message.

## Commands

```sh
npm install
npm test                          # local wrapper logic test; no Docker, Cloudflare or Wrangler auth
npx wrangler deploy --dry-run     # config check; deployment still needs auth and Docker
npx wrangler deploy
```

`npm test` runs `test/wrapper.test.mjs` in plain Node 24 with a `cloudflare:workers` stub and fake
Durable Object / container bindings. It covers path routing, token/secret checks, the single DO
identity, start/intercept/env/timeout arguments, readiness retries, concurrent startup sharing,
generic 503 + retry after a failed start, restarted-DO behaviour, the outbound handler's host
checks, and absence of console/secret output. It does not build the image or exercise the real
Containers runtime.

## Notes

- `wrangler.jsonc` keeps `compatibility_date` at 2026-12-24; `ctx.exports` (used for the
  `OpenAiOutbound` intercept binding) is automatic from 2025-11-17. `OpenAiOutbound` is a top-level
  export and needs no `exports` entry (the `exports` block is for Durable Object lifecycle).
- The Worker expects callers to send the value of `AIOS_GATEWAY_CLIENT_TOKEN` as
  `x-aios-gateway-token`. The container also checks that token.
- The Durable Object instance is a single gateway identity (`idFromName("aios-gateway")`); it is not
  a per-user instance. Multi-tenant isolation is future work.
- The readiness loop tries 300 times at 200 ms (plus up to 1 s per health request). On exhaustion
  it destroys the unhealthy container so the next request starts fresh. That exhaustion branch is
  code-reviewed only; the fast local test exercises startup failure and health retry, not the
  full 60 s timeout.
- The container image is defined by [`../Dockerfile`](../Dockerfile) with build context at the
  repository root. Wrangler builds it with `--features tls` via the Dockerfile.
