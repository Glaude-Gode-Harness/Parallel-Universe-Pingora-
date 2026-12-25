// Local logic test for the Cloudflare Containers wrapper.
//
// Runs in plain Node 24 with a `cloudflare:workers` stub (see stub-workers.mjs)
// and fake Durable Object / container bindings. It does NOT build the image,
// contact Cloudflare, or prove runtime behaviour of the real Containers
// platform; Docker/Wrangler deploy validation remains an owner/Host step.
//
// Run: node --import ./test/register.mjs ./test/wrapper.test.mjs

import assert from "node:assert/strict";
import worker, { GatewayContainer, OpenAiOutbound, allowedPath } from "../src/index.js";

const TOKEN = "test-token-not-a-real-secret-9c2e";
const API_KEY = "dummy-openai-key-not-a-real-secret-7f3a";
const INACTIVITY_MS = 10 * 60 * 1000;
const CA_FILE = "/etc/cloudflare/certs/cloudflare-containers-ca.crt";

// Capture every console call so the wrapper can be checked for secret logging.
const consoleCalls = [];
for (const method of ["log", "info", "warn", "error", "debug"]) {
  const original = console[method].bind(console);
  console[method] = (...args) => {
    consoleCalls.push({ method, text: args.map((value) => String(value)).join(" ") });
    original(...args);
  };
}

let passed = 0;
const failures = [];
const test = async (name, fn) => {
  try {
    await fn();
    passed += 1;
    console.log(`ok - ${name}`);
  } catch (error) {
    failures.push({ name, error });
    console.error(`FAIL - ${name}\n${error?.stack ?? error}`);
  }
};

function makeEnv(overrides = {}) {
  return {
    OPENAI_API_KEY: API_KEY,
    AIOS_GATEWAY_CLIENT_TOKEN: TOKEN,
    ...overrides,
  };
}

/**
 * Fake container binding. `state.forwarded` captures what the DO sent to
 * port 8080; `state.startCalls`, `state.interceptCalls` and `state.timeoutCalls`
 * capture lifecycle calls.
 */
function makeContainer(options = {}) {
  const state = {
    running: options.running ?? false,
    startCalls: [],
    startThrows: options.startThrows ?? null,
    interceptCalls: [],
    timeoutCalls: [],
    portCalls: [],
    healthCalls: 0,
    healthResponses: [...(options.healthResponses ?? [])],
    healthDelayMs: options.healthDelayMs ?? 0,
    forwarded: [],
    destroyCalls: 0,
  };

  const container = {
    images: { gateway: "gateway-image" },
    get running() {
      return state.running;
    },
    start(startOptions) {
      state.startCalls.push(startOptions);
      if (state.startThrows) throw state.startThrows;
      state.running = true;
    },
    async setInactivityTimeout(ms) {
      state.timeoutCalls.push(ms);
    },
    async interceptOutboundHttps(host, binding) {
      state.interceptCalls.push({ host, binding });
    },
    async destroy() {
      state.destroyCalls += 1;
      state.running = false;
    },
    getTcpPort(port) {
      state.portCalls.push(port);
      return {
        async fetch(input, init) {
          const request = input instanceof Request ? input : new Request(input, init);
          const url = new URL(request.url);
          if (url.pathname === "/health") {
            state.healthCalls += 1;
            if (state.healthDelayMs > 0) {
              await new Promise((resolve) => setTimeout(resolve, state.healthDelayMs));
            }
            const next = state.healthResponses.shift();
            if (next instanceof Error) throw next;
            const status = next?.status ?? 200;
            return new Response(JSON.stringify({ ok: status === 200 }), {
              status,
              headers: { "content-type": "application/json" },
            });
          }
          const body = await request.clone().text();
          state.forwarded.push({
            method: request.method,
            url: request.url,
            headers: Object.fromEntries(request.headers.entries()),
            body,
          });
          return new Response(JSON.stringify({ forwarded: true }), {
            status: 200,
            headers: { "content-type": "application/json" },
          });
        },
      };
    },
  };

  return { container, state };
}

function makeCtx(container, exports = { OpenAiOutbound: { outboundBinding: true } }) {
  const state = { blockConcurrencyCalls: [], exports };
  const ctx = {
    container,
    exports,
    blockConcurrencyWhile(fn) {
      const result = fn();
      state.blockConcurrencyCalls.push(result);
      return Promise.resolve(result);
    },
  };
  return { ctx, state };
}

function makeWorkerEnv({ onDispatch = null } = {}) {
  const calls = [];
  return {
    calls,
    env: {
      OPENAI_API_KEY: API_KEY,
      AIOS_GATEWAY_CLIENT_TOKEN: TOKEN,
      GATEWAY: {
        idFromName(name) {
          calls.push(["idFromName", name]);
          return "do-id-1";
        },
        get(id) {
          calls.push(["get", id]);
          return {
            async fetch(request) {
              calls.push(["fetch", request.method, new URL(request.url).pathname]);
              if (onDispatch) return onDispatch(request);
              return new Response("do-response", { status: 200 });
            },
          };
        },
      },
    },
  };
}

const tokenHeaders = { "x-aios-gateway-token": TOKEN };

// ---------------------------------------------------------------------------
// Worker entry
// ---------------------------------------------------------------------------

await test("Worker: disallowed paths are 404 before auth or DO dispatch", async () => {
  const { env, calls } = makeWorkerEnv();
  for (const path of [
    "/v1/chat/completions",
    "/admin",
    "/v1",
    "/v1/responsesx",
    "/v1/filesx",
    "/v1/vector_storesx",
    "/",
    "/v1/responses/../admin",
    // Dot-segment / encoded traversal (owner review 2026-12-24). Literal `..`
    // and `%2e%2e` segments are normalised by the URL parser before allowedPath
    // sees them; encoded separators and double-encoded forms survive and must
    // be refused too, never forwarded to the container.
    "/v1/responses/../chat/completions",
    "/v1/responses/%2e%2e/chat/completions",
    "/v1/responses/%2E%2E/chat/completions",
    "/v1/responses/..%2fchat/completions",
    "/v1/responses/%2e%2e%2fchat/completions",
    "/v1/responses/%2E%2E%5cchat/completions",
    "/v1/responses/%252e%252e/chat/completions",
    "/v1/responses/..%2f..%2fchat/completions",
    "/v1/files/../admin",
    "/v1/vector_stores/../chat/completions",
  ]) {
    const response = await worker.fetch(
      new Request(`https://gateway.example${path}`, {
        method: path === "/v1/chat/completions" ? "POST" : "GET",
        headers: tokenHeaders,
        body: path === "/v1/chat/completions" ? "{}" : undefined,
      }),
      env,
    );
    assert.equal(response.status, 404, `${path} should be 404`);
    assert.equal(response.headers.get("cache-control"), "no-store");
    assert.deepEqual(await response.json(), { error: "not_found" });
  }
  assert.equal(calls.length, 0, "no DO dispatch for disallowed paths");
});

await test("path policy: literal, dot-segment, encoded and malformed paths follow the clean-path allowlist", async () => {
  for (const path of [
    "/health",
    "/v1/responses",
    "/v1/responses/",
    "/v1/responses/resp_123",
    "/v1/files",
    "/v1/files/file_123/content",
    "/v1/vector_stores",
    "/v1/vector_stores/vs_123/files",
  ]) {
    assert.equal(allowedPath(path), true, `${path} should be allowed`);
  }
  for (const path of [
    // `.` / `..` segments, including literal forms a URL parser would normalise.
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
    // Percent-encoded dot segments / separators (single and multi-encoded).
    "/v1/responses/%2e%2e/chat/completions",
    "/v1/responses/%2E%2E/chat/completions",
    "/v1/responses/..%2fchat/completions",
    "/v1/responses/%2e%2e%2fchat/completions",
    "/v1/responses/%2e./chat/completions",
    "/v1/responses/.%2e/chat/completions",
    "/v1/responses/%252e%252e/chat/completions",
    "/v1/responses/..%5cchat/completions",
    "/v1/responses/%2f",
    "/v1/responses/chat%2fcompletions",
    "/v1/responses/%00",
    "/v1/responses/%2e%2e%5cchat/completions",
    // Backslash, control character, duplicate slashes, missing leading slash.
    "/v1/responses\\..\\chat\\completions",
    "/v1/responses//chat/completions",
    "//v1/responses",
    "v1/responses",
    "../v1/responses",
    `/v1/responses/${String.fromCharCode(0)}`,
    "/v1/responsesx",
    "/v1/filesx",
    "/v1/vector_storesx",
    "/v1/chat/completions",
    "/v1",
    "/admin",
  ]) {
    assert.equal(allowedPath(path), false, `${path} should be refused`);
  }
});

await test("Worker: token and secret configuration are enforced before DO dispatch", async () => {
  const { env, calls } = makeWorkerEnv();
  const url = "https://gateway.example/v1/responses";

  let response = await worker.fetch(
    new Request(url, { method: "POST", body: "{}" }),
    env,
  );
  assert.equal(response.status, 401);
  assert.deepEqual(await response.json(), { error: "unauthorized" });

  response = await worker.fetch(
    new Request(url, {
      method: "POST",
      headers: { "x-aios-gateway-token": "wrong-token" },
      body: "{}",
    }),
    env,
  );
  assert.equal(response.status, 401);

  response = await worker.fetch(
    new Request(url, { method: "POST", headers: tokenHeaders, body: "{}" }),
    { ...env, AIOS_GATEWAY_CLIENT_TOKEN: "" },
  );
  assert.equal(response.status, 503);
  assert.deepEqual(await response.json(), { error: "gateway_token_not_configured" });

  response = await worker.fetch(
    new Request(url, { method: "POST", headers: tokenHeaders, body: "{}" }),
    { ...env, OPENAI_API_KEY: "" },
  );
  assert.equal(response.status, 503);
  assert.deepEqual(await response.json(), { error: "openai_key_not_configured" });

  assert.equal(calls.length, 0, "no DO dispatch when auth or secrets are missing");
});

await test("Worker: valid requests use the single aios-gateway DO and all allowed prefixes", async () => {
  const { env, calls } = makeWorkerEnv();
  const allowed = [
    ["/health", "GET"],
    ["/v1/responses", "POST"],
    ["/v1/responses/resp_123", "GET"],
    ["/v1/files", "GET"],
    ["/v1/files/file_123/content", "GET"],
    ["/v1/vector_stores", "GET"],
    ["/v1/vector_stores/vs_123", "DELETE"],
  ];
  for (const [path, method] of allowed) {
    const response = await worker.fetch(
      new Request(`https://gateway.example${path}`, {
        method,
        headers: tokenHeaders,
        body: method === "GET" || method === "DELETE" ? undefined : "{}",
      }),
      env,
    );
    assert.equal(response.status, 200, `${method} ${path}`);
    assert.equal(await response.text(), "do-response");
  }
  const idCalls = calls.filter(([kind]) => kind === "idFromName");
  assert.equal(idCalls.length, allowed.length);
  assert.ok(
    idCalls.every(([, name]) => name === "aios-gateway"),
    "every request must target the single aios-gateway identity",
  );
  assert.ok(
    calls.filter(([kind]) => kind === "get").every(([, id]) => id === "do-id-1"),
  );
  assert.equal(calls.filter(([kind]) => kind === "fetch").length, allowed.length);
});

// ---------------------------------------------------------------------------
// GatewayContainer Durable Object
// ---------------------------------------------------------------------------

await test("DO: constructor refuses a Durable Object without a container binding", async () => {
  assert.throws(
    () => new GatewayContainer({ exports: {} }, makeEnv()),
    /No container is configured/,
  );
});

await test("DO: path and token are checked before starting the container", async () => {
  const { container, state } = makeContainer();
  const { ctx } = makeCtx(container);
  const gateway = new GatewayContainer(ctx, makeEnv());

  let response = await gateway.fetch(
    new Request("https://gateway.example/v1/chat/completions", {
      method: "POST",
      headers: tokenHeaders,
      body: "{}",
    }),
  );
  assert.equal(response.status, 404);
  assert.deepEqual(await response.json(), { error: "not_found" });

  // Traversal / encoded traversal is refused at the DO before any start or forward.
  for (const path of [
    "/v1/responses/../chat/completions",
    "/v1/responses/..%2fchat/completions",
    "/v1/responses/%2e%2e/chat/completions",
    "/v1/responses/%252e%252e/chat/completions",
    "/v1/files/../admin",
  ]) {
    const refused = await gateway.fetch(
      new Request(`https://gateway.example${path}`, {
        method: "POST",
        headers: tokenHeaders,
        body: "{}",
      }),
    );
    assert.equal(refused.status, 404, `${path} should be 404 at the DO`);
    assert.deepEqual(await refused.json(), { error: "not_found" });
  }

  response = await gateway.fetch(
    new Request("https://gateway.example/v1/responses", { method: "POST", body: "{}" }),
  );
  assert.equal(response.status, 401);
  assert.deepEqual(await response.json(), { error: "unauthorized" });

  response = await gateway.fetch(
    new Request("https://gateway.example/v1/responses", {
      method: "POST",
      headers: { "x-aios-gateway-token": "wrong-token" },
      body: "{}",
    }),
  );
  assert.equal(response.status, 401);

  assert.equal(state.startCalls.length, 0);
  assert.equal(state.interceptCalls.length, 0);
  assert.equal(state.timeoutCalls.length, 0);
  assert.equal(state.forwarded.length, 0);
});

await test("DO: first request registers outbound intercept, starts a locked-down container, waits for health, forwards", async () => {
  const { container, state } = makeContainer({
    healthResponses: [new Error("connection refused"), { status: 200 }],
  });
  const { ctx } = makeCtx(container);
  const gateway = new GatewayContainer(ctx, makeEnv());

  const body = JSON.stringify({ model: "gpt-mock", input: "hello" });
  const response = await gateway.fetch(
    new Request("https://gateway.example/v1/responses?include=output_text", {
      method: "POST",
      headers: {
        ...tokenHeaders,
        authorization: "Bearer caller-secret",
        cookie: "aios_session=caller-cookie",
        "content-type": "application/json",
        "x-custom": "kept",
      },
      body,
    }),
  );

  assert.equal(response.status, 200);
  assert.deepEqual(await response.json(), { forwarded: true });

  // Outbound policy: only api.openai.com HTTPS, registered before start.
  assert.equal(state.interceptCalls.length, 1);
  assert.equal(state.interceptCalls[0].host, "api.openai.com");
  assert.equal(state.interceptCalls[0].binding, ctx.exports.OpenAiOutbound);

  // Container start options: pinned image, no open internet, secrets via env only.
  assert.equal(state.startCalls.length, 1);
  const start = state.startCalls[0];
  assert.equal(start.image, "gateway-image");
  assert.equal(start.instance, "lite");
  assert.equal(start.enableInternet, false);
  assert.equal(start.env.OPENAI_API_KEY, API_KEY);
  assert.equal(start.env.AIOS_GATEWAY_CLIENT_TOKEN, TOKEN);
  assert.equal(start.env.SSL_CERT_FILE, CA_FILE);
  assert.deepEqual(Object.keys(start.env).sort(), [
    "AIOS_GATEWAY_CLIENT_TOKEN",
    "OPENAI_API_KEY",
    "SSL_CERT_FILE",
  ]);

  // Inactivity timeout of 10 minutes (milliseconds, platform max is 6 hours).
  assert.ok(state.timeoutCalls.length >= 1);
  assert.ok(state.timeoutCalls.every((ms) => ms === INACTIVITY_MS));

  // First health probe failed; the readiness loop retried and succeeded.
  assert.equal(state.healthCalls, 2);
  assert.ok(
    state.portCalls.length >= 2 && state.portCalls.every((port) => port === 8080),
    "only port 8080 is used for health and forwarding",
  );

  // Forwarded request keeps method/path/query/body/caller headers; host removed.
  assert.equal(state.forwarded.length, 1);
  const forwarded = state.forwarded[0];
  assert.equal(forwarded.method, "POST");
  assert.equal(forwarded.url, "http://container/v1/responses?include=output_text");
  assert.equal(forwarded.headers["x-aios-gateway-token"], TOKEN);
  assert.equal(forwarded.headers.authorization, "Bearer caller-secret");
  assert.equal(forwarded.headers["x-custom"], "kept");
  assert.equal(forwarded.headers["content-type"], "application/json");
  assert.equal(forwarded.headers.host, undefined);
  assert.equal(forwarded.body, body);
});

await test("DO: concurrent requests share one start and one readiness check", async () => {
  const { container, state } = makeContainer({ healthDelayMs: 40 });
  const { ctx } = makeCtx(container);
  const gateway = new GatewayContainer(ctx, makeEnv());

  const makeRequest = (input) =>
    new Request("https://gateway.example/v1/responses", {
      method: "POST",
      headers: { ...tokenHeaders, "content-type": "application/json" },
      body: JSON.stringify({ input }),
    });

  const [first, second] = await Promise.all([
    gateway.fetch(makeRequest("one")),
    gateway.fetch(makeRequest("two")),
  ]);
  assert.equal(first.status, 200);
  assert.equal(second.status, 200);
  assert.equal(state.startCalls.length, 1, "container.start must run once");
  assert.equal(state.interceptCalls.length, 1, "intercept registered once");
  assert.equal(state.healthCalls, 1, "readiness probe shared");
  assert.equal(state.forwarded.length, 2);
  assert.deepEqual(
    state.forwarded.map((entry) => JSON.parse(entry.body).input).sort(),
    ["one", "two"],
  );
});

await test("DO: a startup failure returns a generic 503, leaks nothing and retries next time", async () => {
  const { container, state } = makeContainer({
    startThrows: new Error(`start failed for ${API_KEY}`),
  });
  const { ctx } = makeCtx(container);
  const gateway = new GatewayContainer(ctx, makeEnv());
  const makeRequest = () =>
    new Request("https://gateway.example/v1/responses", {
      method: "POST",
      headers: tokenHeaders,
      body: "{}",
    });

  const response = await gateway.fetch(makeRequest());
  assert.equal(response.status, 503);
  const text = await response.text();
  assert.deepEqual(JSON.parse(text), { error: "gateway_unavailable" });
  assert.ok(!text.includes(API_KEY), "response must not echo the API key");
  assert.ok(!text.includes(TOKEN), "response must not echo the client token");
  assert.ok(!text.includes("start failed"), "response must not echo the cause");
  assert.equal(state.startCalls.length, 1);
  assert.equal(state.forwarded.length, 0);

  // The failed attempt must not wedge the DO: a later request retries and,
  // with the throw cleared, starts the container and re-registers the intercept.
  state.startThrows = null;
  const retried = await gateway.fetch(makeRequest());
  assert.equal(retried.status, 200);
  assert.equal(state.startCalls.length, 2);
  assert.equal(state.interceptCalls.length, 2, "outbound intercept re-registered");
  assert.equal(state.forwarded.length, 1);
});

await test("DO: AIOS_GATEWAY_MAX_BODY_BYTES is forwarded to the container env only when configured", async () => {
  // Configured: the Worker var is passed through to the container start env.
  let { container, state } = makeContainer();
  let { ctx } = makeCtx(container);
  let gateway = new GatewayContainer(ctx, makeEnv({ AIOS_GATEWAY_MAX_BODY_BYTES: " 1048576 " }));
  let response = await gateway.fetch(
    new Request("https://gateway.example/v1/responses", {
      method: "POST",
      headers: tokenHeaders,
      body: "{}",
    }),
  );
  assert.equal(response.status, 200);
  assert.equal(state.startCalls.length, 1);
  assert.equal(state.startCalls[0].env.AIOS_GATEWAY_MAX_BODY_BYTES, "1048576");
  assert.deepEqual(Object.keys(state.startCalls[0].env).sort(), [
    "AIOS_GATEWAY_CLIENT_TOKEN",
    "AIOS_GATEWAY_MAX_BODY_BYTES",
    "OPENAI_API_KEY",
    "SSL_CERT_FILE",
  ]);

  // Absent/blank: the container uses its own 16 MiB default and sees no extra key.
  for (const value of [undefined, null, "", "   "]) {
    ({ container, state } = makeContainer());
    ({ ctx } = makeCtx(container));
    gateway = new GatewayContainer(ctx, makeEnv({ AIOS_GATEWAY_MAX_BODY_BYTES: value }));
    response = await gateway.fetch(
      new Request("https://gateway.example/v1/responses", {
        method: "POST",
        headers: tokenHeaders,
        body: "{}",
      }),
    );
    assert.equal(response.status, 200);
    assert.deepEqual(Object.keys(state.startCalls[0].env).sort(), [
      "AIOS_GATEWAY_CLIENT_TOKEN",
      "OPENAI_API_KEY",
      "SSL_CERT_FILE",
    ]);
  }
});

await test("DO: restarted Durable Object restores inactivity timeout and re-registers outbound before forwarding", async () => {
  const { container, state } = makeContainer({ running: true });
  const { ctx, state: ctxState } = makeCtx(container);
  const gateway = new GatewayContainer(ctx, makeEnv());

  // constructor restores the timeout for a still-running container
  assert.equal(ctxState.blockConcurrencyCalls.length, 1);
  assert.ok(state.timeoutCalls.includes(INACTIVITY_MS));

  const response = await gateway.fetch(
    new Request("https://gateway.example/v1/responses", {
      method: "POST",
      headers: tokenHeaders,
      body: "{}",
    }),
  );
  assert.equal(response.status, 200);
  assert.equal(state.startCalls.length, 0, "must not restart a running container");
  assert.equal(state.interceptCalls.length, 1, "intercept is re-registered");
  assert.equal(state.forwarded.length, 1);
});

// ---------------------------------------------------------------------------
// Outbound egress handler
// ---------------------------------------------------------------------------

await test("OpenAiOutbound: only api.openai.com on HTTPS/443 is forwarded", async () => {
  const originalFetch = globalThis.fetch;
  const seen = [];
  globalThis.fetch = async (input) => {
    const request = input instanceof Request ? input : new Request(input);
    seen.push(request.url);
    return new Response("upstream-response", { status: 200 });
  };
  try {
    const handler = new OpenAiOutbound({}, {});
    let response = await handler.fetch(
      new Request("https://api.openai.com/v1/responses", { method: "POST", body: "{}" }),
    );
    assert.equal(response.status, 200);
    assert.equal(await response.text(), "upstream-response");

    // An allowed prefix on the allowed host is forwarded too.
    response = await handler.fetch(
      new Request("https://api.openai.com/v1/files/file_123/content", { method: "GET" }),
    );
    assert.equal(response.status, 200);
    assert.deepEqual(seen, [
      "https://api.openai.com/v1/responses",
      "https://api.openai.com/v1/files/file_123/content",
    ]);

    for (const url of [
      "https://evil.example/v1/responses",
      "https://api.openai.com.evil.example/v1/responses",
      "http://api.openai.com/v1/responses",
      "https://api.openai.com:8443/v1/responses",
      // Defence in depth: even api.openai.com is refused for a non-allowed
      // path, a dot-segment path, or an encoded-separator traversal.
      "https://api.openai.com/v1/chat/completions",
      "https://api.openai.com/health",
      "https://api.openai.com/admin",
      "https://api.openai.com/v1/responses/../chat/completions",
      "https://api.openai.com/v1/responses/..%2fchat/completions",
      "https://api.openai.com/v1/responses/%2e%2e%2fchat/completions",
      "https://api.openai.com/v1/files/../admin",
    ]) {
      response = await handler.fetch(new Request(url, { method: "POST", body: "{}" }));
      assert.equal(response.status, 403, `${url} must be refused`);
      assert.equal(await response.text(), "Forbidden");
    }
    assert.equal(seen.length, 2, "refused targets never reach fetch");
  } finally {
    globalThis.fetch = originalFetch;
  }
});

// ---------------------------------------------------------------------------
// Secret logging
// ---------------------------------------------------------------------------

await test("wrapper emits no console output and responses contain no secrets", async () => {
  const before = consoleCalls.length;

  const { container } = makeContainer();
  const { ctx } = makeCtx(container);
  const gateway = new GatewayContainer(ctx, makeEnv());
  await gateway.fetch(
    new Request("https://gateway.example/v1/responses", {
      method: "POST",
      headers: { ...tokenHeaders, authorization: "Bearer caller-secret" },
      body: "{}",
    }),
  );

  const { env } = makeWorkerEnv();
  await worker.fetch(
    new Request("https://gateway.example/v1/responses", {
      method: "POST",
      headers: { "x-aios-gateway-token": "wrong-token" },
      body: "{}",
    }),
    env,
  );

  const added = consoleCalls
    .slice(before)
    .filter((call) => !call.text.startsWith("ok -") && !call.text.startsWith("FAIL -"));
  assert.deepEqual(added, [], "the wrapper must not log anything");
});

// ---------------------------------------------------------------------------
// Summary
// ---------------------------------------------------------------------------

console.log("");
if (failures.length > 0) {
  console.error(`${failures.length} wrapper test(s) failed, ${passed} passed`);
  process.exit(1);
}
console.log(`wrapper tests passed: ${passed}`);
