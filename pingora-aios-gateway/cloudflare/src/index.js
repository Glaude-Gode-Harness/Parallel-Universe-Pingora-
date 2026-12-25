import { DurableObject, WorkerEntrypoint } from "cloudflare:workers";

const CLIENT_TOKEN_HEADER = "x-aios-gateway-token";
const CONTAINER_PORT = 8080;
const START_ATTEMPTS = 300;
const INACTIVITY_TIMEOUT_MS = 10 * 60 * 1000;
const START_INTERVAL_MS = 200;
const ALLOWED_PREFIXES = ["/v1/responses", "/v1/files", "/v1/vector_stores"];
// The only upstream host the container may reach. Keep in sync with the
// gateway's OPENAI_UPSTREAM / OPENAI_SNI (api.openai.com:443 by default).
const ALLOWED_OPENAI_HOST = "api.openai.com";
// Created by the platform once an HTTPS outbound intercept is registered.
// pingora-core loads platform roots through rustls-native-certs, which honors
// SSL_CERT_FILE, so the gateway trusts the interception CA at runtime.
const OUTBOUND_CA_FILE = "/etc/cloudflare/certs/cloudflare-containers-ca.crt";

const json = (status, body) =>
  Response.json(body, {
    status,
    headers: { "Cache-Control": "no-store" },
  });

// Path policy shared with the Rust gateway's `allowed_path` (owner review,
// 2026-12-24). A path is allowed only if it is a literal, clean path under one
// of the allowed prefixes: no `.`/`..` segment, no percent-encoding (including
// `%2e%2e`, `..%2f`, `%2f` and double-encoded chains), no backslash, no control
// character and no empty interior segment (`//`). This stops
// `/v1/responses/../chat/completions` and encoded variants from passing the
// prefix check and then being normalised into a different OpenAI route by a URL
// parser or upstream decoder. Query strings are not part of `url.pathname`.
const isCleanPath = (path) => {
  if (typeof path !== "string" || !path.startsWith("/")) return false;
  if (path.includes("//") || path.includes("\\") || path.includes("%")) return false;
  for (let index = 0; index < path.length; index += 1) {
    const code = path.charCodeAt(index);
    if (code < 0x20 || code === 0x7f) return false;
  }
  return !path.split("/").some((segment) => segment === "." || segment === "..");
};

const allowedUpstreamPath = (path) =>
  isCleanPath(path) &&
  ALLOWED_PREFIXES.some((prefix) => path === prefix || path.startsWith(`${prefix}/`));

// Exported for the local logic test (literal dot segments cannot reach a
// WHATWG `URL.pathname` un-normalised, so the raw-path policy is also tested
// directly).
export const allowedPath = (path) =>
  path === "/health" || allowedUpstreamPath(path);

const constantTimeEqual = (left, right) => {
  const a = new TextEncoder().encode(left);
  const b = new TextEncoder().encode(right);
  if (a.length !== b.length) return false;
  let different = 0;
  for (let index = 0; index < a.length; index += 1) different |= a[index] ^ b[index];
  return different === 0;
};

const callerHasToken = (request, expected) => {
  const provided = request.headers.get(CLIENT_TOKEN_HEADER);
  return typeof provided === "string" && provided.length > 0 && constantTimeEqual(provided, expected);
};

/**
 * Outbound egress policy for the container. The container starts with
 * `enableInternet: false`, so the only host that resolves and leaves is the
 * intercepted OpenAI upstream. Every other HTTPS destination is refused here
 * as a second check.
 */
export class OpenAiOutbound extends WorkerEntrypoint {
  async fetch(request) {
    const url = new URL(request.url);
    if (
      url.protocol !== "https:" ||
      url.hostname !== ALLOWED_OPENAI_HOST ||
      (url.port !== "" && url.port !== "443") ||
      // Defence in depth: even on the allowed host, only a clean allowed path
      // may leave the container (never /v1/chat/completions or a traversal).
      !allowedUpstreamPath(url.pathname)
    ) {
      return new Response("Forbidden", { status: 403 });
    }
    return fetch(request);
  }
}

/**
 * Starts and forwards to the single Pingora gateway container. The Worker and the
 * container both require AIOS_GATEWAY_CLIENT_TOKEN; the key is handed to the
 * container only through start().env and never appears in responses or logs.
 */
export class GatewayContainer extends DurableObject {
  starting;
  outboundRegistered = false;

  constructor(ctx, env) {
    super(ctx, env);
    if (!ctx.container) throw new Error("No container is configured for GatewayContainer");
    this.outboundRegistered = false;
    if (ctx.container.running) {
      // A restarted Durable Object must restore the inactivity timeout for a
      // container that is still running. Intercepts are re-registered by
      // startAndWait() before the next request is forwarded.
      void ctx.blockConcurrencyWhile(() =>
        ctx.container.setInactivityTimeout(INACTIVITY_TIMEOUT_MS),
      );
    }
  }

  async fetch(request) {
    const url = new URL(request.url);
    if (!allowedPath(url.pathname)) return json(404, { error: "not_found" });

    const expected = this.env.AIOS_GATEWAY_CLIENT_TOKEN;
    if (!expected || !callerHasToken(request, expected)) return json(401, { error: "unauthorized" });

    this.starting ??= this.startAndWait().finally(() => {
      this.starting = undefined;
    });
    try {
      await this.starting;
    } catch {
      // Startup or the readiness loop failed. Return a generic error and never
      // echo the underlying cause (it can name internal state or a URL).
      return json(503, { error: "gateway_unavailable" });
    }

    url.protocol = "http:";
    url.host = "container";
    const forwarded = new Request(url, request);
    forwarded.headers.delete("host");
    return this.ctx.container.getTcpPort(CONTAINER_PORT).fetch(forwarded);
  }

  async startAndWait() {
    const container = this.ctx.container;
    if (!container) throw new Error("No container is configured for GatewayContainer");

    if (!container.running) {
      // Intercepts last until the container stops, so a fresh container needs
      // them registered again, and before start() so the CA file exists.
      this.outboundRegistered = false;
    }
    if (!this.outboundRegistered) {
      await container.interceptOutboundHttps(ALLOWED_OPENAI_HOST, this.ctx.exports.OpenAiOutbound);
      this.outboundRegistered = true;
    }

    if (!container.running) {
      const apiKey = this.env.OPENAI_API_KEY;
      const clientToken = this.env.AIOS_GATEWAY_CLIENT_TOKEN;
      if (!apiKey || !clientToken) throw new Error("Gateway secrets are not configured");
      const env = {
        OPENAI_API_KEY: apiKey,
        AIOS_GATEWAY_CLIENT_TOKEN: clientToken,
        SSL_CERT_FILE: OUTBOUND_CA_FILE,
      };
      // Optional container tuning: pass the body cap through when the Worker var
      // is configured. The container defaults to 16 MiB when it is absent.
      const maxBodyBytes = this.env.AIOS_GATEWAY_MAX_BODY_BYTES;
      if (
        maxBodyBytes !== undefined &&
        maxBodyBytes !== null &&
        String(maxBodyBytes).trim() !== ""
      ) {
        env.AIOS_GATEWAY_MAX_BODY_BYTES = String(maxBodyBytes).trim();
      }
      container.start({
        image: container.images.gateway,
        instance: "lite",
        enableInternet: false,
        env,
      });
    }

    await container.setInactivityTimeout(INACTIVITY_TIMEOUT_MS);

    const port = container.getTcpPort(CONTAINER_PORT);
    let lastError;
    for (let attempt = 0; attempt < START_ATTEMPTS; attempt += 1) {
      try {
        const health = await port.fetch("http://container/health", {
          signal: AbortSignal.timeout(1000),
        });
        await health.body?.cancel();
        if (health.ok) return;
        lastError = new Error(`Gateway health returned ${health.status}`);
      } catch (error) {
        lastError = error;
      }
      await new Promise((resolve) => setTimeout(resolve, START_INTERVAL_MS));
    }
    // Do not leave a container that never became healthy running: the next
    // request starts a fresh one and re-registers the outbound intercept.
    try {
      await container.destroy();
    } catch {
      // Ignore; the next request retries the health check.
    }
    this.outboundRegistered = false;
    throw new Error("Gateway container did not become ready", { cause: lastError });
  }
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (!allowedPath(url.pathname)) return json(404, { error: "not_found" });

    const expected = env.AIOS_GATEWAY_CLIENT_TOKEN;
    if (!expected) return json(503, { error: "gateway_token_not_configured" });
    if (!env.OPENAI_API_KEY) return json(503, { error: "openai_key_not_configured" });
    if (!callerHasToken(request, expected)) return json(401, { error: "unauthorized" });

    const id = env.GATEWAY.idFromName("aios-gateway");
    return env.GATEWAY.get(id).fetch(request);
  },
};
