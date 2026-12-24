# AI OS Phase 1 — System Map

> **Publication note (docs-only branch):** tenant identifiers — account IDs, database UUIDs, hostnames, email addresses and local paths — are redacted in this copy. Internal service names are retained. The authoritative copy lives in the private workspace.

**Status:** living document, started 2026-12-24 (Round 5)
**Owner:** Jason (final authority)
**Purpose:** one shared, evidence-backed map of how Phase 1 is being built so every agent and human works from the same architecture instead of assuming it.
**Canonical:** this document is the authority for **chat and container orchestration**. The surface/desktop architecture is `AI-OS-DESKTOP-HOME-ARCHITECTURE.md`; settled decisions, open decisions and blocking gates are in `AI-OS-PHASE1-DECISIONS.md`. Where the desktop document describes a chat tool loop or an intent router, this document governs.

**Owner's Phase 1 objective**
> Execute Phase 1 on main, in this order, using existing building blocks:
> (1) fix and connect the Cloudflare OS Workshop chat to MCP, Cloud Artifact/Storage, Workspace, and Repo;
> (2) make structured input come through MCP with a validated contract;
> (3) build the container in the Parallel-Universe-Pingora repo that uses OpenAI Responses API as the core language and Pingora request management, with capability-gated tools, sequential gated steps, and workers for Classifiers, Researchers, Validators, Coding Agents, Testers, and Publishers;
> (4) produce structured output via Database Post and Commit.
>
> Owner's Layer corrections:
> - **MCP is the communication boundary** with the container and its elements — structured data in and out, and the place where structure/gates are validated.
> - **Lap 0 is the container saying it has the resources it needs or it does not.** It is already built into the system.
> - **Laps are programmed in the runbooks**, and `project_payload` is the structured Lap 0 record.
> - **Lap data should appear in the MCP Watchdog Relay.**
> - Reuse the existing pieces; do not manufacture a duplicate lap store, gate engine, worker set, or knowledge graph.
> - Live Cloudflare changes go through the owner/Host path; secrets never enter files, prompts, logs or chat.

**Legend:** ✅ verified/existing; 🟡 built or changed locally, not deployed/verified end-to-end; ⛔ blocked; ❌ missing/not wired.

---

## 1. How it fits together

### 1.1 Target Phase 1 flow (Mermaid)

```mermaid
flowchart LR
  Owner[Owner / chat] --> UI[Cloudflare OS Workshop chat<br/>experimental frontend]
  UI -->|connections| MCPG[gatekeeper-mcp / mcp-portal<br/>MCP client boundary]
  MCPG --> MCP[repo-research-mcp<br/>structured MCP input tools]
  UI -->|connections| CTX[Context Library gatekeeper<br/>Cloud Artifacts binding]
  CTX --> ART[(Cloud Artifacts / Git collections)]
  UI -->|attachments| WS[(Workspace uploads / storage)]
  UI -->|connections| REPO[GitHub / GitLab gatekeepers]
  REPO --> GIT[(Repositories)]

  MCP --> LAP0[project_payload<br/>phase 0 = resources<br/>Lap 0 record]
  MCP --> RB[runbooks / runbook_steps<br/>ordered, gated steps]
  RB --> WORKERS[Worker roles / agents]
  LAP0 --> WORKERS

  WORKERS -->|gated, structured MCP calls| NET[Pingora container<br/>OpenAI Responses request manager]
  NET --> OAI[OpenAI Responses API]
  WORKERS --> OUT[Structured output]
  OUT --> DB[(DB post: findings / BI / repo DB)]
  OUT --> COMMIT[(Commit: Git / Cloud Artifacts)]

  RB -. read .-> RELAY[MCP Watchdog Relay<br/>currently messaging-only; lap read path is a gap]
  LAP0 -. read .-> RELAY
```

### 1.2 Current-state ASCII map

```text
                         OWNER / CHAT
                              |
                              v
                 Cloudflare OS Workshop chat (experimental)
        +---------------------+----------------------+------------------+
        |                     |                      |                  |
        v                     v                      v                  v
   gatekeeper-mcp     Context Library gatekeeper   Workspace       Git gatekeepers
   (MCP client)       (optional ARTIFACTS binding) (uploads)      (GitHub/GitLab)
        |                     |                      |                  |
        v                     v                      v                  v
  repo-research-mcp     Cloud Artifacts /        workspace         repositories
  (structured input)    Git-backed collections     storage
        |
        +--> project_payload phase 0 (Lap 0 resources)
        +--> runbooks / runbook_steps (ordered, gated laps)
                    |
                    v
          worker roles / agents  <--- existing runbook steps,
                    |                  not a second gate engine
                    | gated structured calls (MCP)
                    v
     Pingora Responses gateway container  (network plane)
     - /v1/responses, /v1/files, /v1/vector_stores, /health
     - server-side OPENAI_API_KEY, caller-auth stripped
                    |
                    v
             OpenAI Responses API

  Structured output: DB post (findings D1 / BI D1 / repo DB) + Commit (Git / Cloud Artifacts)

  MCP Watchdog Relay (messaging tools only today)
  - should read/show runbook lap steps + project_payload
  - no laps table exists; relay has no lap reader yet
```

### 1.3 Planes and ownership

| Plane | Owns | Where |
| --- | --- | --- |
| **Control / UX** | Chat, connections, gatekeepers, MCP clients, runbook execution, gates, approval | `cloudflare-os` (Workshop chat, gatekeepers), `race-team-findings` D1 / MCP board, DSH/Host runbooks |
| **Structured input** | Tool schemas and MCP input/output contract, structured step opening, receipts | `repo-research-mcp` (Cloudflare Intelligence Research runbook MCP) |
| **Lap / governance** | Lap 0 resource record, ordered runbook steps, gate criteria, receipts, Watchdog relay | `project_payload`, `runbooks`, `runbook_steps`, `receipt_reference`, `watchdog_relay_*` in `race-team-findings` D1 |
| **Network / container** | OpenAI Responses request management, credential boundary, streaming, container lifecycle | `Parallel-Universe-Pingora/pingora-aios-gateway` + `cloudflare/` wrapper |
| **Knowledge** | Canonical knowledge graph/domain evidence | **BI Platform Economics D1 `platform-economics-bi`** (existing — do not build a second graph) |
| **Execution** | Workers/roles running the gated steps | Existing runbooks + agents; worker-role mapping in §4; not yet connected to the container |

---

## 2. What exists now

### 2.1 Cloudflare OS Workshop chat — `cloudflare-os` (`main`, 8 modified files, uncommitted)

| Piece | State | Evidence / path |
| --- | --- | --- |
| Admin connection carry-over consent in experimental chat | 🟡 built + unit tested; not deployed | `packages/workshop-frontend-experimental/src/chat/startConversation.ts`, `NewChatPane.tsx`, route, tests; 16 tests passed; production build passed |
| Chat browser test | ⛔ not run | Playwright Chromium missing on host |
| Generic addable gatekeepers (MCP, Context, GitHub/GitLab) | ✅ existing code; chat path not live-verified against the three services | `packages/workshop-frontend-experimental/src/connections/`, `gatekeeper-mcp*` |
| Cloud Artifacts for Context Library | 🟡 binding enabled in source; not deployed; customer release cuts it | `packages/gatekeeper-context/cloudflare.config.ts`, generated `wrangler.jsonc`, `scripts/worker-config.ts`, `scripts/generate-worker-configs.ts`; `configs:check`, `types:scripts`, context `tsc --noEmit`, manifest tests 15 pass |
| Workspace attachments/storage | ✅ existing; chat-side use not re-verified end-to-end | Workshop workspace/upload code |
| Repo connections | ✅ existing GitHub/GitLab gatekeepers; not live-verified from experimental chat | gatekeeper-github / gatekeeper-gitlab |

### 2.2 Structured input — `repo-research-mcp` (`main`, dirty working tree, remote D1 empty)

| Piece | State | Evidence / path |
| --- | --- | --- |
| MCP structured tools | 🟡 existing; local end-to-end contract test not yet recorded | `src/tools.ts`: `step_open`, `step_get`, `step_list`, `node_*`, `evidence_*`, `known_fact_resolve`, `measurement_record`, `output_submit` |
| Contract shape | 🟡 declared inputSchema; no server-side JSON Schema layer by design (“why no schema”; claim truth is re-resolved) | `README.md`, `RUNBOOK.md`, `src/tools.ts` |
| Local D1 migrations | ❌ local/remote migration not yet verified this phase | `migrations/0001…`, `0002_receipts_and_stop_conditions.sql` |
| Deployed Worker | ⛔ not deployed; Wrangler unauthenticated; dirty main must be reviewed first | `wrangler.jsonc`, Cloudflare account DB `repo-research` empty |
| Container block | Not used; container belongs in Pingora repo per owner | `wrangler.jsonc` comment + `container/` old skeleton |

### 2.3 Lap 0, runbooks, Watchdog Relay (production `race-team-findings` D1, [owner] account `[findings-d1-uuid]`)

**There is no `laps` table in the accessible D1 databases.** The existing pieces are:

- **Lap 0 resource record:** `project_payload` — tool description: “Project Payload (the structured Lap 0 record)”. `payload_json` phases are `0,2,3,4,5,6,7`; **phase 0 = `{ "resources": [...] }`**. Current rows: T-803 `ply_c23e0aca…`, T-805 `ply_683ea0bf…` (both posted/healthy). No `laps` key.
- **Lap programming:** `runbooks` + `runbook_steps` + `runbook_gates` + `runbook_endpoints`. Steps are ordered (`ordinal`), name a `plugin`, `action`, `gate_key`, and endpoint. Examples:
  - `rb/communication-modes` → `lap0` “Pit Stop resource gate”, plugin `race-team`, action “verify resources and owner approval”, gate `G1`
  - `rb/design-review` → `S0` “Lap 0 handoff review”, gate `G0`
  - `rb/governance-stabilization` → `G0` “Bind assignment and Lap 0”
  - `rb/memory-repair` → `G0` “Confirm assignment and Lap 0”
- **Receipts:** `receipt_reference` stores envelope/step/request/execution/digest/disposition/result. The screenshot’s `g212-rb-01-program-lap0` … `g212-rb-07-deployment-acceptance` are receipt rows; no active `runbooks` row named `g212` currently exists.
- **MCP Watchdog Relay:** `AI-OS-Harness/packages/watchdog-relay` (on feature branch `feat/watchdog-relay-6ebd-email-db-20261224`, not main — **do not edit there**) exposes `watchdog_relay_identity`, `directory`, `send`, `inbox` messaging tools only. D1 tables `watchdog_relay_*` are messaging. There is **no lap/project_payload/runbook reader**, so lap data does not appear in the relay yet. Required: read/visibility path over existing runbook/project_payload records — not a new lap table.

### 2.4 Network-plane container — `Parallel-Universe-Pingora` (`main`, uncommitted workspace changes)

| Piece | State | Evidence / path |
| --- | --- | --- |
| Pingora gateway crate | 🟡 built + tests passing; not deployed | `pingora-aios-gateway/` (new workspace member in `Cargo.toml`): Pingora proxy for `/v1/responses`, `/v1/files`, `/v1/vector_stores`, `/health`; injects server `OPENAI_API_KEY`; strips client auth/cookies; Host/SNI; logs method/path/status only |
| Gateway tests | ✅ 3 passed no-TLS, 3 passed with `tls` feature | `cargo test -p pingora-aios-gateway --no-default-features`; `--features tls` |
| Image build | 🟡 Dockerfile present (`rustls` TLS), not built locally | `pingora-aios-gateway/Dockerfile` |
| Cloudflare Container wrapper | 🟡 Wrangler config/types + JS syntax verified; not deployed | `pingora-aios-gateway/cloudflare/`: `wrangler.jsonc` (Durable Object Container API, `durable_object` policy, image gateway), `src/index.js` (single GatewayContainer DO, token/key guards, start/readiness/10m inactivity, 8080 forwarding), package pinned Wrangler 4.167.0 |
| Wrangler dry-run | ⛔ blocked | Docker CLI absent: “Docker CLI is needed to build the configured image … even in dry-run mode”; Wrangler unauthenticated |
| Live OpenAI Responses call | ❌ not made | No key used; no container started |
| MCP front door / audit of container elements | ❌ not implemented | Raw `/v1/responses` is internal network plane, **not** the product I/O contract; owner says MCP is the contract |

### 2.5 Workers / gated steps — reusing existing runbooks (not a Rust reimplementation)

The owner’s worker roles map to existing runbook steps and tools. Do not write a second gate engine in the Pingora crate.

| Owner worker | Existing runbook / step | Tool/plugin evidence | Status |
| --- | --- | --- | --- |
| **Classifier** | `rb/research-lap` G4 “Classify and package” | plugin `list_domains, classify_finding, bash`; gate G4; output `{classification, structure}` | existing runbook; not connected to this container |
| **Researcher** | `rb/research-lap` G1–G3 (scope, capture, extract/verify) | `web_search`, `web_fetch`, `read`, `grep`, `write`, `bash`; gates G1–G3 | existing |
| **Validator** | `rb/research-lap` **G5 independent review** — G4 is the Classifier's "Classify and package" gate and must not be closed by the producer of the thing it validates; G0/G3 are inputs to the review | `planning_artifact_submit`, `planning_assignment_complete`; gate **G5** | existing; **G4/G5 split confirmed 2026-12-24** (was a naming collision in this map, not a runbook defect) |
| **Coding Agent** | `rb/delivery-lap` G1 “Build and unit proof” | `bash`, `write`, `edit`; gate G1 | existing |
| **Tester** | `rb/delivery-lap` G1 test proof + G2 “Fresh-process smoke” | bash/probes; gate G2 | existing |
| **Publisher** | `rb/delivery-lap` G4 “Lead release gate” / G5 owner acceptance; role `rt/publishing` exists in findings roles | release/acceptance gates | existing pattern; DB post + commit still ❌ unbuilt |

### 2.6 Structured output (DB post + commit)

| Piece | State | Evidence / path |
| --- | --- | --- |
| DB post into findings/D1 | ❌ no Phase 1 publisher wired | Existing board MCP tools (`payload_post`, `planning_artifact_submit`, findings/BI); unused for container output this phase |
| BI knowledge plane | ✅ existing — do not duplicate | `platform-economics-bi` D1 ([owner] account); BI MCP tools |
| Commit (Git / Cloud Artifacts) | ❌ not wired to a Publisher step | Existing GitHub/GitLab gatekeepers; Cloud Artifacts available for Context Library |
| Evidence/gates/receipts | 🟡 existing approval receipts/runbook gates; not attached to worker outputs yet | `receipt_reference`, `runbook_gates`, planning artifacts |

---

## 3. Known gaps, blockers and drift (must be reported, not hidden)

1. **Board drift (critical):** the DSH `pm_*` board and production `race-team-findings` D1 are not the same records.
   - DSH board: `P-22` AI OS Desktop & Multi-Repo; our Phase 1 tasks are G-162 Step 1–4 (T-723/T-724/T-725 …) and are what the current session updates.
   - Production D1: G-162 = “DeepSeek Harness Statistics view restored”; T-723/724/725 (G-185) and T-726 (G-186) are unrelated older tasks. `project_payload` only has T-803/T-805. **The production board has no Phase 1 tasks/payload yet.**
   - Do not silently create duplicate goals/tasks in production without owner’s choice of source of truth; do not report “done” from the local board as production.
2. **MCP Watchdog Relay:** no lap/runbook/project_payload reader. Owner says laps should appear there. `watchdog-relay` is on a dirty feature branch; work must happen on main/owner path.
3. **Deployment auth & Docker:** Wrangler unauthenticated; Docker CLI unavailable, so container image build/dry-run and Worker deploy are blocked. Owner/Host route is required.
4. **repo-research MCP:** dirty main (7 paths), remote D1 empty/unmigrated, Worker undeployed; must be reviewed before deploy.
5. **Chat integration:** no live verification that experimental Chat can add/use MCP, Context/Artifacts, Repo and Workspace end-to-end; browser test blocked by missing Playwright Chromium.
6. **Cloud Artifacts:** binding enabled in source for `gatekeeper-context`, but release manifest deliberately cuts it from customer manifests; only an owner/internal deployment with Artifacts access gets it. Not deployed.
7. **Container ↔ MCP:** the container currently only exposes OpenAI HTTP paths; the MCP structured input/output boundary and how runbook steps invoke the container are not built.
8. **Workers ↔ container ↔ output:** runbooks exist; they are not connected to the container, DB post, or commit.
9. **Architecture rule:** raw `/v1/responses` is the internal network plane. Do not turn it into the product contract; use MCP tools/schemas and runbook steps. Do not add a `laps` table, a second validator, or a second gate engine.

---

## 4. Workstreams (owner asked for specific subagents to tidy components)

| Agent | Shared task | Component | Scope / write boundary | Acceptance |
| --- | --- | --- | --- | --- |
| `chat-wiring` | task-1 | Chat ↔ MCP / Context-Artifacts / Workspace / Repo | `cloudflare-os/packages/workshop-frontend-experimental`; Context gatekeeper UI under `packages/gatekeeper-context/app`; optionally `workshop-backend` if required; report under `AI-OS-CLOUDFLARE/verification/`; no root config edits (root owns artifacts config); no deploy | Concrete gap fixed or evidence no code gap; tests/build; report |
| `mcp-intake` | task-2 | Structured MCP input contract (repo-research) + local MCP proof | Read-only repo-research; local D1 migrate/run; scripts/reports only under `AI-OS-CLOUDFLARE/verification/`; no deploy; no dirty-main edits | MCP `step_open`/structured call exercised; blockers listed; report |
| `runbook-relay` | task-3 | Lap 0 / runbook steps / project_payload → MCP Watchdog Relay | Read-only AI-OS-Harness + D1; notes/patch proposal under `AI-OS-CLOUDFLARE/verification/`; no edits to dirty feature branch; no live DB writes | Exact lap mapping and relay visibility change proposal |
| `output-publish` | task-4 | Structured output: DB post + commit (Publisher) | Read-only sources; scripts/notes under `AI-OS-CLOUDFLARE/verification/`; no live writes until owner route | Existing DB/commit APIs mapped; testable publisher path or exact blockers |
| `deploy-route` | task-5 | Deploy/connect route for Cloudflare OS, repo-research, container | Read-only repos + Host/Wrangler/Cloudflare MCP inspection; notes under `AI-OS-CLOUDFLARE/verification/`; no credential writes; no deploy | Exact commands, required owner/Host approvals, Docker/auth blockers |
| `container-engine` | task-6 | Pingora gateway + Cloudflare Container wrapper + MCP front door | `Parallel-Universe-Pingora/pingora-aios-gateway/**`; report under `AI-OS-CLOUDFLARE/verification/container-engine/`; no deploy; no secrets | Local mock-upstream request test; wrapper checks; structured MCP boundary reused/clear |
| `review-merge` | task-7 | Review off-main Phase 1 work onto branches off main | Separate worktrees under `AI-OS-CLOUDFLARE/review-worktrees/`; commits to review branches only; no live main working-tree edits, no push/deploy; report under `AI-OS-CLOUDFLARE/verification/review-merge/` | Review branches + commits + tests + findings; AI-OS-Harness inventory only |

**Owner directive (2026-12-24):** deploy an agent to review and merge the work not on main to a branch off main. `review-merge` is that lane; it must not merge to `main` or push without the owner path. Root (Lead) owns this map, the board/knowledge records, integration review and final handoff.

**Delegation status (2026-12-24):** all seven tasks are created on the shared team task board (`task-1` … `task-7`); agents were started from the Lead. Results go to `AI-OS-CLOUDFLARE/verification/<agent>/` and back to the Lead.

---

## 5. Working rules for every agent

1. **Read this file first.** Then read the relevant repo `AGENTS.md` and load required skills (e.g., `frontend-conventions` for Cloudflare OS frontend; `artifacts`, `wrangler`/`cf-cli`, `durable-objects` for container/Worker; `deepseek-pr-review` for review rules if applicable).
2. **Main only.** Do not edit dirty/diverged branches. Known dirty branches: `AI-OS-Harness` is on `feat/watchdog-relay-6ebd-email-db-20261224`; do not edit. `repo-research-mcp` has unreviewed main changes; treat read-only unless explicitly assigned.
3. **No duplicate legos.** Use the existing gatekeeper/MCP/Artifacts/Workspace/Repo, `project_payload`, `runbooks`/`runbook_steps`, BI D1, and `receipt_reference`. No second knowledge graph, lap table, gate engine or worker set.
4. **Secrets:** never in files, prompts, test output, logs or chat. Use the owner/Host credential seam; redact any accidental secret and report.
5. **Live changes:** owner/Host authorization only; no deployment or production DB writes from agents.
6. **Evidence:** cite paths, commands, outputs and limitations. Mark unverified vs verified. If you change state, update the map and report to the Lead.
7. **Scope discipline:** stay inside your write boundary; put proposals/patches in `AI-OS-CLOUDFLARE/verification/<agent>/` if the owning repo is outside your scope.

---

## 6. Change log

- **2026-12-24 (Round 5):** Created this map from live state. Added the control/network/knowledge plane split, Lap 0 = `project_payload` phase 0, laps = `runbook_steps`, Watchdog Relay gap, board drift, worker-to-runbook mapping, and subagent workstreams.
- **2026-12-24 (Round 5, later):** Owner directed deploying specific subagents to complete and test components and to review/merge off-main work onto branches off main. Added task IDs and the `review-merge` lane; started seven teammates: `chat-wiring`, `mcp-intake`, `runbook-relay`, `output-publish`, `deploy-route`, `container-engine`, `review-merge`.
- **2026-12-24 (Round 5, reconciliation):** Added the canonical pointer: this map governs chat and container orchestration; `AI-OS-DESKTOP-HOME-ARCHITECTURE.md` is the surface/desktop record; `AI-OS-PHASE1-DECISIONS.md` holds the decision sheet and gates. Corrected the Validator row — G4 is the Classifier's package gate, G5 is independent review (the Validator must not close its own producer's gate). Recorded the `project_payload` phase-1 absence as an open question, not a defect.
