# AI OS Phase 1 — Decision Sheet

> **Publication note (docs-only branch):** tenant identifiers — account IDs, database UUIDs, hostnames, email addresses and local paths — are redacted in this copy. Internal service names are retained. The authoritative copy lives in the private workspace.

**Status:** working decision sheet, 2026-12-24 (Round 5).
**Owner:** Jason (final authority). **Author:** rt/lead.
**Purpose:** the short-form authority on what is settled, what is open, and what each workstream may assume. Long-form evidence stays in `AI-OS-DESKTOP-HOME-ARCHITECTURE.md` (surfaces and desktop) and `AI-OS-PHASE1-SYSTEM-MAP.md` (chat and container orchestration).

**Rule for every agent and human:** build against a DECIDED item. Do not build against an OPEN item without the owner's choice. Do not build past a GATE.

**Status vocabulary**

| Status | Meaning |
| --- | --- |
| **DECIDED (owner)** | The owner has stated or confirmed it. Treat as fixed. |
| **DECIDED (engineering)** | A reversible implementation choice inside a decided boundary. Record it; do not relitigate it. |
| **OPEN** | Owner choice required. The recommendation and the blocker are stated. |
| **GATE** | Not a choice: a fact or an action that blocks work until it is true. |

---

## 1. The canonical stack

One chat. One gate boundary. One knowledge plane. One execution plane.

| Layer | Canonical | Not this |
| --- | --- | --- |
| Chat / orchestration | Cloudflare OS Workshop experimental chat | An AI OS `/api/chat` tool loop, the DSH Gemini chat as a second authority, a new intent router |
| Structured input | MCP (`gatekeeper-mcp` → `repo-research-mcp`) with server-side validation | Free-form prompt contracts, unvalidated tool arguments |
| Gates / laps | `runbooks` + `runbook_steps` + `runbook_gates` + `project_payload` phase 0 (Lap 0) | A `laps` table, `node_contract_json` as a gate engine, a second validator |
| Knowledge | `platform-economics-bi` D1 | A second knowledge graph |
| Execution | Pingora container (network plane) behind MCP | Raw `/v1/responses` as the product I/O contract |
| Surfaces | AI OS Workers (Home, Projects, Apps, Planner, Browser) + DSH | A second shell, a second chat, a second settings system |
| Supervision | Watchdog (functional supervision) / Gatekeepers (external plumbing) | Watchdog as a gatekeeper, Gatekeeper as a supervisor |

---

## 2. Decided

### D1 — Canonical chat and control plane
**Status: DECIDED (owner).**

The canonical chat is the **Cloudflare OS Workshop experimental chat**. Chat, intent and the tool loop belong to it. `aios-api` is a **read/control API for surfaces** — Access identity, Projects and Apps reads, Watchdog posture — and is not the owner of chat or intent. A `route_surface` tool may survive only as a **non-authoritative UI hint** validated against a surface registry; it is not a routing authority, and the AI OS does not get a second `/api/chat` implementation.

**Why:** the plan otherwise carries three model stacks (AI OS web DeepSeek, DSH Gemini/Harness, container OpenAI Responses) and two orchestration boundaries. Nothing can be verified while three of them are live.

**Blocks until adopted by every workstream:** Home gateway, surface navigation, any chat UI work, intent tests.

**What changed:** `AI-OS-DESKTOP-HOME-ARCHITECTURE.md` now carries a canonical reconciliation at the top; executive-summary items 2 and 4 and §4.3 are annotated as superseded. `AI-OS-PHASE1-SYSTEM-MAP.md` is the authority for chat and container orchestration.

---

### D2 — Single gate and lap boundary
**Status: DECIDED (owner, restated).**

MCP is the communication boundary with the container and its elements, and the place where structure and gates are validated. Laps are programmed in the runbooks; `project_payload` phase 0 is the structured Lap 0 record. The NULL app settings contract **references** `runbook_steps` / `runbook_gates` by key — it is not a second lap store, a second gate engine or a second validator.

**Why:** this is the owner's own layer correction, and it is the cheapest part of the architecture: the runbook tables and `project_payload` already exist. A parallel `node_contract_json` gate engine would double the validation surface and split the audit trail.

**Blocks:** app registry schema (G1-APP), gated execution wiring, structured output and acceptance.

**Depends on:** B4 (MCP server-side validation) — the boundary is not a boundary until the MCP validates shape.

---

### D3 — Pingora Phase 1 scope and isolation
**Status: DECIDED (engineering scope; adoption still open, see O5).**

For Phase 1 the gateway is **single-tenant**: one owner, one server-side `OPENAI_API_KEY`, one OpenAI organisation. `/v1/files` and `/v1/vector_stores` are stateful resources and therefore land in that one organisation. The token guard at the Durable Object is the entire security model.

**Consequence to state plainly, not discover later:** the gateway is **not multi-tenant**, and "strips client auth, injects server key" must not be described as though it were. Before any second user or tenant, a per-tenant key/namespace model is required (per-tenant OpenAI project keys, or a per-tenant file/vector-store namespace with ownership records). Write this limitation into the container README and the Phase 1 map so it cannot be read as ready.

**Blocks:** nothing in Phase 1. Blocks any multi-user claim, any shared deployment, and any benchmark that mixes tenants.

---

### D4 — MCP input validation is mandatory
**Status: DECIDED (engineering, restating the owner's boundary).**

Because MCP is where structure is validated, the MCP validates **shape** before the handler runs: a declared, versioned input schema per tool, a structured error on failure, and no handler invocation on an invalid argument. This is the one place where the current implementation contradicts the stated architecture — `repo-research-mcp` deliberately has no server-side schema layer ("why no schema").

**Scope limit:** validation certifies **shape only**. It must not attempt to certify that a claim is *true*; claim truth stays with evidence re-resolution and the runbook gates. Do not let "validated contract" drift into "certified content".

**Blocks:** D2 in practice. A boundary that does not validate is not a boundary.
**Tracked as:** B4 (the work), not a further decision.

---

### D5 — Access identity forwarding
**Status: DECIDED (engineering).**

Access identity does not propagate through service bindings. A surface Worker therefore **verifies the Access JWT itself** against the team's public keys and forwards verified claims over the binding; `aios-api` re-checks authorization on every call and never accepts an unverified email. A token minted by a surface Worker is not proof of a user, and a caller-supplied email header outside Access is never identity.

**Why decided rather than open:** the alternative (a shared signing secret between Workers) makes every surface a universal identity minter, which turns the API's authorization check into theatre.

**Blocks:** any multi-Worker topology (O1). If O1 chooses one path-routed Worker, this collapses to a single verification point — another argument for O1's recommendation.

---

## 3. Open decisions

### O1 — Surface topology
**Status: OPEN. Owner decision required.**

**The question:** one Worker with path-based surfaces (`aios.[owner-domain]/projects`, `/apps`, …), or one Worker and primary subdomain per surface?

**Tension to record honestly:** the Owner's stated direction (`AI-OS-DESKTOP-HOME-ARCHITECTURE.md` §2) is one Worker and a primary subdomain per surface. The recommendation below is a **sequencing proposal, not a reversal** — it defers the split, it does not deny it.

**Recommendation:** start with one path-routed Worker. Split later only when a real isolation, access-policy or performance requirement appears. Reasons:
- It collapses five of the desktop document's open decisions into one: hostname pattern, certificate/ACM plan, Access destination list, the fate of `aios-desktop.[account].workers.dev`, and per-surface `wrangler.jsonc` drift.
- Six Workers, six custom domains, six Access destinations and six certificate decisions for one user is operational surface with no functional gain yet.
- Path routing is reversible; a public hostname that has been handed out and indexed is not.

**Blocks:** hostnames, Access applications, certificates, surface Worker configs, and the Home-gateway gate onward (`G3` in the desktop runbook).

**Unblocks when:** the owner picks path-routed first, per-surface now, or per-surface later with a named trigger.

---

### O2 — App registry authority
**Status: OPEN. Owner decision required.**

**The question:** where do app instances live, and what is an "app"?

- **Option A — AI OS app registry first.** A table of app records (`id`, `slug`, `name`, `template_id`, `runtime`, `url`, `status`, plus opaque `settings_json` validated by an evolving schema). Each record points at a surface Worker, a Cloudflare OS gadget, an external URL, or a gated node. No new sandbox runtime.
- **Option B — Cloudflare OS Gadget kernel as the runtime.** Apps read the user's gadgets through a service binding to `workshop-backend`; the canvas loads the gadget; gatekeepers handle external access.
- **Both, with `runtime` as the discriminator.**

**Recommendation:** Option A now, `runtime` field included from day one so B is an integration rather than a migration. Do **not** freeze the ~20-field NULL app settings schema before the first app exists — start with six columns and an opaque `settings_json`; the schema will be wrong until there is an instance to validate it against.

**Registry DB:** a new table in `race-team-findings` D1 (recommended — Projects remain untouched and an app may belong to a project) unless the owner decides app product data needs its own D1.

**Blocks:** Apps surface, G1-APP, the NULL app settings contract, any "app icon loads Cloudflare AIOS" work.

---

### O3 — Retrieval index (the G1-K dependency)
**Status: OPEN. Owner decision required.**

**The fact:** the knowledge plane exists (`platform-economics-bi`, 1,133 nodes / 1,835 edges / 177 claims / 10 source documents / 177 passages / 2 ingestion runs), but there is **no vector or embedding table**, and Cloudflare OS's own plan says "no search index exists … a separate project." The desktop document defers retrieval as "an addition for retrieval."

**Why it is not deferrable:** the entire chat premise is bounded retrieved evidence per turn. Without an index, every turn either queries BI D1 directly (a latency floor and no relevance ranking) or inlines attachments — which is the exact behaviour the architecture exists to eliminate. G1-K requires the retrieval contract before any surface ships.

**Recommendation:** fund a retrieval layer before G1-K — D1 FTS first (cheap, exact, good enough for a small corpus), Vectorize or AI Search only if recall demands it. Alternative: move G1-K after the first surface and ship that surface with **explicit document open** rather than inlined attachments. Either is defensible. Shipping attachments-in-prompt and calling the gate met is not.

**Blocks:** G1-K, chat ingest, any surface claiming the new chat behaviour.

---

### O4 — Watchdog authority boundary
**Status: OPEN. Owner decision required.**

**Settled:** Watchdog is functional supervision (agents, messaging, administration, tokens, identity, pause/steer). Gatekeepers are external-service plumbing. MCP and the runbook gates validate execution. The new home must not become another gatekeeper, and the Watchdog must not become the gate engine.

**Open:** which actions the home chat may **propose** (pause, steer, create project), who **executes** them (Watchdog Admin / Host), and what the first read-only posture API exposes.

**Recommendation:** read-only `GET /api/watchdog` first (watch mode, approvals, active/paused agents, token and cost summary, open incidents). Actions follow propose → approve → execute, returning an approval/audit reference. No direct D1 writes from a browser; no admin token in the client; no surface-local authority.

**Blocks:** Watchdog panel, home chat tools, and the Apps and PC-entry gates in the desktop runbook.

---

### O5 — Pingora adoption
**Status: OPEN. Owner decision required after the benchmark.**

The gateway is built and tested locally (3 tests no-TLS, 3 with TLS); it is not deployed and no live Responses call has been made. Adoption requires the three-configuration benchmark: (1) direct Workers integrations, (2) gated scheduling with direct integrations, (3) gated scheduling with the Pingora gateway — reporting cost per accepted outcome, p50/p95 latency, error and retry rates, and connection reuse.

**Recommendation:** do not adopt on the strength of an isolated proxy benchmark. The honest prediction is a small delta, because the bottleneck in this system is gate latency and provider rate limits, not TCP setup. Pingora earns its place in a narrower case: many tenants over many upstreams with per-tenant policy and mTLS that must not pay a per-request Worker invocation. If the benchmark does not show end-to-end savings, keep the direct path and record why.

**Blocks:** network-plane claims, any "governed velocity" figure that depends on the gateway.

---

## 4. Blocking gates (B1–B7)

Gates are not choices. Each one is a fact or an action that blocks work until it is true.

**Naming note:** these are numbered **B** (blocker) deliberately, so they do not collide with the runbook's own gate keys (`rb/*` steps carry `G0`–`G5`) or with the desktop runbook's deployment gates (`G0`–`G9`, plus `G1-UI`, `G1-APP`, `G1-K`). When you see a bare `G` number, it is a runbook gate, not one of these.

| # | Gate | State | What it blocks | Owner of the fix |
| --- | --- | --- | --- | --- |
| **B1** | `[local]\AI-OS-SHELL` has no `.git`; the live Worker version `cfbfd89c` and the local DSH plugin `0.1.0` are the only baselines | ⛔ open | Every claim that the local tree matches what is deployed; all review/merge work; any rollback | Owner / baseline task — **must exclude `.secrets.env` and any credential file; commit an explicit file list, not `git add -A`** |
| **B2** | The live Access application/policy cannot be read with current credentials (applications API returned an empty list; T-707) | ⛔ open | Every new hostname, every Access destination, the identity question | Owner / Host route or a scoped token |
| **B3** | Board drift: the DSH `pm_*` board holds Phase 1 tasks; production `race-team-findings` D1 has **no Phase 1 tasks or payload** | ⛔ open | "Done" claims, `project_payload` for Phase 1, any runbook record of this work | Owner chooses the source of truth; do not create duplicates |
| **B4** | `repo-research-mcp` has **no server-side JSON Schema layer by design** ("why no schema") | ⛔ open | D2 itself. MCP cannot be the place structure is validated while it deliberately does not validate | `mcp-intake` — add strict input validation before the handler; keep claim-truth re-resolution and evidence semantics |
| **B5** | Wrangler unauthenticated; Docker CLI absent (dry-run fails on image build) | ⛔ open | Container build/dry-run, Worker deploy | Owner / Host route |
| **B6** | `repo-research-mcp` main is dirty (7 paths); remote D1 empty/unmigrated | ⛔ open | Structured-input deploy | `mcp-intake` + owner review |
| **B7** | Cloud Artifacts binding is cut from customer release manifests for `gatekeeper-context` | ⛔ open | Context Library via Artifacts for anything but an owner/internal deployment | Owner / release config decision |

---

## 5. Corrections already applied (2026-12-24)

1. **Doc A reconciliation header** added before §1: this document is the surface/desktop architecture; chat and container orchestration are governed by `AI-OS-PHASE1-SYSTEM-MAP.md` and this sheet.
2. **Doc A executive summary items 2 and 4** amended: `aios-api` is read/control, not chat authority; no second `/api/chat` tool loop.
3. **Doc A §4.3** annotated as corrected, including a tightened identity rule: a surface Worker verifies the Access JWT itself and forwards **verified** claims; `aios-api` re-checks authorization and never accepts an unverified email. A token signed by a surface Worker is not proof of a user.
4. **Doc A §3.6** clarified: the AI OS and Cloudflare OS remain separate products, but the chat/orchestration boundary is shared.
5. **Doc A §4.11** amended: `node_contract_json` references runbook steps and `project_payload`; it is not a second lap store.
6. **Phase 1 map** gains canonical pointers and the **G4/G5 split**: G4 is the Classifier's "Classify and package" gate, G5 is the Validator's independent review. The Validator does not close its own producer's gate. This was a naming collision in the map, not a runbook defect — recorded so no one re-opens it.
7. **`project_payload` phases are 0, 2, 3, 4, 5, 6, 7** — phase 1 is absent. No source found that explains it. **Open question for the owner; do not invent a phase 1 record.**

---

## 6. What each workstream may now assume

| Agent | Bound by | May build | Must not build |
| --- | --- | --- | --- |
| `chat-wiring` | D1, D5, O1 | Surface connections to the canonical Workshop chat; Access identity; Context/Workspace/Repo wiring | A second chat, a second intent router, an `aios-api` chat authority |
| `mcp-intake` | D2, **D4**, B4, B6 | Server-side validation for `repo-research-mcp`; local D1 migrate; contract proof | A schema layer that certifies claim truth; edits to dirty main without review |
| `runbook-relay` | D2, runbook G4/G5 split | Read path from `runbook_steps`/`project_payload` into the Watchdog Relay | A `laps` table; a second runbook store; edits to the dirty feature branch |
| `output-publish` | D2 | DB post + commit as the Publisher step, keyed to runbook acceptance | A second gate; a new findings table |
| `deploy-route` | B2, B5, B7 | Exact commands, required owner/Host approvals, blocker list | Deploy; credential writes |
| `container-engine` | D3, O5 | MCP front door for the container; mock-upstream tests; wrapper checks | Multi-tenant claims; live deploy; secrets in files/logs |
| `review-merge` | B1 | Review branches off main for the three Phase 1 repos | Merges to main; pushes; a baseline for `AI-OS-SHELL` (blocked by B1 until the secret-exclusion rule is agreed) |

---

## 7. Owner sign-off needed

1. **O1** surface topology — path-routed first, or per-surface now.
2. **O2** app registry authority — AI OS registry first, Cloudflare OS gadgets, or both.
3. **O3** retrieval index — fund it before G1-K, or move G1-K and ship explicit document open.
4. **O4** Watchdog authority — which actions the home chat may propose, and who executes.
5. **O5** Pingora adoption — go/no-go after the three-configuration benchmark.
6. **B2** Access policy read and **B3** board source of truth — both need the owner/Host route, and both block any "final architecture" claim.

Until items 1–6 are settled, the architecture is **converging, not converged**. That is a defensible state; calling it final is not.
