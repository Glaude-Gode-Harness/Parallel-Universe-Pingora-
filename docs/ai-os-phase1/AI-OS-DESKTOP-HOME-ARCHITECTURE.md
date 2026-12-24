# AI OS Desktop home and per-surface Worker architecture

> **Publication note (docs-only branch):** tenant identifiers — account IDs, database UUIDs, hostnames, email addresses and local paths — are redacted in this copy. Internal service names are retained. The authoritative copy lives in the private workspace.

**Status:** research/design draft for owner review, 2026-12-24 (UTC).  
**Owner:** rt/owner@2026-12 (owner@[owner-domain]; owner-stated 2026-12-24). **Author:** rt/lead (this session).  
**Scope:** the AI OS web starting page (`https://aios.[owner-domain]/`), the AI OS PC entry (DSH), the core surfaces Projects, Apps, Planner and Browser, their Cloudflare Worker/asset storage and database connections, and the Watchdog/Gatekeeper boundary. No product implementation or deployment is claimed here. The code, live account and documentation were inspected read-only.

**Companion runbook draft:** `runbook-aios-desktop-and-app.md` in this workspace.  
**Shell UI Kit standard:** `AI-OS-SHELL-UI-KIT-STANDARD.md` (mandatory for every App); supplied kit preserved at `shell-ui-kit/source/ai-os-voice-interface.zip` and extracted at `shell-ui-kit/ai-os-voice-interface/`.  
**Structured-app / gated-execution standard:** `AI-OS-STRUCTURED-APP-AND-GATED-EXECUTION-STANDARD.md` (NULL app settings; structured data into gated nodes and structured data out; Gated Node Containers × Pingora proposal); source preserved at `gated-node-containers/source/Gated-Node-Containers-Pingora.txt`.  
**Chat/ingest standard:** `AI-OS-CHAT-INGEST-AND-KNOWLEDGE-ROUTING-STANDARD.md` (chat as orchestrator; attachments → classifier/index → scoped retrieval; Qwen primary MoE worker proposal; context/PM boundaries); source preserved at `chat-ingest/source/scaling_flash_models.txt`.  
**Board:** project P-22, goal G-161, tasks T-713, T-714, T-716 and T-719.

---

## Canonical reconciliation — 2026-12-24

This document is the **surface/desktop architecture**. It is not the authority for chat or for container orchestration. For those, the canonical plan is `AI-OS-PHASE1-SYSTEM-MAP.md` and `AI-OS-PHASE1-DECISIONS.md`.

- **Canonical chat (owner-confirmed):** the Cloudflare OS Workshop experimental chat. The `/api/chat` tool loop and `route_surface` described in this document are **not** a second chat authority. `aios-api` is a read/control API for surfaces — Access identity, Projects and Apps reads, Watchdog posture — and not the owner of chat or intent. Surface navigation is driven from the canonical chat through the existing Workshop chat and MCP; a `route_surface` tool survives only as a non-authoritative UI hint, if it survives at all.
- **Structured data and gates:** MCP plus the existing `runbooks` / `runbook_steps` / `runbook_gates` and `project_payload` are the structured-input and gate boundary. There is no second gate engine and no lap store. The NULL app settings contract references runbook steps by key (§4.11).
- **Open decisions:** surface topology, app-registry authority, the retrieval index, the Watchdog authority boundary and Pingora adoption are **not settled here**. They are recorded with status and blockers in `AI-OS-PHASE1-DECISIONS.md`. §7 below remains the long-form statement of the questions; the decisions sheet is the short-form authority on where each stands.
- **Surface split:** the recommendation below for one Worker per surface is retained as a **recommendation pending owner decision**, not as settled architecture. The Owner's stated direction (§2) is one Worker and a primary subdomain per surface; the decisions sheet records the sequencing tension and the recommendation to start path-routed.
- **Superseded statements:** where §4.3 (shared API Worker) and the executive summary's chat recommendations conflict with this note, **this note and the decisions sheet govern**. The rest of the body is retained unchanged as the evidence record and long-form design.

---

## 1. Executive summary

The AI OS web app is currently **one React/Vite app served by one Cloudflare Worker, `aios-desktop`**, behind Cloudflare Access. The same Worker is attached to `aios.[owner-domain]`, `os.[alt-domain]`, and `aios-desktop.[account].workers.dev` (Cloudflare API, 2026-12-24). The web and the DSH desktop plugin are built from the same source at `[local]\AI-OS-SHELL`. The AI OS's Projects data is live in the `race-team-findings` D1 database and reached through the `FINDINGS` service binding; the current Apps icon opens a **hardcoded Google Workspace launcher**, not a database of apps the user built.

The target the Owner described — a home gateway with a centered chat, intent routing to a surface that pairs chat with the best element, Projects/Apps/Planner/Browser core surfaces, a footer chat launcher, and a DB-driven Apps + Projects list — is **not built yet**. The current app proves most of the UI pieces (project board, Advisor chat, Planner, Browser, voice/footer), but it has one Worker, state-based overlays rather than surface URLs, no intent router, no app registry and no web-side Planner/Browser APIs.

**Recommendation:** keep the existing app as the product base, but split it deliberately:

1. Establish **source control and an installation package** first. `[local]\AI-OS-SHELL` has no `.git` directory today; the live Worker version and the locally installed DSH plugin are the only version records. The supplied Shell UI Kit must be vendored into that package; the current tree is missing the kit's spec, token engine, shell drawers/canvas, settings and developer components (see §3.9 and `AI-OS-SHELL-UI-KIT-STANDARD.md`).
2. Make one shared **`aios-api`** Worker the single **read/control** authority for Access identity, Projects and Apps reads, and the future Watchdog-facing APIs. **Chat is not owned by `aios-api`:** the canonical chat is the Cloudflare OS Workshop chat (see the reconciliation above and `AI-OS-PHASE1-SYSTEM-MAP.md`), and MCP plus the runbook gates are the structured-data and gate boundary. Each surface is a thin **Workers Static Assets** front end with its own primary hostname and a service binding to that API. Do not duplicate the API in every surface Worker.
3. Keep the four **core surfaces** (Projects, Apps, Planner, Browser) separate from **built apps/gadgets**. Core surfaces are the AI OS's own fixed pages. Built apps are records in an app registry; if the Owner wants true user-authored apps, the mature runtime already in this account is Cloudflare OS's Gadget kernel (`workshop-backend` + Dynamic Worker facets + Gatekeepers), not a second homemade gadget sandbox.
4. Deliver the first slice as **Home gateway → Projects**, then Planner, Browser, Apps and the PC entry. Use the **canonical Cloudflare OS Workshop chat** for chat; do not build a second `/api/chat` tool loop or a second intent router in the AI OS. A `route_surface` tool, if kept, is a non-authoritative navigation hint validated against a surface registry — the existing phrase triggers should become that tested registry, not a routing authority.
5. Treat the **Watchdog** as the functional supervision layer and **Gatekeepers** as the Cloudflare OS external-service plumbing layer. The AI OS currently reads Watchdog/approvals posture and shows a read-only panel; actual control still sits in the Watchdog Admin/supervisor surface. The new home must not become another gatekeeper or weaken that authority boundary.
6. **Adopt the supplied Shell UI Kit as the single mandatory UI standard for every surface/app.** The current source tree is missing the kit's spec/tokens/shell components/settings/developer surfaces; every App must be a manifest rendered through `ShellDrawersAndCanvas` and use the kit's footer, tokens/theme engine, settings, developer-spec and memory/watchdog surfaces. No bespoke menus/settings/overlays. See `AI-OS-SHELL-UI-KIT-STANDARD.md`.
7. **Make structure the default.** An app starts by filling a **NULL app settings contract** with structured data, not by open-ended coding; the execution pattern is structured input → gated node container → validated structured output. The existing Runbook Console (12 runbooks in the D1 read; 11 active, one retired), the `appbuilder` template catalog (41 templates), the `nodeGate`/`runbookGate` modules (claim/evidence/gate), and the UI kit manifest are the foundation. The progress envelope, dynamic resource allocator, Pingora gateway and gate-level network enforcement are **proposed**, not built; Pingora adoption requires the three-configuration benchmark. Cloudflare provides Workers/D1/R2/Durable Objects/Queues/Workflows/Containers/AI Gateway/Zero Trust, but the AI OS Worker currently binds only D1/FINDINGS/assets. See `AI-OS-STRUCTURED-APP-AND-GATED-EXECUTION-STANDARD.md`.
8. **Change the chat window from document container to orchestrator.** Attachments go to a structured ingest path (store → deterministic parse → Qwen classifier/slicer → the existing **BI Platform Economics D1** knowledge plane), not into the prompt; the chat keeps PM/goals/focus/delegation state and retrieves bounded evidence via tools. The knowledge plane exists (owner-confirmed: `platform-economics-bi` D1); the local Qwen classifier as primary MoE worker, the attachment-to-BI ingestion/retrieval bridge and the context-budget contract are **not yet built**. Current Cloudflare OS chat still inlines/compacts attachments, Cloudflare OS has no search index, and no Qwen worker was found. The 88% context figure and 2.73× Pingora figure are illustrative, not measured. See `AI-OS-CHAT-INGEST-AND-KNOWLEDGE-ROUTING-STANDARD.md`.

Additional decisions still required before building surfaces: (a) the hostname pattern (first-level `projects.[owner-domain]` etc. versus nested `projects.aios.[owner-domain]`, which needs a wildcard advanced certificate); (b) whether "Apps" means AI OS app records, Cloudflare OS gadgets, or both; (c) how to merge the kit's reference `App.tsx` with the current app's PM/DSH/browser features without losing either; (d) the exact NULL app settings schema, storage and relationship to the appbuilder catalog/UI manifest/node and runbook gates; (e) the gated-node runtime, progress/resource allocator and the Pingora benchmark/adoption decision; and (f) which Cloudflare primitives are bound to the AI OS vs Cloudflare OS vs a new Worker; (g) the chat/ingest design: Qwen runtime, MoE router, attachment→BI D1 ingestion mapping/retrieval/ACL, classifier schema/authority, context budget and evaluation. Kit adoption is not optional. **Where each of (a)–(g) now stands — decided, open, or blocked — is recorded in `AI-OS-PHASE1-DECISIONS.md`; that sheet governs, and this paragraph is the long-form question list.**

---

## 2. Owner vision (as stated)

- The web starting page becomes the **AI OS Desktop Experience gateway**: a chat screen in the middle, like the Cloudflare OS website, plus the home icons. The chat takes the user to a screen with chat plus whichever element best suits the request based on intent.
- This is similar to how Cloudflare handles **Gadgets**.
- The starting Core:

| Entry | Owner's stated destination | Experience |
|---|---|---|
| AI OS (Web) | `https://aios.[owner-domain]/` | Starting page: centered chat + icons; the gateway |
| AI OS (PC) | DSH Open; if not installed, links to a Desktop installation page | The DSH desktop entry |
| Projects | Chat + Project Manager → project detail at `https://aios-desktop.[account].workers.dev/` | Project roster/detail with chat |
| Apps | Chat + icons of Apps Built (former Projects/Gadgets) + app icon | Icon loads Cloudflare AIOS in a canvas area with a fixed footer |
| Planner | Chat + Planner | Planning surface |
| Browser | Chat + Web Browser | Browser surface |

- The footer keeps the standalone **Chat launcher**, which loads the desktop starting page and chat window.
- Each surface should be a Worker with a primary subdomain. Surfaces update from the database that changes Apps + Projects; build pages one by one.
- The system will have the **Watchdog** as a companion to the **Gatekeeper**: Gatekeeper systems handle basic plumbing; the Watchdog is the functional layer that involves or watches just about everything, can pause and steer agents, create a project, and covers agents, messaging, system administration, tokens and system identity.

---

## 3. Current-state evidence

### 3.1 Live account, Workers, domains and access

Inspected with the Cloudflare MCP/API for account `[cloudflare-account-id]` on 2026-12-24. No changes were made.

- **AI OS Web Worker:** `aios-desktop`, deployed version `cfbfd89c-bcd8-4246-a72e-f233ed7f7031`, created 2026-12-24T14:32:53Z.
  - Custom domains: **`aios.[owner-domain]`** (enabled) and **`os.[alt-domain]`** (enabled).
  - `workers.dev`: **`aios-desktop.[account].workers.dev`** (enabled).
  - Bindings: `ASSETS` (Workers Static Assets), D1 `BOARD_DB` → `race-team-findings` (`[findings-d1-uuid]`), service `FINDINGS` → `race-team-findings` (production).
  - Both the custom domain and the `workers.dev` URL redirect to `[team].cloudflareaccess.com` when fetched without an Access session. The web Worker treats the `Cf-Access-Authenticated-User-Email` header as identity.
- **Cloudflare OS Worker (separate product):** `cloudflare-os` on `os.[owner-domain]` (version `9c611787`), with `ASSETS`, service bindings to `cloudflare-os-context`, `cloudflare-os-custom-gatekeeper`, `cloudflare-os-gk-github`, `cloudflare-os-scheduler`, `cloudflare-os-websearch`, and `workshop-backend`.
- **Cloudflare OS kernel:** `workshop-backend` (version `39e9ab9d`) has Workers AI (`WORKERS_AI`), Browser Rendering (`BROWSER`), D1 `DISPOSITION_DB` → `gadgets-disposition-ledger`, KV `AVATARS`, KV `BLUEPRINTS`, R2 `BLUEPRINT_CONTENT`, Worker Loader (`LOADER`), and service bindings to the gatekeepers/error reporter.
- Other relevant Workers in the account include `aios-knowledge-mcp`, `aios-memory`, `race-team-findings`, `race-team-mcp-auth`, `owner-web` (marketing site), and the gatekeepers above. There is no `aios-home`, `aios-projects`, `aios-apps`, `aios-planner`, or `aios-browser` Worker today.
- **No separate project-detail Worker exists.** `aios.[owner-domain]` and `aios-desktop.[account].workers.dev` currently point to the same `aios-desktop` Worker and the same SPA. The Owner's "PROJECT DETAIL" URL is the raw `workers.dev` entry of that same Worker, not a different deployment.

**Access and identity:** the live Worker requires Access; the source's `ADMIN_EMAILS` is `owner@[account-login-domain],owner@[owner-domain],owner@[alias-domain]` (`web/wrangler.jsonc`). **Owner-stated primary AI OS identity (2026-12-24): `owner@[owner-domain]`.** Treat that as the primary owner/Access identity. The Cloudflare API user returned by `whoami` is `owner@[account-login-domain]`; that is the Cloudflare account login, separate from the AI OS owner identity. The Access application is named "AI OS Desktop (aios-desktop)" in the source guide; T-709 records the AI OS Access policy updated to all three emails. The exact live Access application/policy could not be read with the credentials available to this session: an Access applications API list returned an empty list (T-707 records the same Access/routes read restrictions), so this remains a verification gap. The owner/Watchdog route is needed to confirm the Access policy includes `owner@[owner-domain]` before adding surface hostnames.

### 3.2 Source, build and deployment

- `[local]\AI-OS-SHELL` is the AI OS Desktop / Shell Studio source. **It has no `.git` directory.** The only version identity for the web deployment is the Cloudflare Worker version above; the DSH plugin package is `@local/dsh-aios-shell-studio@0.1.0`. This is a management risk: the live Worker and the locally installed plugin cannot be tied to a repository commit today.
- The same source ships two ways (`AI-OS-SHELL/AGENTS.md`):
  - **DSH plugin:** `server/host.ts` mounts the Host API under `/aios-shell/api`; `src/plugin/entry.tsx` registers the panel; built artifacts are `host.js` and `client.js` (generated; not hand-edited).
  - **Standalone web:** `web/worker.js` (Cloudflare Worker) serves `dist/` through the `ASSETS` binding plus `/api/*`; `web/wrangler.jsonc` declares `aios-desktop`, the D1 `BOARD_DB` binding, the `FINDINGS` service binding, `ASSETS` from `../dist`, `run_worker_first: ["/api/*"]`, `not_found_handling: "single-page-application"`, and `ACCESS_TEAM_DOMAIN`/`ADMIN_EMAILS`.
- Build/verification commands in `AGENTS.md`: `npm run lint`, `npm test`, `npm run test:pm-roster`, `npm run build`, `npx vite build`, `node --check web/worker.js`; web deploy from `web/` with `wrangler deploy` using the owner's Cloudflare credential reference. The current source guide's live verification uses a temporary service-binding probe because the Worker is Access-protected.
- The DSH plugin can be installed from a local folder with `plugin_manager action=install_bundle target=[local]\AI-OS-SHELL`, then the Web GUI is reloaded and "AI OS Desktop" is opened in the left sidebar (`docs/DETAIL.md`).

### 3.3 Current UI and surface behavior

The supplied screenshots match the current AI OS Desktop app. The code confirms the structure:

- `AppMode` is a state union, not URL routes: `voice | chat | visual | menu | apps | marketplace | developer_lab | project_manager | voice_settings | disc_settings | intent_settings | workspace_detail` (`src/App.tsx:79`).
- The default mode is **`voice`** (`App.tsx:970`). In `voice` mode the left rail shows only three icons — **Projects** (`project_manager`), **Developer** (`developer_lab`) and **Apps** (`apps`) — and the central area is the voice/motion home with the footer Chat, Hold-to-Speak and Menu controls (`App.tsx:1600-1705`; screenshots 1, 5). The current "home" does not contain the centered chat the Owner wants.
- **Projects:** `ProjectManagerOverlay` is the project roster (live PM data, Add Project/Archive); selecting a project opens `DeveloperLabOverlay` on that project. The Project Board workspace is `ProjectManagementView`, which includes the `WorkspaceChat` Advisor and a read-only Watchdog/approvals panel. Project detail is currently an in-app mode, not a URL-addressable Worker subdomain.
- **Planner and Browser:** `DeveloperLabOverlay` carries tabs **Projects / Planner + Canvas / Developer + Browser**. `DeveloperLabPlannerView` and `DeveloperLabBrowserView` call `/api/devlab/planner`, `/api/devlab/developer`, `/api/devlab/model` and `/api/devlab/capture` (`src/lib/devLabApi.ts`, `src/lib/harnessModel.ts`). On DSH Desktop the browser can use a leased native Chromium `<webview>`; on the standalone web build it falls back to an iframe and sites that forbid framing still refuse (`docs/DETAIL.md:61-71, 96`; screenshot 5 shows an external URL in the browser pane). This is the main web/PC parity gap.
- **Apps:** `WorkspaceAppsOverlay` is a hardcoded array of Google Workspace links — Gmail, Drive, Docs, Sheets, Slides, Calendar, Meet — with inline SVG icons (`src/App.tsx:97-...`); it is **not** fetched from D1 and is **not** a list of apps the user built. The current Google connect URL points at the Cloudflare OS custom gatekeeper (`https://cloudflare-os-custom-gatekeeper.[account].workers.dev/google/connect`, `App.tsx:95`), so there is already a Cloudflare OS/Gatekeeper touchpoint for external apps, but not a DB-driven built-app registry.
- **Intent routing:** there is no general intent router. The current voice agent uses exact phrase checks: if assistant text includes words like "display the voice options", "display the disc profile settings", "display the system configuration" or "display google workspace", it sets an overlay mode after a timeout (`src/AGENTS.md:26-27`; `App.tsx` around lines 1190-1199). That is the current seed of the behavior the Owner wants to generalize.
- **Watchdog:** the PM header shows `Watchdog {label}` and `Memory {label}` (`App.tsx:1607-1614`); `ProjectManagementView` renders a read-only "Watchdog & approvals" panel whose subtitle says approval decisions and policy changes happen in Supervisor controls (Watchdog Admin) (`src/components/pm/OpsPanels.tsx`). The current Chrome/UI does not expose pause/steer/create-project controls; the owner's fuller Watchdog vision is not yet in the AI OS Web surface.

### 3.4 API routes on the two runtimes

The same React app has two API implementations. They are not at parity:

| Route family | Standalone Web `web/worker.js` | DSH Host `server/apiApp.ts` under `/aios-shell/api` |
|---|---|---|
| Identity/health | `/api/me`, `/api/health` | Host identity/health per the DSH runtime |
| Project Board / PM | `/api/pm/*`, `/api/board/*` via the `FINDINGS` service binding | `/api/pm/*` allowlisted proxy |
| Chat | `POST /api/chat` — DeepSeek `deepseek-flash` with read-only board tools (list_projects, get_project_dashboard, list_goals, list_tasks) and Alpha Vantage tools; max 4 tool rounds | `/api/chat` — Gemini first, Harness model fallback, board tools |
| TTS/ASR | `/api/tts`, `/api/asr` | `/api/tts` (Gemini or DeepSeek TTS); ASR per host routes |
| Planner/Browser | **No `/api/devlab/*` routes**; unknown `/api/*` returns 404 | `/api/devlab/planner`, `/api/devlab/developer`, `/api/devlab/model`, `/api/devlab/capture` |
| Governance | **No `/api/governance/*`** routes in the web worker | `/api/governance/*` through the Host |
| Onboarding | `/api/onboarding` | Per source guide |

The source `web/AGENTS.md` documents this route set; the React client calls `/api/devlab/*` and `/api/governance/*` through `apiPath()`, so the web build's Planner/Browser and governance calls are not served by the current web Worker. The screenshots show those views; the source evidence says the PC/DSH plugin is the runtime that serves them. This must be closed before Planner and Browser can be web surfaces.

### 3.5 Current data sources

- **Projects / governance:** the AI OS Web Worker binds `BOARD_DB` to the `race-team-findings` D1 and has the `FINDINGS` service binding. The Worker's PM route uses the service binding first (same-account `workers.dev` fetch returns error 1042; URL fetch is only a fallback; `web/AGENTS.md`). `race-team-findings` D1 contains the live PM/governance tables, including `project`, `goal`, `task`, `project_focus`, `agents`, `agent_runs`, `agent_session`, `approval_*`, `usage_event`, `memory_settings`, `watchdog_relay_*`, and the app-builder catalog tables (`appbuilder_catalog_meta`, `appbuilder_templates`, etc.). It has **no user-built apps table**.
- **Structured-app foundation (new evidence, 2026-12-24):** the same D1 has 12 `runbooks` (11 active, one retired) with `runbook_steps`/`runbook_gates`/`runbook_endpoints`/`runbook_parameters`; the appbuilder catalog has 41 templates, 3 workflows, 11 instructions and 2 documents (the template research catalog, not a per-instance app store); `[local]\AI-OS-SHELL\shared\runbookGate.ts` implements the Runbook Console 3D gate system (claim/evidence/gate, DAG, budgets, tool allowlist, stale/clawback); `shared\nodeGate.ts` + `shared\node.schema.json` implement the structured node (free text is never a node; strict keys; gated skills/velocity); both have demos/tests. **But** the import grep found those gate modules used only by scripts/tests, not by `server/` or `web/`, and no per-instance `NULL app settings` contract/table was found. The appbuilder catalog is a research/template source, not the filled app instance.
- **Apps:** no `apps` table was found in the relevant D1s. `glaude-gode-v2-control` has `projects`, `goals`, `tasks`, `agents`, `agent_seats`, etc., but is not bound to the AI OS Web Worker. The `gadgets-disposition-ledger` D1 has no app/gadget table; Cloudflare OS gadgets are not D1 rows — they are Durable Object state (the Cloudflare OS README says every workspace is a Durable Object and every gadget runs in a Dynamic Worker facet). The current Apps UI is hardcoded, not DB-driven.
- **Tokens/usage:** `usage_event` is in `race-team-findings`; the PM dashboard/Token Usage overlay reads it. The AI OS home shows a Race Team focus/delivery/watchdog/memory header from PM data; the Owner's broader "Watchdog tokens" mission would need a defined Watchdog API.
- **BI Platform Economics knowledge plane (owner-confirmed):** `platform-economics-bi` D1 (UUID `[bi-d1-uuid]`), read via the board MCP `bi_*` tools. The 2026-12-24 read: 1,133 nodes, 1,835 edges, 177 claims/evidence, 10 source documents, 177 source passages, 2 ingestion runs, 20 rules, 4 verticals, 41 appbuilder template links, 543 template KG attachments; tables include nodes/edges/claims/evidence/source_documents/source_passages/ingestion_runs. This is the knowledge plane, not a page store, app registry or permission source; a graph relationship never grants retrieval permission. The rules are draft and, as of 2026-12-24, BI search had no rows for Pingora, Gated Node Containers, attachment or context; a Qwen tool-productivity claim (`claim:S7-C03`/`bi-rule-18`) exists. No embedding/vector table was observed. The missing piece is the **chat-attachment ingest/classification/retrieval bridge**, not a new knowledge graph (see §3.11 and `AI-OS-CHAT-INGEST-AND-KNOWLEDGE-ROUTING-STANDARD.md`).

### 3.6 Cloudflare OS, Gadgets and Gatekeepers (the pattern to compare)

The live Cloudflare OS in this account is the `cloudflare-os` router plus `workshop-backend` and gatekeeper Workers. Its open-source README describes:

- **Gadgets:** private instances of app software; an app is AI-generated and can be modified by the user; every gadget runs in a Dynamic Worker facet, is backed by a Durable Object, and communicates with its client via Cap'n Web RPC (`cloudflare-os/README.md:52-62, 136-162`).
- **Gatekeepers:** per-external-service Workers that wrap external APIs, handle OAuth, narrowly scope access, log actions, provide human-in-the-loop approvals, and can simulate outcomes while queueing approvals. The current Workers include context, custom, GitHub, scheduler, websearch (`README.md:64-79`; live Worker list).
- **Kernel / office suite:** workspace DOs, gadgets, blueprints; the Workshop UI is a single client-side SPA talking to the backend over WebSocket RPC (`README.md:81-116`; `cloudflare-os/AGENTS.md`).
- The AI OS is **not** the Cloudflare OS. *(2026-12-24: the two remain separate products, but the **chat/orchestration boundary is shared** — the canonical chat is the Cloudflare OS Workshop chat; see the reconciliation at the top.)* The AI OS has its own `aios-desktop` Worker, D1/PM data and DSH runtime. Its only visible cross-link to Cloudflare OS today is the Google connect URL to `cloudflare-os-custom-gatekeeper` (`App.tsx:95`). A true Gadget app runtime would be an integration with `workshop-backend`/gatekeepers, not a reimplementation; the current AI OS has no service binding to that kernel.

### 3.7 Versioning and management gaps found

1. **No git/version control** for `[local]\AI-OS-SHELL`; the live Worker version and local DSH bundle are not traceable to a commit.
2. **Single Worker/single domain** for all surfaces; `aios.[owner-domain]` and `aios-desktop.[account].workers.dev` are the same app.
3. **Web API parity gap** for `/api/devlab/*` and `/api/governance/*`.
4. **No app registry**; Apps is hardcoded Google Workspace.
5. **No intent router / surface URLs**; mode state and phrase triggers only.
6. **No PC installation page / protocol fallback**; `dsh://open` opens/focuses DSH but there is no hosted installation package or deep link to the AI OS panel.
7. **Access management permission gap:** the available credentials cannot read all Zone Workers routes or Access; T-707 records the 403s. Custom domain/Access creation for new surfaces needs the owner/Watchdog route or a scoped token.
8. **Browser web limitation:** iframe cannot bypass X-Frame-Options; native webview is DSH-Desktop-only; Browser Rendering is present on `workshop-backend`, not on `aios-desktop`.
9. **Access policy drift risk:** owner states primary identity `owner@[owner-domain]`; the source guide says the Access policy allows `owner@[account-login-domain]`; `ADMIN_EMAILS` lists all three; T-709 records an update to three; an Access applications API read returned an empty list. Verify the live policy (especially `owner@[owner-domain]`) before scaling hostnames.

---

### 3.8 Capability map (current → target)

| Capability | Current evidence | Target / decision |
|---|---|---|
| Home gateway | Default `voice` mode; side icons Projects/Developer/Apps; empty/voice center; phrase-based overlay triggers; no intent router | Centered chat + core icons + dynamic project/app summary; structured route registry; preserve PTT if wanted; footer chat launcher. |
| Projects | ProjectManagerOverlay + ProjectManagementView inside the same Worker; Project Board/Advisor chat; project detail not URL-addressed | Projects Worker/hostname with Chat + Project Manager and project detail URL; live PM API; no duplicate project table. |
| Planner | DSH Host `/api/devlab/planner`; web Worker lacks the route | Planner Worker/hostname with Chat + Planner; add shared/web API parity. |
| Browser | DSH native webview; web iframe fallback (framing restricted); DSH Host `/api/devlab/*`; no web route | Browser Worker/hostname with Chat + Browser; choose web fallback vs Browser Run/remote; verify allowed/blocked pages. |
| Apps | `WorkspaceAppsOverlay` hardcoded Google Workspace links; Cloudflare OS custom gatekeeper Google connect UX | DB-driven Apps registry + canvas with fixed footer; runtime decision (AI OS app records vs Cloudflare OS gadgets/both). |
| AI OS PC | DSH plugin `@local/dsh-aios-shell-studio` installed locally; same React source; no hosted install page | Installation page; `dsh://open` link with honest no-detection fallback; versioned bundle/repo. |
| Projects data | `race-team-findings` D1 via `FINDINGS` service binding; PM tables; 0 app table | Keep as Projects authority; lean home summary; no new projects table. |
| Apps data | No registry in inspected D1s; Cloudflare OS gadgets are Durable Object state | New app registry (D1) or integrate Cloudflare OS gadget API; owner decision. |
| Watchdog | PM header state; read-only Watchdog & approvals panel; actual controls in Watchdog Admin; usage_event; watchdog_relay/approval tables | Functional supervision layer; read-only posture first; owner-approved action contract for pause/steer/create project; separate from Gatekeepers. |
| Gatekeepers | Cloudflare OS gatekeeper Workers (context/custom/GitHub/scheduler/websearch); Google connect URL | External-service access plumbing only; no Watchdog replacement; reuse for Google/other connections where appropriate. |
| Versioning | `AI-OS-SHELL` has no `.git`; live Worker version `cfbfd89c` and local DSH plugin `0.1.0` are the only baselines | Git repo + tagged baseline + installation package before surface split. |
| Access | Hostname Access redirects; source/admin/update email drift; current credential lacks Access/Zone routes write/read | Hostname-based Access for all surfaces; multi-destination app or per-surface apps; require Access protection; owner/Watchdog route for permissions. |

---

### 3.9 Shell UI kit gap — root cause

The owner supplied `ai-os---voice-interface (1).zip` (SHA-256 `66E1BD4620BEB181EF97AD66ED4D85F00A629B93E8197F15B3CE17CA7B977D2F`; preserved at `shell-ui-kit/source/ai-os-voice-interface.zip` and extracted at `shell-ui-kit/ai-os-voice-interface/`). It contains an entire AI OS UI kit: `docs/AI_OS_UI_SHELL_DEVELOPER_SPEC.md` (v1.0), `shared/uiShellSpec.ts`, `shared/uiShellTokens.ts`, `src/lib/themeEngine.ts`, `src/components/ShellDrawersAndCanvas.tsx`, `DesignSettingsOverlay.tsx`, `DeveloperLabSpecView.tsx`, `CentralizedMemoryOverlay.tsx`, `WatchdogCommandOverlay.tsx`, and the reference `src/App.tsx` wiring. The kit defines the Menu/Window UI Actions, Admin-left/User-right drawers, full-screen App canvas, compact notification canvas, style-sheet controls, theme presets/tokens, settings, developer spec, memory and Watchdog surfaces, and the footer with Admin/Chat/Memory/Watchdog + centered PTT.

The **current `[local]\AI-OS-SHELL` tree is missing these kit files**: `shared/uiShellTokens.ts`, `shared/uiShellSpec.ts`, the developer spec doc, `src/lib/themeEngine.ts`, and all five shell/settings components. The current `src/App.tsx` imports only `ProductPreviewModal`, `DeveloperLabOverlay` and `ProjectManagerOverlay` (none of the shell kit); its `AppMode` has `menu`/`project_manager` where the kit has `memory`/`watchdog`/`design_settings`. The current `src/index.css`/`src/lib/theme.ts` adopted a scoped token layer (K-558), but not the full token engine or shell kit. `docs/DETAIL.md:12`'s claim that the source UI is preserved with only three lines changed is not true against the supplied kit; this is documentation drift to resolve. There is no required reading or gate for the kit.

**Why it kept being tossed aside:** the standard was not in the working tree, AGENTS/docs reading, or any enforced gate. Agents reading the current repo could not load the missing components, and custom menus/settings were easier than reconstructing the lost kit. The fix is the adoption standard in `AI-OS-SHELL-UI-KIT-STANDARD.md` and the G1-UI gate in the runbook: vendor the kit, read it, use its manifests/components/tokens in every App, and reject bespoke shell UI. No live app code was changed in this analysis; the missing kit restoration is an implementation task.

---

### 3.10 Structured-app and Gated Node Containers/Pingora — current vs proposed

The owner supplied `Gated-Node-Containers-Pingora.txt` (SHA-256 `CAEC3A8B195EFB04BB2BDDEBB89A1E2B1AA124B4E7990B8C0E82C9EC8B4745FF`, preserved at `gated-node-containers/source/`). Its premise: **structure replaces open-ended reasoning; the start of an app is filling the NULL app settings with structured data; structured data goes into containers and structured data comes out; the in-between is the Gated Node Containers × Pingora system.** The source calls its progress envelope and resource allocator *proposed extensions* to the existing Runbook Console; the Pingora gateway is a *proposed* custom Rust gateway on Cloudflare Containers. The 2.73× sequential/parallel example is explicitly hypothetical.

**What exists:** the Runbook Console tables/12 runbooks (11 active, one retired); the appbuilder template catalog/research workflows (41 templates); the pure `runbookGate.ts` (3D claim/evidence/gate, DAG, tool allowlist, budgets, stale/clawback) and `nodeGate.ts`/`node.schema.json` (structured node, free text never a node) with tests/demos; the Shell UI kit's `DeveloperUIActionManifest` (the UI slice); Cloudflare's platform primitives and Cloudflare OS's Durable Objects/D1/KV/R2/Workers AI/Browser/LOADER/gatekeepers. The prior `runbook-cloudflare-agents-moe.md` already pins the Gated Node/Pingora proposal as current-vs-proposed.

**What is proposed/not built:** the per-instance NULL app settings contract/app registry; runtime wiring of the existing gate modules (grep found them only in scripts/tests); the progress envelope/progress engine; the dynamic resource allocator/resource registry; the Pingora gateway; gate-level network enforcement; and the benchmark/measurement. The current AI OS Worker has no Durable Objects/Queues/Workflows/Containers/AI Gateway/Pingora bindings. Cloudflare Containers' outbound interception is documented (`enableInternet: false` + HTTP/HTTPS interceptors), supporting the visibility boundary. Pingora is verified as Cloudflare's open-source Rust proxy framework and Cloudflare's cache uses it; the inspected docs did not expose an account-configurable internal Pingora service, so that claim in the source is **unverified** and the custom gateway on Containers remains the proposal. Full details and the proposed NULL app settings shape are in `AI-OS-STRUCTURED-APP-AND-GATED-EXECUTION-STANDARD.md`.

---

### 3.11 Chat / attachment / knowledge-routing — current vs proposed

The owner’s `scaling_flash_models.txt` (126 lines, SHA-256 `A7873B8152E2887255F81CCAF6CC131756E3C592D0052B892C996DF9D5E1E994`, preserved at `chat-ingest/source/`) argues for **system intelligence through architecture**: system meta-prompt, runbook index, knowledge graph, deterministic indexing and gated node containers; deterministic processing (file parsing, dependency resolution, schema validation, context retrieval, resource allocation) is separated from model intelligence (ambiguity, judgment, code/design). Its 88% context-consumption example is explicitly illustrative and excludes indexing, retrieval, orchestration, output tokens and retries. The owner adds the operational direction: the chat window should take documents as **attachments**, not context; a classifier/indexer (with the local Qwen model as primary worker in the MoE) classifies/slices the knowledge; the chat agent keeps PM/goals/focus/delegation context.

**Existing plumbing:** Cloudflare OS has attachment/file staging and immutable blobs, workspace files and inline/compaction rules (`docs/chat-scratch-worktree.md:88-141`), office-content readers for docx/pptx/xlsx (`cloudflare-os/AGENTS.md:44`), and an admin-access model with explicit content grants, queued writes/approvals and audit (`docs/admin-access.md`). The screenshot’s “AI Capabilities Inquiry” / “Uploads and artifacts” / “Deployment admin connection” UI is consistent with these bounded capabilities and a flash chat model with token/cost display. **The knowledge plane also exists:** `platform-economics-bi` D1 (UUID `[bi-d1-uuid]`) has nodes/edges/claims/evidence/rules plus source_documents/source_passages/ingestion_runs and appbuilder links; owner-confirmed. The current chat still inlines/compacts attachments and not all BI knowledge is chat-attachment-derived; the BI read showed only 2 ingestion runs and no attachment/context matches.

**Gaps:** Cloudflare OS’s own plan says “no search index exists … A real index (KV-backed or embedding search) is a separate project” (`cloudflare-os/plans/multi-gadget.md:117`). No local Qwen classifier/worker or Qwen routing configuration was found in the current project/source; the prior MoE runbook’s only evidenced entry point was AI Gateway Auto Router with providers=cloudflare (Workers AI) and no separate local Qwen/MoE endpoint. There is no attachment-to-BI ingestion/classification/chat-retrieval bridge, no context-budget contract, no evaluation, and no per-instance attachment-to-knowledge record. Do not create a second knowledge graph; add the bridge to the BI D1 (or an approved extension). The proposed architecture is in `AI-OS-CHAT-INGEST-AND-KNOWLEDGE-ROUTING-STANDARD.md`.

---

## 4. Recommended architecture

### 4.1 Core surfaces and built apps are different things

Define two layers explicitly:

- **Core surfaces** are fixed, owner-owned AI OS views: Home (gateway), Projects, Planner, Browser, Apps. They are React views served by the AI OS, can be separate Workers/subdomains, and are built one at a time (the Owner's "build the pages 1 by 1").
- **Built apps / gadgets** are user- or agent-created products. The Apps surface is their catalog/canvas. The runtime for built apps is a separate decision:
  - **Option A — AI OS app registry first (recommended for the first slice):** a small D1 table of app records (name, slug, icon, description, projectId, owner, runtime, url, status, createdAt, updatedAt). Each app record points at a surface Worker, a Cloudflare OS gadget, or an external URL. This makes Apps genuinely DB-driven without inventing a sandbox runtime.
  - **Option B — Cloudflare OS Gadget kernel as the runtime:** Apps reads the user's gadgets through a service binding/API to `workshop-backend`; the canvas loads the gadget via Cloudflare OS; Gatekeepers handle external access. This is the right end state if the Owner wants user-authored, sandboxed Gadget apps with Gatekeeper permissions. It requires a deliberate integration and does not come for free from the current AI OS Worker.
  - **Do not** build a second custom gadget sandbox (Worker Loader/facets) inside `aios-desktop` alongside Cloudflare OS's kernel. Pick A for the core catalog now and integrate B if/when the Owner wants real Gadgets.

Canvas embedding warning: loading a built app in an iframe/canvas requires the app host to permit framing (CSP `frame-ancestors`); Cloudflare OS and external sites may refuse. Test this in the Apps gate before promising canvas embedding; if blocked, render the app as a top-level route or use a same-origin integration. Keep the existing hardcoded Google Workspace launcher out of the "Apps Built" list; if it is still wanted, represent those as external/connected apps in the registry or a separate Connections group.

The phrase "Cloudflare AIOS" in the Apps requirement needs an owner decision: does the app icon load (a) an AI OS surface Worker, (b) a Cloudflare OS Gadget, or (c) the Cloudflare OS workspace itself? The architecture should encode the choice in an app `runtime` field rather than hardcoding it.

Every app instance — core surface or built app — starts from a **filled NULL app settings contract**, not open-ended code. The contract composes the appbuilder template, the Shell UI `DeveloperUIActionManifest`, the structured data input/output schemas, the gated node contract (claim/required result/evidence/gate/acceptance/visibility/dependencies), the resource envelope and governance. The appbuilder catalog supplies constrained starting points; the UI kit renders the manifest; the gate modules validate progress. See §3.10, §4.11 and `AI-OS-STRUCTURED-APP-AND-GATED-EXECUTION-STANDARD.md`.

### 4.2 Home gateway

- The Home Worker (proposed `aios-home`, or the current `aios-desktop` Worker restructured) owns the starting page at `aios.[owner-domain]` after the custom domain is reassigned.
- It serves a static shell from Workers Static Assets (same Vite/React approach; a shared `dist` can be deployed to multiple thin Workers).
- The page has:
  - a **centered chat** (composer + recent messages) that can answer and route; 
  - the **core icons** (Projects, Apps, Planner, Browser) and an AI OS Desktop (PC) entry;
  - a dynamic area driven by the DB: active project summary, Projects count/recent projects, Apps/icons; 
  - a **footer chat launcher** shared by all surfaces.
- **Superseded 2026-12-24 — do not build this paragraph as written.** The initial Home chat is the **canonical Cloudflare OS Workshop chat**, not a second `POST /api/chat` implementation; the AI OS does not run its own tool loop or intent router (see the reconciliation at the top and `AI-OS-PHASE1-DECISIONS.md` D1). What survives is the **surface registry**: a code/config list of core surfaces plus a DB-backed list of apps and projects, used to validate a navigation target. If a `route_surface`-style tool is kept in the canonical chat, it is a non-side-effecting, **non-authoritative UI hint** (home, projects, apps, planner, browser; optional target/reason/confidence) that the client may follow — it grants nothing and decides nothing. The registry remains the right replacement for the exact-phrase `handleAgentIntentPhrases` logic.
- The user can still click icons directly; intent routing is an accelerator, not a gate.
- A generic chat **history** does not currently persist in the web Worker; for the first slice, pass the chat context/handoff through the server response and the surface URL/query; add a D1/Durable Object chat store only if cross-surface history is required. Avoid extra infrastructure before the requirement is proven.
- Preserve the existing Hold-to-Speak/voice affordances in the Home/footer unless the Owner decides otherwise; the centered Home chat can be typed-first and accept the existing voice transcript as another input. The current footer Chat button sets the mode to `chat`; the target launcher should load the Home route and open/focus that chat.

### 4.3 Shared API Worker and service bindings

> **Corrected 2026-12-24 (see the canonical reconciliation at the top).** This section's original scope included chat and intent. That is superseded. `aios-api` owns Access identity, Projects/Apps reads and Watchdog posture; it does **not** own `/api/chat`, `/api/intent` or the tool loop, which belong to the canonical Cloudflare OS Workshop chat. The service-binding pattern, the `FINDINGS`/`BOARD_DB` reads and the identity rule below still stand. **Identity, tightened:** a surface Worker verifies the Access JWT itself against the team's public keys and forwards *verified* claims over the binding; `aios-api` re-checks authorization on every call and never accepts an unverified email. A token signed by a surface Worker is not proof of a user.

Recommend a single shared **`aios-api`** Worker (or a shared API entrypoint within the existing Worker) that owns:

- Access identity verification and `/api/me`;
- `/api/home` summary (small, bounded; no 275 KB `bootstrap` on home load);
- `/api/projects/*` — PM reads/writes via the `race-team-findings` service binding (existing `/api/pm/*` contract); no duplicate project data;
- `/api/apps/*` — the app registry (D1) and app records;
- ~~`/api/chat` and `/api/intent` — the shared chat/tool loop and surface routing~~ — **superseded 2026-12-24: chat and intent belong to the canonical Cloudflare OS Workshop chat, not to `aios-api` (D1).**
- `/api/planner/*` and `/api/browser/*` — web equivalents of the DSH Host's Developer Lab APIs, needed for web parity;
- `/api/watchdog/*` — read-only posture first; actions only through the authorized Watchdog/owner workflow;
- `/api/health` and observability (`apps` route/health);
- Access-protected and scoped to the user's email; D1/PM writes require owner approvals per current rules.

Each surface Worker binds to `aios-api` with a **service binding** (not a same-account `workers.dev` URL; same-account Worker fetch returns error 1042). The API Worker can use the existing `FINDINGS` service binding and `BOARD_DB`; it should expose a narrow, typed contract to the surface Workers. This avoids duplicating PM/chat/auth logic in five Workers and makes the web/PC parity work explicit.

**Identity across service bindings:** Access identity (`ctx.access`) does **not** propagate through service-binding HTTP or RPC calls. A surface Worker must derive identity from the hostname-level Access request and forward it explicitly (preferably a signed/verified token) to `aios-api`; the API Worker must enforce authorization on every call. Do not treat a service-binding call as already authenticated, do not accept a browser-supplied email header as proof outside Access, and do not bypass Access in testing. Worker-level Access does not support WebSocket upgrades; use hostname-based Access if chat ever uses WebSockets. Workers Static Assets' internal router does not pass `ctx.access` to the user Worker. See `AI-OS-CLOUDFLARE-API-INDEX.md` §3.3.

```text
Cloudflare Access (hostname-level identity)
  ├─ aios-home Worker (assets + home shell) ─────┐
  ├─ projects Worker (assets + thin shell) ──────┤ service binding
  ├─ planner Worker (assets + thin shell) ───────┼──────────────▶ aios-api
  ├─ browser Worker (assets + thin shell) ───────┤                   │
  └─ apps Worker (assets + thin shell) ──────────┘                   ├─▶ race-team-findings D1 (Projects/PM)
                                                                     │     via FINDINGS service binding
                                                                     ├─▶ app registry D1 (proposed)
                                                                     └─▶ chat/intent model APIs
DSH (PC): local plugin with the same React source under /aios-shell/api
Cloudflare OS: router + workshop-backend + gatekeepers (separate runtime; optional Gadget integration)
```

The diagram is the target; the current app is one `aios-desktop` Worker with no `aios-api` or surface Workers.

The current `aios-desktop` Worker already has the API; a staged migration can keep it as the API behind the scenes while new surface front-end Workers call it. The final naming and custom-domain move are a separate, reversible step.

### 4.4 Surface map (proposed; names/hostnames require owner approval)

Recommended **first-level** subdomains avoid the two-level certificate problem documented below. A brand-grouped alternative nests under `aios` but needs an advanced wildcard certificate.

| Surface | Proposed Worker | Proposed hostname | Chat + element | Primary data |
|---|---|---|---|---|
| Home gateway | `aios-home` | `aios.[owner-domain]` (move from current `aios-desktop` after cutover) | Centered chat + core icons + dynamic project/app summary + footer launcher | `/api/home`, PM summary, app registry |
| Core Projects | `aios-projects` | `projects.[owner-domain]` (or nested with advanced cert) | Chat + Project Manager roster + project detail workspace | `/api/projects` / PM D1; no mock data |
| Core Apps | `aios-apps` | `apps.[owner-domain]` (or nested) | Chat + app icons + canvas/iframe with fixed footer | app registry; runtime-specific app URL |
| Planner | `aios-planner` | `planner.[owner-domain]` (or nested) | Chat + Planner + Canvas | planner/project API; web parity required |
| Browser | `aios-browser` | `browser.[owner-domain]` (or nested) | Chat + Web Browser | browser strategy; see §4.5 |
| Shared API | `aios-api` | no public hostname initially; bindings only; optional `api.[owner-domain]` for DSH/non-Worker clients | Chat/intent/identity/Projects/Apps/Watchdog | D1, FINDINGS, Access |
| PC | DSH bundle | `dsh://open` + `/desktop` install page | Same React shell inside DSH | Local DSH host; Access email; PM via same API |

Every row above also carries the **Shell UI Kit contract**: a valid `DeveloperUIActionManifest`, the kit's `ShellDrawersAndCanvas`/footer/tokens/theme engine, and the kit's settings, developer-spec, memory and Watchdog surfaces. "Chat + element" content lives inside the shell; none of the surfaces gets its own menu/window system. The Home's centered chat and core icons are shell content/manifest items, not a new shell chrome. See §4.10 and `AI-OS-SHELL-UI-KIT-STANDARD.md`.

Current `aios-desktop` (version `cfbfd89c`) can remain as the **legacy app and API** during the migration. The `aios-desktop.[account].workers.dev` URL is tied to that Worker name; moving `aios.[owner-domain]` to a new Home Worker does not move the `workers.dev` URL. If the Owner wants project detail at the raw `workers.dev` URL, that must be an explicit legacy route decision, not an assumption.

**Certificates and Access:** Cloudflare Workers Custom Domains create DNS records and issue certificates automatically and point all paths of the exact hostname at the Worker; use Custom Domains rather than Routes when the Worker is the origin (`workers/configuration/routing/`). A first-level hostname (`projects.[owner-domain]`) is covered by Universal SSL. Workers Custom Domains issue a certificate for the exact hostname, including multi-level names; however, Universal SSL alone covers only the apex and first-level subdomains, and route-based deployments or Access-protected second-level names can need Total TLS/Advanced Certificate Manager. The Access FAQ warns that most Cloudflare certificates cover only the first level; treat nested names as a certificate/budget decision and verify the generated certificate before cutover. First-level names avoid this class of risk. Access supports wildcard destinations within one label (`*.aios.[owner-domain]` matches one subdomain level, not `aios.[owner-domain]` itself or deeper) and **multiple hostname destinations in one application**; one application has one policy set. Use one app when the policy set is the same; use separate apps plus reusable policies when the access rules differ. See `AI-OS-CLOUDFLARE-API-INDEX.md` §3 for the API shape.

### 4.5 Browser surface strategy

- The web app's current external-URL browser is an iframe fallback; it cannot display sites that send `X-Frame-Options`/frame-ancestors restrictions. The DSH Desktop client has a leased native Chromium `<webview>` (Windows), but that is not available to a web Worker.
- Options:
  1. **Native-first PC experience:** on DSH Desktop use the existing webview; on the web, open external URLs in a new tab and show generated previews in a sandboxed iframe. This is the honest, low-risk first slice.
  2. **Cloudflare Browser Run/Browser Rendering** as a server-side rendering/screenshot/automation service (the `workshop-backend` already has a `BROWSER` binding; the AI OS API Worker would need its own binding or service). Use it for page fetch/screenshot/agent automation; it is not a drop-in arbitrary interactive browser in an iframe. The current Browser Run binding APIs support sessions and DevTools; confirm the plan before exposing it as the Browser surface.
  3. **Proxy/remote browser service** with an iframe viewer; security, isolation and session ownership must be designed.
- Do not promise full web browsing through an iframe; page restrictions are a browser policy issue, not a Worker bug. The runbook's Browser gate must state the chosen strategy and what is actually verified (URL navigation, allowed site, blocked site, screenshot/test).

### 4.6 Pages storage, data and management

**Where pages live now and in the target:**

| What | Where it lives | Versioned/tracked by | Notes |
|---|---|---|---|
| Surface HTML/JS/CSS | Workers Static Assets (`ASSETS`) in each surface Worker | Source commit + Worker Version/Deployment | Current `dist/` shipped with `aios-desktop`; each surface Worker carries its own asset bundle. |
| Surface APIs, chat, intent router | Shared `aios-api` Worker (or the current Worker API during migration) | Source commit + Worker Version/Deployment | No duplicate API per surface; Access/identity enforced here. |
| Projects | `race-team-findings` D1 (existing) | D1 migrations + PM source | Reached through the `FINDINGS` service binding; no new projects table. |
| Apps registry / NULL app settings instance | New D1 table/DB (proposed; owner decision), with filled structured settings, UI manifest, template reference, node contract and lifecycle | D1 migration + app source + validation | Not present today; read by Home and Apps, written only through approved routes; no per-instance app settings table found. |
| Appbuilder template catalog | `race-team-findings` D1: 41 templates, 3 workflows, 11 instructions, 2 documents | Catalog sync/research record | Existing structured starting catalog; research/template data, not a filled app instance. |
| Gated node / progress / resource state | Durable Objects/SQLite (node state/progress/coordination), D1 (durable records), R2 (evidence/outputs) — proposed allocation | Migrations + runtime source + telemetry | Gate modules exist as pure code; runtime wiring, progress envelope and resource allocator are not built; no DO bindings in the current AI OS Worker. |
| Artifacts | Cloudflare R2 (optional, if required) | Bucket/object metadata + retention | Current AI OS has no R2 binding; the Cloudflare OS workshop has its own R2 bucket. |
| Built apps/gadgets | Option A: app record + URL; Option B: Cloudflare OS gadget DO/facets + gatekeepers | Source/registry; Cloudflare OS runtime versions | Option B reuses `workshop-backend`; not built in the AI OS. |
| Access | Cloudflare Access application(s), destinations, policies | Access configuration/audit | Hostnames and policy set must be decided; current key lacks full Access:Edit. |
| PC package | DSH plugin bundle (`@local/dsh-aios-shell-studio`) + install page | Repo commit + plugin version | The source folder has no git today; `dsh://open` only opens/focuses DSH. |



- **Static page build:** the Vite `dist/` is uploaded with each Worker as **Workers Static Assets**; in the current Worker, `ASSETS` binding, `run_worker_first: ["/api/*"]`, SPA fallback. This is the recommended mechanism for new sites; Cloudflare's guidance is to use Workers + Static Assets for new sites, not Pages (`cloudflare` skill; `static-assets` docs). Each surface Worker's static assets are versioned with its Worker deployment; Worker versions/deployments support rollback.
- **Surface pages are not stored as rows in D1.** HTML/JS/CSS live in the Worker asset bundle; D1 stores project/app records and configuration; dynamic lists render from API reads. This separation is essential for caching, security and rollback.
- **Current Web Worker API** is in `web/worker.js`, with `dist/`; the shared React client uses `apiPath()` for web vs `/aios-shell/api` in DSH.
- **Target:** shared `apps/aios-web` build with surface entry points or shared packages; each Worker serves its surface assets; the shared `aios-api` serves typed APIs. If one shared dist is used initially, the surface Worker can select its view from the hostname/config; the URL page remains a static shell.
- **DSH PC:** the same React source is bundled into `client.js` + `host.js` by the DSH plugin build; the installation package is the DSH bundle, not a Worker. The PC entry can open DSH (`dsh://open`) and the AI OS panel; the web does not host the local app.

**Database and data ownership:**

- **Projects:** authoritative in `race-team-findings` D1; existing `project`, `goal`, `task`, `project_focus`, etc. The AI OS should keep using the PM API via the `FINDINGS` service binding. Do not create a second projects table. Home needs a lean `/api/home` summary; the current `/api/pm/bootstrap` is ~275 KB and must not be loaded on the home page.
- **Apps:** no instance registry exists. Recommend new `app` table(s) in a deliberately chosen D1 — a new AI OS control DB or `race-team-findings` if apps are project artifacts. Every instance starts from a **filled NULL app settings contract**: fields include `id`, `slug`, `name`, `description`, `icon`, `project_id`, `owner`, `template_id`/`template_version`, `settings_json` (filled/validated structured contract), `ui_manifest_json` (`DeveloperUIActionManifest`), `data_input_schema`/`data_output_schema`, `node_contract_json` (claim/required result/evidence/gate/acceptance/visibility/dependencies/progress state/resource envelope), `runtime` (`surface-worker` / `cloudflare-gadget` / `external` / `gated-node`), `url`, `canvas` boolean, `status`, `visibility`, `created_at`, `updated_at`, and evidence/lifecycle refs. Writes are owner-approved/host-only or via the Watchdog; reads are Access-authenticated. No open-ended app code is the spec. The 41-template `appbuilder` catalog supplies constrained starting templates, and the UI manifest is the UI slice, not the whole contract. If Option B (Cloudflare OS gadgets) is chosen, the Apps surface calls the Cloudflare OS kernel API and does not duplicate its gadget records in D1.
- **Artifacts:** R2 is the appropriate store for app bundles, uploaded screenshots or generated files if/when needed; the Cloudflare OS workshop already uses R2 for blueprint content. The AI OS currently has no R2 binding; add only with a concrete artifact requirement. D1 stores metadata, R2 stores large objects.
- **Chat sessions:** current web `/api/chat` is stateless; DSH uses the Host. If chat must survive navigation across surface Workers, use shared D1/Durable Object storage (or pass a session ref); do not add Durable Objects merely to match Cloudflare OS unless there is a stateful requirement. Cloudflare OS's Durable Object model is for its gadget/workspace kernel, not automatically for the AI OS.
- **Gated node/progress/resource state (proposed):** node state/progress coordination and capacity reservations use Durable Objects/SQLite; durable records/graph/catalog/project links use D1; evidence/outputs use R2; dispatch uses Queues; long-running work uses Workflows; the proposed Pingora runtime would use Cloudflare Containers. The existing gate modules are pure code; wiring, progress envelope and resource allocator are not built. Do not allocate Durable Objects/Queues/Containers just to mirror Cloudflare OS; bind only for the approved execution contract. Runbook Console tables (12 runbooks; 11 active, one retired) and appbuilder tables are the existing governance/template records; do not duplicate them.
- **Tokens/usage/Watchdog:** read from existing PM/`usage_event`/`memory_settings`/`approval_*`/`watchdog_relay_*` data via the shared API; a future Watchdog service owns actions and audit.
- **BI graph:** knowledge/evidence only; no page storage or access grants.

**Management and versioning:**

- Bring `[local]\AI-OS-SHELL` under git (or move it into the agreed AI OS repo) before splitting; tag the current live Worker `cfbfd89c` and plugin `0.1.0` as the baseline. The source has no git today; that is a prerequisite, not a nice-to-have.
- Use one `wrangler.jsonc` per surface Worker; pin account ID, compatibility date, assets, D1/service bindings, vars/secrets names; keep secrets in Cloudflare, never in the repo or prompt. The existing project uses Wrangler; the `cloudflare` skill's `cf` default for new projects should not cause a mid-flight CLI change.
- Build/CI: run `npm run lint`, `npm test`, `npm run test:pm-roster`, `npm run build`, `npx vite build`, `node --check web/worker.js`; deploy with Wrangler; record Worker version and rollback. Use Workers Builds/CI if the source repo is connected; otherwise a controlled release script. The shared API and each surface need a versioned contract.
- Access: one Access application with multiple hostname destinations (or per-surface apps) and one policy set per app; verify cookies/identity across hostnames; use Access JWT/headers; no bypass. Consider enabling **Require Access protection** while surfaces are added. Worker-level Access does not support WebSockets; use hostname-based Access. Current key lacks full Access/Zone routes permissions, so use the Watchdog/owner route or a scoped token. Access identity does not propagate over service bindings (see §4.3). API paths/limits: `AI-OS-CLOUDFLARE-API-INDEX.md`.
- Custom domains vs routes: use Workers Custom Domains for each surface hostname; they create DNS/cert records and point all paths at the Worker; use Routes only where an origin exists. Custom domains can be invoked within the same zone via `fetch()`, unlike Routes; service bindings remain the preferred Worker-to-Worker path in this account.
- Observability: Worker logs/traces currently off on `aios-desktop`; consider enabling for the API Worker/surface; health endpoints; no secret logging. The current API Worker has no Durable Objects, no R2, no AI binding; those are deliberate current limitations.

### 4.7 AI OS PC / DSH installation entry

- The PC product is the DSH plugin `@local/dsh-aios-shell-studio` built from the same source. The source guide's install path is `plugin_manager action=install_bundle target=[local]\AI-OS-SHELL`, then reload the Web GUI and open **AI OS Desktop** in the left sidebar. The plugin is already installed in the owner's local DSH profile; the WSL profile links a separate copy/working tree.
- The home should have an "AI OS Desktop (PC)" tile that links to **`dsh://open`** (the Windows DSH protocol is registered; the Cloudflare OS sidebar already uses it). The DSH protocol handler currently focuses/opens the app; it does **not** deep-link to the AI OS panel, so the user still selects AI OS Desktop in DSH. A `dsh://open` custom scheme also cannot be reliably detected by a web page before a click; provide an always-visible "Open in DSH" link plus an "Install AI OS Desktop" installation page, or use a timed fallback after the click. Do not claim automatic detection or a silent auto-install.
- The desktop installation page is a new deliverable. It should explain: install DSH Desktop, install the AI OS bundle (plugin_manager / Plugins), open the AI OS Desktop sidebar entry, and sign in/identity. The PC install package needs a versioned repo/bundle (the source currently has no git). The web home cannot install the desktop app; it can link and instruct.

### 4.8 Watchdog vs Gatekeeper

**Owner-defined boundary:**

- **Gatekeepers** are the Cloudflare OS external-service plumbing: per-service Workers, OAuth, narrow capability access, logging, approvals, and sandbox access for gadgets. Current live gatekeepers: `cloudflare-os-context`, `cloudflare-os-custom-gatekeeper`, `cloudflare-os-gk-github`, `cloudflare-os-scheduler`, `cloudflare-os-websearch`. The Cloudflare OS README defines them (`README.md:64-79`). They handle basic plumbing and must not become the product's supervision layer.
- **Watchdog** is the functional supervision layer: agents supervision, messaging, system administration, tokens, system identity, monitoring "just about everything", pause/steer, and project creation. The AI OS already displays Watchdog/Memory state from PM data; the `Watchdog & approvals` panel is read-only in the AI OS and says decisions happen in Supervisor controls (Watchdog Admin) (`src/components/pm/OpsPanels.tsx`). The fuller Watchdog API/controls are not yet a first-class AI OS Web surface.

**Current Watchdog-adjacent assets:**

- `race-team-findings` D1: `agents`, `agent_runs`, `agent_session`, `approval_request`, `approval_plan_envelope`, `approval_plan_step`, `approval_routing_policy`, `memory_settings`, `memory_health`, `watchdog_relay_*`, `usage_event`, etc. The PM API returns dashboard `watch`, `approvals`, `automation`, `usage` summaries.
- DSH/Coding Lab: Watchdog Admin/approval service and board watchdog (`pm_watchdog`, role-bypass rule, watchdog approvals) live in the local Harness plugin/board layer, not in the web Worker. The current session's `role-gate`/watchdog can pause/steer; the AI OS Web Worker cannot directly call it.
- The current AI OS `WorkspaceChat` is read-only (board tools list/get only); the UI can create projects via the PM UI, but the home chat is not yet a supervised Watchdog action surface. The Owner's "Watchdog can create a project / pause / steer" is a **future capability** requiring an authority boundary and audit. It should be implemented through the Watchdog service, with the AI OS surfaces reading state and requesting actions, not by placing admin tokens in the browser or giving every surface direct write capability.

**Recommended integration:**

- Add a small `GET /api/watchdog` (read-only posture: watch mode, approvals, active/paused agents, token/cost summary, open incidents) to the shared API from existing PM D1/services.
- Add a **Watchdog action contract** (propose/approve/execute) for pause/steer/create project; only authorized owner/Watchdog routes execute. Surface chat tools may propose actions; the Watchdog/Host approves; responses carry an approval/audit reference. No direct D1 writes from the browser.
- Keep Gatekeepers as external service access. If the AI OS uses Google Workspace/gadget connections, bind through the gateway/gatekeeper; do not merge that into the Watchdog. The existing Google connect URL already points to Cloudflare OS's custom gatekeeper; preserve that separation.
- The Watchdog "system identity" in the web is currently the Access email; the AI OS and Watchdog must agree on the user/owner identity mapping and the active project/seat identity. The PM/D1 `agents` and `agent_session` records should be the system of record for agent identities; no duplicate browser identity.

### 4.9 Workflow and acceptance

The per-screen deployment runbook draft is in `runbook-aios-desktop-and-app.md`. The workflow should be:

1. **Research/authority (this task):** owner reviews this evidence and decisions; no implementation.
2. **Installation package/source control:** create the AI-OS-SHELL repo or attach to the agreed child repo; tag the baseline; add build/CI/deploy config, shared packages, D1 migrations, Access/custom-domain plan, DSH bundle; define the app registry schema and URL map; **add the structured-app foundation before any surface: the NULL app settings contract/schema, links to the appbuilder template catalog, UI manifest, node/runbook gate wiring, structured input/output and execution contracts.** This is the "proper workflow and installation package" phase.
3. **Home gateway first:** current `aios-desktop` remains serving/API; new Home Worker and shared API, Access, centered chat, icons, intent registry; verify.
4. **Projects surface:** Project Manager + project detail + chat; reuse PM API; move project detail to its own URL; verify.
5. **Planner, Browser, Apps surfaces:** one at a time; each has its own Worker/hostname; web parity and browser strategy; verify.
6. **PC entry:** DSH install page and `dsh://open` fallback; verify on the owner machine.
7. **Independent review and owner acceptance:** no self-approval; the owner runs product checks.

Each screen has gates G0–G9 in the runbook draft, with mandatory **G1-UI** (Shell UI Kit), **G1-APP** (NULL app settings / gated execution contract) and **G1-K** (chat ingest/BI knowledge routing) gates before any surface gate. No screen is "done" until its Worker version, Access protection, identity, API/data reads, chat/intent behavior, links, kit/manifest/tokens evidence, structured input/output/gate evidence and tests are observed.

---

### 4.10 Shell UI Kit layer (mandatory for every surface/app)

The owner-supplied kit is the UI standard, not a suggestion. The full inventory, hashes, gap analysis and enforcement rules are in `AI-OS-SHELL-UI-KIT-STANDARD.md`. Short form:

- **Source:** vendor the kit's core files from the supplied zip into a shared, versioned package in the source repo and installation package; pin the zip/file hashes. The kit's developer spec (`docs/AI_OS_UI_SHELL_DEVELOPER_SPEC.md`), `shared/uiShellSpec.ts`, `shared/uiShellTokens.ts`, `src/index.css`, `themeEngine.ts`, `ShellDrawersAndCanvas`, `DesignSettingsOverlay`, `DeveloperLabSpecView`, `CentralizedMemoryOverlay` and `WatchdogCommandOverlay` must ship together.
- **One shell:** all apps/menus/notifications are `DeveloperUIActionManifest`s launched through the kit's `ShellDrawersAndCanvas`/`FullScreenAppCanvas`/`NotificationCanvasModal`; Admin-left and User-right drawers from the kit; no bespoke menus/windows/notifications. The kit's reference footer already includes the standalone Chat launcher plus Admin, Memory and Watchdog, centered PTT and User; that footer is the target.
- **Tokens/settings:** use `uiShellTokens`/`themeEngine`/`src/index.css`; no raw hex/rgb or one-off menu/settings code; settings and developer spec are shell-level surfaces available in every app. The kit defines the six theme presets, style sheets, verbosity/white-space/max-actions controls and theme export.
- **Merge, don't fork:** the kit's reference `App.tsx` is the wiring reference. Merge it with current app features (PM/ProjectManager, DSH native browser, screenshot chat, editions); do not blindly replace the current app with the kit demo or keep a separate shell. The kit's missing backend support (governance/memory/watchdog APIs, especially on web) must be supplied by the shared API/Host or shown as an honest unavailable state.
- **Gate:** every surface/app gate requires the G1-UI gate and evidence that runs the shell, settings, developer spec and tokens. The current source's missing kit files and no required-reading are the root cause; see §3.9 and the standard.

---

### 4.11 Structured-app settings and gated execution plane

The platform premise is **structured data into containers and structured data out**. For the AI OS, the layers are:

1. **Template selection:** choose a constrained template from the existing `appbuilder` catalog (41 templates in `race-team-findings`; research workflows/instructions available) or an approved custom template. The template declares stack, capabilities, bindings, requirements, tests and package metadata; it is not an infinite blank page.
2. **NULL app settings:** the app starts as a typed, unset instance contract. The owner/agent fills declared fields only: identity/project, template reference, UI `DeveloperUIActionManifest`, data input/output schemas, gated node contract, visibility/capability grants, resource envelope, runbook/approvals and lifecycle/evidence. Missing/unknown fields stop validation. The proposed contract is detailed in `AI-OS-STRUCTURED-APP-AND-GATED-EXECUTION-STANDARD.md` §3.1; no per-instance NULL app settings schema or table was found in the current tree/D1, so this is new work. Per the 2026-12-24 reconciliation, `node_contract_json` **references** the existing `runbook_steps` / `runbook_gates` and `project_payload` by key; it is not a second lap store, and the gate semantics stay in the existing runbook modules.
3. **Gated node container:** each execution node carries claim, required result, evidence, gate/acceptance, visibility policy, dependencies, progress state and resource envelope. The existing `shared/runbookGate.ts`/`nodeGate.ts`/`node.schema.json` provide the claim/evidence/gate and structured-node logic; they must be wired into the runtime, not duplicated. The existing Runbook Console (12 runbooks; 11 active, one retired) is the governance surface; the progress envelope/progress engine is a proposed extension.
4. **Execution/network plane:** the dynamic resource allocator (proposed; Durable Objects/Queues/Workflows) authorizes capacity, provider eligibility, cost budget and execution lease; Pingora (proposed custom Rust gateway on Cloudflare Containers) routes authorized upstream traffic, connection pooling, load balancing and failover. Containers' outbound interception (`enableInternet:false` + HTTP/HTTPS interceptors) is the documented network boundary; capability grants are scoped to node/tenant/operation/provider/expiry and external writes need idempotency keys. The source's claim of a configurable internal Pingora service is not verified; the three-configuration benchmark is required before adoption. The 2.73× sequential/parallel figure is hypothetical.
5. **Structured output and settlement:** validate the output schema and acceptance; node completion is not progress unless acceptance advances the outcome. Return structured results/evidence/cost/telemetry to the app registry, Home/surfaces, Runbook Console and Watchdog posture; do not report a node as progress from prose.
6. **Cloudflare allocation:** Workers (entry/auth/API), D1 (graph/catalog/projects), R2 (evidence/artifacts/outputs), Durable Objects (node state/progress/reservations), Queues (dispatch), Workflows (durable execution/recovery), Containers (Pingora/isolated execution), AI Gateway (model routing/budgets), Zero Trust (identity/boundaries). The AI OS Worker currently has none of DO/Queues/Workflows/Containers/AI Gateway; Cloudflare OS has DO/D1/KV/R2/Workers AI/Browser/LOADER. A binding plan is required; reuse platform/Cloudflare OS capabilities, do not duplicate them. Current vs proposed remains explicit.

The **UI kit** is the presentation/contract surface for the app; the **NULL app settings** are the app-instance structure; the **runbook/node gates** are the validation/progress authority; **Cloudflare/Cloudflare OS** supply execution; the **Watchdog** supervises and **Gatekeepers** guard external access. Tying these together is the target; only the existing pieces may be reported as built. The G1-APP gate requires a validated NULL app settings instance, input/output schemas, gated node/visibility/resource contract and structured-output acceptance before any surface ships.

---

### 4.12 Chat as orchestrator, attachment ingest and knowledge routing

The chat window is the **intent/orchestration surface**, not the knowledge container. The target flow is:

1. **Attach/upload** → store raw bytes (R2 or the existing workspace blob store) with metadata, hash, source, ACL, retention and status. The upload UI (`Uploads and artifacts`) shows ingest/index status and provenance; it does not silently dump a document into the model context.
2. **Deterministic extraction** → format parsing, OCR/screenshots where needed, headings/pages/tables, hashes, dedup and source spans. Use deterministic code and existing office-content readers before model reasoning.
3. **Classify/slice** → the Qwen worker (primary bounded classifier/slicer in the MoE) receives parsed segments plus a declared schema and emits structured `DocumentClassification` (type, topics, candidate project/goal/task scope, sensitivity, chunk/slice boundaries, candidate claims with evidence spans and confidence). Exceptions/ambiguity escalate to a larger reasoning model; no free-form output is a knowledge record.
4. **Gate/store** → schema/provenance/ACL validation; candidate records vs authoritative records; map the attachment/source record, passages, evidence, candidate claims/nodes/edges into the existing **BI – Platform Economics D1** schema (or approved extension) through `ingestion_runs`; raw objects in R2/blob; version/model tracking. Do not create a competing knowledge graph. Any embeddings/search index (Vectorize/AI Search/D1 FTS) is an addition for retrieval, not a replacement for the BI knowledge plane. Authoritative PM/goals/focus/delegation remain in the PM APIs and change only through their gates/approval; classifier candidates are not project truth.
5. **Retrieve/answer** → the chat receives a compact fixed context: current PM state + user intent + bounded retrieved evidence slices via tools (BI `bi_*` queries initially; any search index must enforce the same ACL). Answers cite source document/passage/evidence IDs; no whole-document prompt injection. The user can explicitly open/read a document with scope when needed.
6. **Measure/feedback** → ingest/classification/retrieval quality, citations, accepted/returned answers, context tokens, total cost, latency and unauthorized-access attempts feed routing/evaluation and the Gated Node progress/resource loops. The 88% and 2.73× figures are illustrative until measured.

**MoE/Qwen:** Qwen handles the bounded classification/slicing role; the flash/chat model handles conversation/intent/tools; larger models handle exceptions/cross-component reasoning. The router can use AI Gateway/Auto Router or the owner’s MoE endpoint; the actual Qwen runtime (Workers AI Qwen, self-hosted/local endpoint, etc.), model version, structured-output support, cost, latency and privacy need pinning. No Qwen worker or attachment-to-BI ingestion/retrieval bridge was found in the inspected current code; the BI Platform Economics D1 knowledge plane itself exists (owner-confirmed). **Cloudflare/Gated Node tie:** each ingest/extract/classify/validate/retrieve stage is a scoped gated node/work unit with visibility policy, acceptance, resource envelope and structured output; progression requires a valid index record/evidence, not just a finished call. The `G1-K` gate in the runbook requires the attachment/ingest/classifier/index/retrieval/context-budget contract before any surface can claim the new chat behavior. The full design and open decisions are in `AI-OS-CHAT-INGEST-AND-KNOWLEDGE-ROUTING-STANDARD.md`.

---

## 5. Cloudflare documentation index for this build

The installed Cloudflare skill was the starting point; the links below are current Cloudflare documentation (2026-12-24). The dedicated **`AI-OS-CLOUDFLARE-API-INDEX.md`** in this workspace holds the validated REST API paths, Access wildcard/multi-host rules, custom-domain/certificate behavior and current quotas; use it as the implementation reference. The product docs below are the source for behavior; re-check limits/pricing at build time.

### 5.1 Hosting / routing / pages

| Need | Cloudflare docs |
|---|---|
| Serve a new static site/SPA/full-stack app with Workers | [Workers Static Assets](https://developers.cloudflare.com/workers/static-assets/index.md), [Get started](https://developers.cloudflare.com/workers/static-assets/get-started/index.md), [Configuration and bindings](https://developers.cloudflare.com/workers/static-assets/binding/index.md), [SPA routing](https://developers.cloudflare.com/workers/static-assets/routing/single-page-application/index.md) |
| Custom Domains (DNS + certificate + all paths to the Worker) | [Custom Domains](https://developers.cloudflare.com/workers/configuration/routing/custom-domains/) |
| Custom Domains vs Routes vs workers.dev | [Routes and domains](https://developers.cloudflare.com/workers/configuration/routing/) |
| Worker versions, gradual deployment, rollback | [Versions and deployments](https://developers.cloudflare.com/workers/versions-and-deployments/) |
| Service bindings / Worker-to-Worker calls and limitations | [Bindings](https://developers.cloudflare.com/workers/runtime-apis/bindings/index.md); [Workers runtime/binding catalog](https://developers.cloudflare.com/workers/runtime-apis/bindings/index.md) |
| Build/deploy from Git | [Workers Builds](https://developers.cloudflare.com/workers/ci-cd/builds/) |
| Workers API for scripts/routes/domains | [Cloudflare REST API](https://developers.cloudflare.com/fundamentals/api/index.md); see architecture appendix for validated endpoints |
| Worker observability (logs/traces) | [Workers Observability](https://developers.cloudflare.com/workers/observability/) |

### 5.2 Data

| Need | Cloudflare docs |
|---|---|
| D1 create, bind, query, migrate | [D1 Get started](https://developers.cloudflare.com/d1/get-started/index.md), [D1 configuration](https://developers.cloudflare.com/d1/configuration/), [D1 API](https://developers.cloudflare.com/d1/api/), [D1 limits](https://developers.cloudflare.com/d1/platform/limits/index.md), [D1 pricing](https://developers.cloudflare.com/d1/platform/pricing/index.md) |
| Choose storage (D1 vs Durable Objects vs R2 vs KV) | [Storage options](https://developers.cloudflare.com/workers/platform/storage-options/index.md) |
| R2 object storage for artifacts | [R2 docs](https://developers.cloudflare.com/r2/) |
| Durable Objects (SQLite, state, WebSockets, facets/gadgets) | [Durable Objects](https://developers.cloudflare.com/durable-objects/), [SQLite storage API](https://developers.cloudflare.com/durable-objects/api/sqlite-storage-api/index.md) |
| Current Cloudflare OS gadget/workspace model | [Cloudflare OS README (this repo)](cloudflare-os/README.md) — workspace DO, gadget facets, gatekeepers, blueprints |

### 5.3 AI / chat / intent / browser

| Need | Cloudflare docs |
|---|---|
| Chat/agents with tools and durable state (if the home chat becomes an Agent or Durable Object) | [Agents SDK](https://developers.cloudflare.com/agents/index.md), [Models and AI Gateway integration](https://developers.cloudflare.com/agents/models/) |
| Workers AI / AI Gateway (unified `AI` binding, gateway routing, caching/logging) | [Workers AI](https://developers.cloudflare.com/workers-ai/), [AI Gateway](https://developers.cloudflare.com/ai-gateway/) |
| Browser Run (formerly Browser Rendering) sessions/DevTools/browser binding | [Browser Run](https://developers.cloudflare.com/browser-run/) — verify the current product name/path before implementation; the current Cloudflare OS `workshop-backend` uses a `BROWSER` binding |
| Current AI OS chat tool loop | Local source: `web/worker.js` `handleChat` + `BOARD_TOOLS`; DSH Host `server/apiApp.ts` |

The current AI OS does **not** use Workers AI, AI Gateway, Agents SDK, Browser Run, R2 or Durable Objects in `aios-desktop`. Those are options for the shared API or for the Cloudflare OS Gadget integration; they are not current bindings. The current chat is DeepSeek on the web and Gemini/Harness on DSH. Any move to AI Gateway/Agents should be a separate, explicitly tested change.

### 5.4 Identity, Access and certificates

| Need | Cloudflare docs |
|---|---|
| Protect each surface hostname with Access | [Access controls](https://developers.cloudflare.com/cloudflare-one/access-controls/), [Self-hosted public application](https://developers.cloudflare.com/cloudflare-one/access-controls/applications/http-apps/self-hosted-public-app/) |
| Application paths, wildcard hostnames and precedence | [App Paths / wildcards](https://developers.cloudflare.com/cloudflare-one/access-controls/policies/app-paths/) |
| Second-level subdomains and wildcard certificate coverage | [Policies FAQ — second-level subdomain](https://developers.cloudflare.com/cloudflare-one/faq/policies-faq/); [Advanced Certificate Manager — wildcard coverage](https://developers.cloudflare.com/ssl/edge-certificates/advanced-certificate-manager/) |
| Multi-hostname Access cookies / eager redirect | [Eager redirect cookie setting](https://developers.cloudflare.com/changelog/post/2026-08-03-eager-redirect-cookie-setting/) |
| Service tokens for non-browser clients | [Service tokens](https://developers.cloudflare.com/cloudflare-one/access-controls/service-credentials/service-tokens/index.md) |
| Access application authentication/cookies | [Self-hosted app docs](https://developers.cloudflare.com/cloudflare-one/access-controls/applications/http-apps/self-hosted-public-app/) |
| Current AI OS identity behavior | Local source: `web/worker.js` `identityFrom`; `web/AGENTS.md`; `web/wrangler.jsonc`; T-709 Access policy update |

**Key findings for this design:**

- Access App Paths supports wildcards; a self-hosted application can list multiple `destinations` and has one policy set. One app can cover home + surfaces when the policy set is identical; use separate apps with reusable policies when rules differ. The exact API shape is in `AI-OS-CLOUDFLARE-API-INDEX.md` §3. The current hostnames can be covered by a new/expanded Access app, but the available credential lacks Access:Edit.
- Workers Custom Domains create DNS/certificates for the exact hostname. Universal SSL covers the apex and first-level subdomains; deeper/route-based subdomains may need Total TLS/Advanced Certificate Manager. First-level hostnames are recommended; verify the generated certificate for any nested name before cutover.
- The current Worker trusts `Cf-Access-Authenticated-User-Email` (and reads the JWT header) in the Access-protected path. The target should keep Access as the identity boundary and validate the Access JWT/session as documented; never add a bypass or accept a caller-supplied email header outside Access. The current implementation is behind Access, but the target should explicitly review JWT validation.
- Access identity does **not** propagate through service bindings. Surface Workers must derive identity from hostname-level Access and forward it explicitly (preferred: a verified token); `aios-api` must enforce auth on every call. Worker-level Access does not support WebSockets; use hostname-based Access for WebSocket chat.

### 5.5 Cloudflare OS / gadgets / gatekeepers reference

- [Cloudflare OS README](cloudflare-os/README.md): gadget/blueprint/gatekeeper model, Durable Objects, dynamic workers, facets; gatekeeper approvals.
- [Cloudflare OS AGENTS](cloudflare-os/AGENTS.md): kernel/frontend/gatekeeper package boundaries; `workshop-backend` is the kernel; gatekeepers are separate Workers; no second custom sandbox.
- Live account: `cloudflare-os` + `cloudflare-os-*` gatekeepers + `workshop-backend` bindings observed through the Cloudflare API on 2026-12-24.
- The AI OS's current Google connect URL: `https://cloudflare-os-custom-gatekeeper.[account].workers.dev/google/connect` (`AI-OS-SHELL/src/App.tsx:95`).

### 5.6 DSH / PC installation reference

- Local `AI-OS-SHELL/docs/DETAIL.md`: install `plugin_manager action=install_bundle target=[local]\AI-OS-SHELL`; reload; open **AI OS Desktop** in the sidebar; Host routes under `/aios-shell/api`; Developer Lab routes; browser strategy.
- Local `AI-OS-SHELL/AGENTS.md`, `web/AGENTS.md`, `src/AGENTS.md`: current source rules, routes, verification commands.
- DSH plugin/bundle conventions: installed `dsh-doc` skill (loaded in this session); `plugin_manager` install; no hand-edit profile; `dsh://open` protocol behavior from prior host verification.
- The PC installation page is new and unbuilt; DSH's custom protocol only opens/focuses the Harness window; it does not currently deep-link to the AI OS panel.

---

## 6. Proposed installation package and workflow

This is the Phase 2 outline; no package has been created or deployed in this task.

1. **Repository and baseline**
   - Create or attach the AI OS Shell repo (the current `[local]\AI-OS-SHELL` has no git). Use the agreed multi-repo child; if the owner wants it inside `AI-OS-Harness`, decide the package layout; otherwise create a versioned AI OS Shell repo. Register it in `pm_repo`.
   - Tag the current source baseline against the live `aios-desktop` version `cfbfd89c` (and the DSH plugin `0.1.0`). Record the current Worker custom domains and Access app.
   - Add README/install docs; no secrets; `.env.example` with names only.
2. **Shared code/packages**
   - Keep the existing React app as the product base, but **restore and vendor the supplied Shell UI Kit as the shared UI package** (`uiShellSpec.ts`, `uiShellTokens.ts`, `themeEngine.ts`, `ShellDrawersAndCanvas`, `DesignSettingsOverlay`, `DeveloperLabSpecView`, `CentralizedMemoryOverlay`, `WatchdogCommandOverlay`, developer spec and templates); the current tree lacks these files. Merge the kit's reference `App.tsx` with current PM/DSH/browser features; add the kit to repo required reading/AGENTS; use the G1-UI gate. Add a shared `packages/chat` layer and a shared API contract. Split surface entry points (`home`, `projects`, `planner`, `browser`, `apps`) rather than forking the UI.
   - Use the existing `web/worker.js` API as the starting **`aios-api` read/control** contract: add `/api/home`, `/api/apps` and `/api/devlab/*` web routes; preserve `/api/pm/*`, `/api/board/*`, `/api/tts`, `/api/asr`, `/api/me`, `/api/health`. **Superseded 2026-12-24:** do not carry `/api/chat` or a `route_surface` tool forward as an AI OS authority — chat and intent belong to the canonical Cloudflare OS Workshop chat (D1). The web/DSH provider difference is therefore a fact to document, not a parity gap to close by building a third stack.
   - Build the DSH plugin (`host.js` + `client.js`) from the same source; do not hand-edit generated files.
   - **Add the structured-app foundation:** define the NULL app settings contract/schema and validation; key the template reference to the existing appbuilder catalog (41 templates; do not invent a duplicate template catalog); wire the existing `shared/runbookGate.ts`/`nodeGate.ts` claim/evidence/gate and structured-node semantics into the Host/Worker/shared API; add structured input/output schemas and the gated node/visibility/resource-envelope contract; validate structured output/acceptance; no free text as the app spec. No per-instance NULL app settings or app registry exists today; add them only through owner-approved migrations. See `AI-OS-STRUCTURED-APP-AND-GATED-EXECUTION-STANDARD.md`.
   - **Add the chat/ingest/knowledge bridge:** the knowledge plane exists as `platform-economics-bi` D1 (owner-confirmed) and is read through `bi_*`; add chat attachment intake → deterministic extraction → Qwen classifier/slicer → BI `source_documents`/`source_passages`/`evidence`/candidate claims/nodes/edges via `ingestion_runs` → scoped retrieval via `bi_*`/approved search, with PM state from PM APIs and a bounded context contract. Do not build a second knowledge graph. No local Qwen worker/attachment pipeline exists; pin runtime, schema, ACL, evaluation and the AI OS Worker→BI D1 access path (bind/service/API). See `AI-OS-CHAT-INGEST-AND-KNOWLEDGE-ROUTING-STANDARD.md`.
3. **Per-surface Worker configs**
   - One `wrangler.jsonc` per surface Worker; `ASSETS` binding; custom domain; service binding to `aios-api`; `run_worker_first: ["/api/*"]` only if the surface has its own routes; otherwise pure static assets; `compatibility_date`; no secrets in vars.
   - Shared API Worker config with D1 bindings (existing `BOARD_DB`/FINDINGS; new app registry binding if approved); service bindings; optional Browser Run/AI Gateway/Workers AI only when explicitly added; logs/traces.
   - D1 migrations for the app registry (if Option A) and any new index; host-only/owner approvals; no duplicate Projects table. D1 migrations must be reversible and recorded in the runbook.
   - Access applications and hostname list; custom domains; certificate plan (first-level names or advanced cert); owner/Watchdog route for Access and Zone routes; token permission matrix. Do not use broad tokens.
   - Cloudflare execution binding plan for Durable Objects/Queues/Workflows/Containers/AI Gateway/Zero Trust and reuse of Cloudflare OS where appropriate; identify what is bound vs proposed. The AI OS Worker currently has no DO/Queues/Workflows/Containers/AI Gateway. The progress envelope, dynamic resource allocator and Pingora gateway are proposed; any Pingora adoption includes the three-configuration benchmark and owner approval. Do not duplicate execution infrastructure or report proposed pieces as built.
4. **Installation entry**
   - Web home route `/desktop` or `/install` with DSH download/install and bundle instructions; `dsh://open` tile; honest fallback (no silent auto-install).
   - DSH bundle packaging/publishing instructions; `plugin_manager` install; local profile verification.
   - A versioned `Desktop and App Runbook` in the Runbook Console (Host-only creation; current agent cannot create DB runbooks). The local draft in `runbook-aios-desktop-and-app.md` is the base.
5. **Workflow gates**
   - G0 Owner review of this research doc, API index, Shell UI Kit standard, structured-app/Gated Node standard, chat/ingest standard and decision log.
   - G1 Installation package/source control gate (repo, baseline, package, kit files/hashes, tests, D1/Access plan, structured-app foundation plan, knowledge bridge plan).
   - G1-UI Shell UI Kit gate: kit vendored, manifests, shell components, footer, settings/developer/memory/watchdog surfaces, tokens/theme engine, no custom shell; required before any surface gate.
   - G1-APP Structured-app gate: NULL app settings contract/template + validation, appbuilder template link, structured input/output schemas, gated node/visibility/resource-envelope contract, gate wiring, structured-output acceptance; no free text as app spec; proposed progress/allocator/Pingora marked as such; required before any surface gate.
   - G1-K Chat/knowledge bridge gate: attachment ingest/extract/Qwen-classify/BI-D1 mapping/retrieval/context-budget contract; knowledge plane is BI Platform Economics D1; no duplicate graph; no Qwen/index claimed built; evaluation; required before any surface gate.
   - G2 Shared API/Access gate; G3 Home gateway; G4 Projects; G5 Planner; G6 Browser; G7 Apps; G8 PC entry; G9 independent review + owner acceptance. The runbook draft specifies evidence per gate.
   - Every gate requires the live Worker version, Access protection, identity, data read, chat/intent behavior, links, tests, kit/manifest/token evidence, structured-app/gate evidence, knowledge-bridge evidence (where applicable), and no-secret evidence. No self-approval; owner accepts.

---

## 7. Open decisions and unresolved gaps

1. **Hostname pattern:** first-level `projects.[owner-domain]`/`apps.[owner-domain]`/`planner.[owner-domain]`/`browser.[owner-domain]` (recommended; avoids second-level cert) vs nested `*.aios.[owner-domain]` (needs advanced cert and Access wildcard plan). The current `aios.[owner-domain]` home remains; the current `os.[alt-domain]` alias must be kept/redirected/retired.
2. **"PROJECT DETAIL" URL:** the current `aios-desktop.[account].workers.dev` is the same Worker as `aios.[owner-domain]`; after splitting, should it remain a legacy alias/API, move to a Projects hostname, or change? The Worker name and workers.dev URL are tied.
3. **"Cloudflare AIOS" in the Apps requirement:** does an app icon load an AI OS surface Worker, a Cloudflare OS gadget, the Cloudflare OS workspace, or an external URL? This decides the app `runtime` model and whether we integrate `workshop-backend`/gatekeepers.
4. **App runtime:** Option A (AI OS app registry first) vs Option B (Cloudflare OS Gadget kernel). Recommendation: A for the core catalog; B as a later integration if the owner wants user-authored apps.
5. **App registry authority:** new D1 vs existing `race-team-findings` D1; who writes/approves app records; how Projects and Apps relate (an app may belong to a project).
6. **Current source/versioning:** `[local]\AI-OS-SHELL` has no git. The repo/installation package and baseline tag must be created before surface splitting; decide repo ownership and publishing route.
7. **Web parity:** Planner/Browser/Governance endpoints exist on DSH Host but not in the web Worker; decide whether the web surfaces reuse DSH-only routes, add web API routes, or centralize them in `aios-api`. The current screenshots of those screens are not proof of web availability.
8. **Browser surface:** web iframe limitation vs DSH native webview vs Browser Run/remote browser; decide what "Web Browser" means on web and PC. No claim that Browser Run gives an interactive browser unless tested.
9. **Watchdog scope/authority:** the home/surfaces currently show read-only posture; the owner wants pause/steer/create project, messaging, tokens and system identity. Define the Watchdog API/action approval flow and which actions are exposed in the home chat; do not merge with Gatekeeper plumbing.
10. **Access and permissions:** current credentials cannot read/manage all Access/Zone route settings (T-707); the owner/Watchdog route or scoped token must be arranged. Choose one Access application with multiple hostnames vs per-surface applications; verify wildcard/cert coverage.
11. **PC install page:** what artifact/repo is the public install source for DSH and the AI OS bundle; how to package `@local/dsh-aios-shell-studio`; `dsh://open` only focuses the Harness, no AI OS panel deep link; define the fallback and honesty.
12. **Home data/load:** define the lean `/api/home` payload and query; avoid loading the ~275 KB bootstrap on home; list pagination at 10; no mock fallback.
13. **Chat/session persistence:** decide whether chat history persists across surface navigation; current web chat is stateless; use D1/Durable Object only with a concrete requirement.
14. **Access policy drift:** owner states primary identity `owner@[owner-domain]`; the source says one allowed email, admin env lists three (including the owner), T-709 records an update to three, and an Access API read returned an empty list; verify the live Access policy before adding hostnames and decide whether `owner@[account-login-domain]` / `owner@[alias-domain]` remain allowed aliases.
15. **Current source docs vs live:** `AI-OS-SHELL` README/DETAIL describe a local plugin install and current routes; live `aios-desktop` may have been built from the same or a slightly different tree. The source is not versioned; the live version `cfbfd89c` is the only baseline. The deletion of the old `@local/dsh-aios-desktop` plugin vs the new shell studio is also a migration detail (the Windows profile has both entries; the shell studio replaces the old panel).
16. **Shell UI Kit merge:** the supplied kit is mandatory, but the current app's PM/DSH/browser/edition features need to merge with the kit's reference `App.tsx`; decide merge order/ownership and the canonical package path. Which kit features return first (Admin/User drawers, design settings, developer spec, memory/watchdog) and which current custom modes are retired? Reconcile the kit's files with the current tree and correct the `DETAIL.md` source-preservation claim.
17. **Kit backend/API parity:** the kit's reference App reads governance and memory/watchdog state; the current web Worker lacks the devlab/governance routes and the source lacks memory/watchdog APIs. Decide whether the shared API/Host supplies these before the kit surfaces are enabled, or they appear as honest unavailable states. Do not fake the settings/developer/memory/watchdog state to make the shell look complete.
18. **NULL app settings contract:** exact field schema, template-to-instance relationship to the 41-template `appbuilder` catalog, storage, versioning, ownership/write policy and form generation; how it composes the UI `DeveloperUIActionManifest`, `node.schema.json` and `runbookGate` contracts. No per-instance NULL app settings schema/table currently exists.
19. **Gated node runtime and progress/resource allocator:** wire the existing `runbookGate.ts`/`nodeGate.ts` semantics into the Host/Worker (currently found only in scripts/tests); choose DO/SQLite/D1 persistence; define the progress envelope, resource registry/profile, capacity leases, budgets, telemetry feedback and extension of the existing Runbook Console without changing its claim/evidence/gate contract.
20. **Pingora / network enforcement:** adopt or reject a custom Rust Pingora gateway on Cloudflare Containers; the source's configurable Cloudflare Pingora service is unverified; the three-configuration benchmark is required before adoption. Define capability grants (node/tenant/operation/provider/expiry), Container outbound interception, idempotency for queue-delivered writes, the AI OS vs Cloudflare OS binding allocation (DO/Queues/Workflows/Containers/AI Gateway/Zero Trust) and the evidence for zero unauthorized access.
21. **Template/gate integration:** link app instances to the existing `appbuilder` template/research workflows and Runbook Console (12 runbooks; 11 active, one retired); do not duplicate the catalog, gate engine or runbook tables. Define how template research/approval, node-gate validation and app-builder UI are sequenced and who owns the combined flow.
22. **Chat attachment bridge to BI:** the knowledge plane is the existing `platform-economics-bi` D1 (owner-confirmed; nodes/edges/claims/evidence/source docs/passages/ingestion_runs). Decide how chat attachments are ingested into it (schema extension for generic attachments; source_kind; ingestion_runs; candidate vs authoritative), how the AI OS Worker/shared API accesses it (D1 binding, service/API, or board `bi_*` MCP), and what search/retrieval layer (BI queries, D1 FTS, Vectorize/AI Search) is needed. Do not create a second knowledge graph.
23. **Qwen / MoE routing:** pin what “local Qwen” means (Workers AI Qwen model vs self-hosted/local endpoint vs other), model/version/context limit, structured-output support, cost/latency/privacy, MoE router (AI Gateway Auto Router or owner MoE API), provider credentials/refs, budgets/fallback and whether the current MoE baseline (only Auto Router/Workers AI evidenced) can support it. No Qwen worker was found.
24. **Classifier authority/schema:** document/flat type schema, candidate project/goal/task/claim fields with evidence spans and confidence, what requires human/agent approval, how BI evidence status/confidence/citations are set, ACL/sensitivity and deletion/retention; classifier proposals must not become authoritative PM/BI facts without gates.
25. **Context budget and evaluation:** per-turn/per-session retrieval slice/citation/token/character budgets, when to read a document explicitly, compaction policy, and a total-cost/quality cohort comparing current full-context behavior with the new ingest/retrieval path (88% is illustrative and excludes costs). Define retrieval precision/recall, grounding, accepted/return outcomes, latency and zero unauthorized access.

**Recommended defaults for owner decision (not yet approved):** first-level surface hostnames; one Access application with explicit hostnames when the policy set is identical (separate apps only if policies differ); Option A app registry first (A record of each app; integrate Cloudflare OS gadgets as Option B later); first slice **Home + Projects**; `aios-api` shared Worker behind hostname Access; a source repo + installation package before splitting; and a hosted PC installation page that offers an explicit Open in DSH and Install AI OS Desktop rather than claiming automatic PC detection. The default app-registry DB can be the existing `race-team-findings` D1 (new table; Projects remain untouched) unless the Owner decides app product data needs its own D1; either way, do not duplicate Projects. For the structured-app premise, default to a **template + NULL app settings instance + UI manifest + existing node/runbook gate modules**, with the progress allocator and Pingora as separate proposed workstreams; do not adopt Pingora without the benchmark. For chat, default to **BI Platform Economics D1 as the knowledge plane** (no second graph), attachments through a measured ingest/classify/retrieve bridge, PM state from PM APIs, and a bounded context budget; do not adopt local Qwen/MoE claims without a pinned runtime and evaluation.

---

## 8. Evidence index

**Live Cloudflare observations (account [cloudflare-account-id], 2026-12-24):**

- `mcp__cloudflare__whoami`: user `owner@[account-login-domain]`.
- Worker/domains query: account `[owner] (Governance)`; `aios-desktop` custom domains `aios.[owner-domain]`, `os.[alt-domain]`, workers.dev `aios-desktop.[account].workers.dev`; worker list includes `cloudflare-os`, `workshop-backend`, gatekeepers, `race-team-findings`, etc.
- `workers_diagram` for `aios-desktop`: version `cfbfd89c`, bindings `ASSETS`, D1 `BOARD_DB` → `race-team-findings`, service `FINDINGS` → `race-team-findings`, custom domains; Access redirect on fetch.
- `workers_diagram` for `cloudflare-os`: version `9c611787`, `ASSETS`, service bindings to gatekeepers/workshop.
- `workers_diagram` for `workshop-backend`: version `39e9ab9d`, Workers AI, Browser, D1 `DISPOSITION_DB`, KV, R2, LOADER, gatekeeper/error-reporter services.
- D1 table queries: `race-team-findings` has project/goal/task/focus/agents/approval/usage/watchdog_relay/appbuilder tables but no apps table; `glaude-gode-v2-control` has projects/goals/tasks/agents but no apps; `gadgets-disposition-ledger` has no matching app/gadget table; `aios-memory-rules` has memory_rules/memory_changes.
- `web_fetch` of `https://aios.[owner-domain]/` and `https://aios-desktop.[account].workers.dev/` redirects to `https://[team].cloudflareaccess.com` (Access protected).
- **Shell UI kit artifact:** owner zip `ai-os---voice-interface (1).zip`, SHA-256 `66E1BD4620BEB181EF97AD66ED4D85F00A629B93E8197F15B3CE17CA7B977D2F`; preserved at `shell-ui-kit/source/ai-os-voice-interface.zip`; extracted at `shell-ui-kit/ai-os-voice-interface/`. Current `AI-OS-SHELL` missing the kit files listed in §3.9 and `AI-OS-SHELL-UI-KIT-STANDARD.md`; current `src/App.tsx` imports only ProductPreviewModal/DeveloperLabOverlay/ProjectManagerOverlay; current `src/index.css`/`theme.ts` have a scoped partial token adaptation (K-558).
- **Gated Node Containers × Pingora source:** `[downloads]\Gated-Node-Containers-Pingora.txt`, 407 lines, 20,889 bytes, SHA-256 `CAEC3A8B195EFB04BB2BDDEBB89A1E2B1AA124B4E7990B8C0E82C9EC8B4745FF`; preserved at `gated-node-containers/source/Gated-Node-Containers-Pingora.txt`. Current D1 read: 12 runbooks (11 active, one retired); appbuilder 41 templates/3 workflows/11 instructions/2 documents; no per-instance NULL app settings table observed. Current source: `runbookGate.ts`/`nodeGate.ts`/`node.schema.json` are pure modules with demos/tests; import grep found them only in scripts/tests, not `server/`/`web/`. The AI OS Worker has D1/FINDINGS/assets, no Durable Objects/Queues/Workflows/Containers/AI Gateway/Pingora; Cloudflare OS has DO/D1/KV/R2/Workers AI/Browser/LOADER.
- **Chat/ingest source:** `scaling_flash_models.txt` (126 lines, 3,851 bytes, SHA-256 `A7873B8152E2887255F81CCAF6CC131756E3C592D0052B892C996DF9D5E1E994`), preserved at `chat-ingest/source/scaling_flash_models.txt`; five building blocks (meta-prompt/runbook/knowledge graph/deterministic indexing/gated containers); 88% context illustration excludes indexing/retrieval/orchestration/output/retries. The screenshot shows the AI Capabilities Inquiry chat, Uploads and artifacts panel, DeepSeek V4.1 Flash, tokens/cost and admin connection; it is UI context, not proof of classifier/indexing.
- **BI Platform Economics knowledge plane (D1 read):** `platform-economics-bi` (UUID `[bi-d1-uuid]`): 1,133 nodes, 1,835 edges, 177 claims/evidence, 10 source documents, 177 source passages, 2 ingestion runs, 20 rules, 4 verticals, 41 appbuilder template links, 543 template KG attachments; tables include `source_documents`, `source_passages`, `ingestion_runs`, `template_kg_attachments`, `appbuilder_template_links`. No embedding/vector table observed; BI search no-match for Pingora/Gated Node/attachment/context on 2026-12-24; Qwen tool-productivity claim exists. Cloudflare OS chat attachments still inline/compact (`docs/chat-scratch-worktree.md:88-141`); no Qwen worker/attachment-to-BI pipeline found. Owner confirmed this D1 is the knowledge plane.

**Local source evidence:**

- `[local]\AI-OS-SHELL\shared\runbookGate.ts`: Runbook Console 3D gate system (`rb_repo_review v1.2.0`), claim/evidence/gate, DAG, tool allowlist, budgets, stale/clawback; `shared\nodeGate.ts` + `shared\node.schema.json`: structured node, free text never a node, gated skills/velocity; demos/tests. Not imported by `server/`/`web/` in the 2026-12-24 grep.
- `[local]\AI-OS-SHELL\AGENTS.md`: current source architecture, web/DSH runtime split, routes, verification commands, no invented data, no secrets.
- `[local]\AI-OS-SHELL\web\AGENTS.md`: Web Worker identity from Access, route table, `/api/chat` DeepSeek tool loop, missing `/api/devlab`; same-account workers.dev error 1042 → service binding; secrets names.
- `[local]\AI-OS-SHELL\web\wrangler.jsonc`: `aios-desktop`, D1 `BOARD_DB`, `FINDINGS` service, `ASSETS` from `../dist`, API-first routing, SPA fallback, admin emails.
- `[local]\AI-OS-SHELL\src\App.tsx`: `AppMode` union (`:79`), default `voice` (`:970`), desktop icons Projects/Developer/Apps (`:1600-1705`), `WorkspaceAppsOverlay` hardcoded Google apps (`:97-...`), Google connect gatekeeper URL (`:95`), phrase intent triggers and Watchdog header.
- `[local]\AI-OS-SHELL\src\AGENTS.md`: UI mode map, overlay/footer rules, current PM roster/workspace/Developer Lab behavior.
- `[local]\AI-OS-SHELL\docs\DETAIL.md`: DSH plugin install/run, main routes, Developer Lab browser behavior (DSH native webview vs web iframe), known limits.
- `[local]\AI-OS-SHELL\package.json`: `@local/dsh-aios-shell-studio@0.1.0`, `dsh` bundle/client metadata, build/test scripts.
- `[local]\AI-OS-SHELL` has no `.git` directory (checked 2026-12-24).
- `[local]/Harness\AI-OS-CLOUDFLARE\cloudflare-os\README.md`: Gadgets/Gatekeepers/Durable Objects/Dynamic Workers/facets and office-suite model.
- `[local]/Harness\AI-OS-CLOUDFLARE\cloudflare-os\AGENTS.md`: kernel/frontend/gatekeeper boundaries.
- Current Windows DSH profile includes `@local/dsh-aios-shell-studio` (link to `[local]/AI-OS-SHELL`) and the older `@local/dsh-aios-desktop` link; the shell studio is the current source; the older plugin remains a migration detail.

**Documentation consulted (current Cloudflare docs, 2026-12-24):**

- [Workers Static Assets](https://developers.cloudflare.com/workers/static-assets/index.md), [Custom Domains](https://developers.cloudflare.com/workers/configuration/routing/custom-domains/), [Routes and domains](https://developers.cloudflare.com/workers/configuration/routing/), [D1](https://developers.cloudflare.com/d1/get-started/index.md), [R2](https://developers.cloudflare.com/r2/), [Durable Objects](https://developers.cloudflare.com/durable-objects/), [Workers AI](https://developers.cloudflare.com/workers-ai/), [AI Gateway](https://developers.cloudflare.com/ai-gateway/), [Agents SDK](https://developers.cloudflare.com/agents/index.md), [Browser Run](https://developers.cloudflare.com/browser-run/), [Access App Paths](https://developers.cloudflare.com/cloudflare-one/access-controls/policies/app-paths/), [Access policies FAQ](https://developers.cloudflare.com/cloudflare-one/faq/policies-faq/), [Advanced Certificate Manager](https://developers.cloudflare.com/ssl/edge-certificates/advanced-certificate-manager/), [Workers Versions and Deployments](https://developers.cloudflare.com/workers/versions-and-deployments/), [Workers Builds](https://developers.cloudflare.com/workers/ci-cd/builds/), [Containers outbound traffic](https://developers.cloudflare.com/containers/configuration/outbound-traffic/), [Containers security](https://developers.cloudflare.com/sandbox/concepts/security/), [Pingora powers Cloudflare cache (2026-05-04)](https://developers.cloudflare.com/changelog/post/2026-05-04-pingora-powers-cache/).

**Not verified / limitations:**

- The Gated Node Containers/Pingora source's claim that Cloudflare exposes an account-configurable internal Pingora service was not found in the inspected Cloudflare docs; Pingora is verified as Cloudflare's open-source Rust proxy framework and Cloudflare cache uses it. The progress envelope, resource allocator, Pingora gateway, network enforcement and 2.73× benefit are proposed/hypothetical, not built/measured. The existing gate modules are not wired into a runtime, and no NULL app settings instance exists yet. **The supplied source ends at line 407 (§8 "Demand / Customer outcomes"); later sections are not present.**
- No live Access application JSON could be read with this session's credentials (T-707); the source's policy wording and T-709's update may differ from the current live state.
- The live `aios-desktop` source tree may differ from the local working tree; no git baseline exists to prove the exact match. The current Worker version is recorded; a build comparison was not done.
- The source-level conclusion that web `/api/devlab/*` is missing is based on the current `web/worker.js`; the live Worker version may have a different build than the folder. It should be rechecked at the start of the implementation phase.
- Rendered UI, Access login flow, and PC DSH plugin on this machine were not re-run in this research task; the owner's screenshots and the source docs were used as UI evidence. No deployment was performed.
