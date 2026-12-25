# Container ↔ MCP boundary — thin structured contract (proposal)

**Status:** defined in this lane, **not implemented**. No production D1, MCP server, Worker or
container deploy is changed by this document. The `container_invoke` handler belongs in an existing
MCP server (see §4), which is outside the `container-engine` write scope.

**Rule from the map:** MCP is the communication boundary with the container and its elements —
structured data in and out, and the place where structure and gates are validated. Raw
`/v1/responses` is the internal network plane and is **not** the product contract. Do not add a
second MCP server, a second validator, a second gate engine, or a `laps` table.

## 1. What exists today (verified)

| Piece | State | Evidence |
| --- | --- | --- |
| MCP transport + tool registry | ✅ exists (not deployed) | `repo-research-mcp`: stateless MCP JSON-RPC 2.0 at `/mcp` (protocol `2025-06-18`), `tools/list` + `tools/call`; `src/index.ts`, `src/tools.ts`. Tools: `step_open`, `step_get`, `step_list`, `node_complete`, `node_block`, `evidence_add`, `evidence_reresolve`, `known_fact_resolve`, `measurement_record`, `output_submit`. |
| Board/findings MCP tools | ✅ exists | `runbook_list` / `runbook_get`, `payload_get` / `payload_post` / `payload_missing` / `payload_healthcheck`, `planning_*`, `role_*`, `profile_*`, findings/BI tools. Live reads in this lane returned `rb/research-lap` rev 2 and `rb/delivery-lap` rev 3 and `project_payload` `ply_c23e0aca…` (T-803). |
| Runbook steps / gates / endpoints | ✅ exists in `race-team-findings` D1 | `runbooks`, `runbook_steps` (ordered, `plugin`, `action`, `gateKey`, `endpointKey`), `runbook_gates` (`criteria`, `outputSchema`, `onFail`), `runbook_endpoints` (`key`, `transport`, `url`, `authRef`, `tools`), `runbook_parameters`. Example: `rb/research-lap` G0 `handoff_review@1` … G5 `accepted_research@1`; `rb/delivery-lap` G1 `build_evidence@1` … G5 `owner_acceptance@1`. |
| Lap 0 resource record | ✅ exists | `project_payload` phase `0` = `{ "resources": [...] }`; `payload_get` / `payload_missing` / `payload_healthcheck`. T-803 phase 0 is a list of resource strings (`repo …`, `PM API …`, `BI D1 …`). |
| Receipts / evidence | ✅ exists | `receipt_reference` (envelope/step/request/execution/digest/result) and `planning_artifact_submit` evidence rows; `repo-research-mcp` `output_submit` returns DB-observed receipts (`outputs`, `evidence` resolve status). |
| Container network plane | 🟡 built + locally verified, not deployed | `pingora-aios-gateway`: `/v1/responses`, `/v1/files`, `/v1/vector_stores`, `/health`; server-side `OPENAI_API_KEY`; caller auth/cookie/proxy-auth/token stripped; Host override; path allowlist; SSE streaming; mock-upstream e2e test. Cloudflare wrapper: single DO `aios-gateway`, `x-aios-gateway-token`, `enableInternet:false` + `api.openai.com` HTTPS intercept. |
| Container MCP tool | ❌ missing | No MCP tool invokes the container. No `runbook_endpoints` row for the gateway. |

**Board drift warning:** the DSH board and production `race-team-findings` D1 are not the same
records (map §3.1). The implementing lane must pin which D1/MCP deployment serves the runbook and
`project_payload` records before adding the tool or the endpoint row.

## 2. What is needed (and where it does not belong)

Needed:

1. **One MCP tool, `container_invoke`, on the existing MCP server that already serves
   `runbook_*`, `payload_*` and `planning_*`** — i.e. the findings/board MCP server whose D1 holds
   `runbooks`, `runbook_steps`, `runbook_gates`, `runbook_endpoints`, `project_payload` and
   `receipt_reference`. It is the only component with both the D1 records needed for validation and
   the reachability to call the Worker. Tool input/output schemas:
   [`contracts/container-invoke.input.schema.json`](../contracts/container-invoke.input.schema.json)
   and [`contracts/container-invoke.output.schema.json`](../contracts/container-invoke.output.schema.json).
2. **One additive `runbook_endpoints` row** (no schema change) registering the gateway as the
   container endpoint, e.g.:

   | Column | Value |
   | --- | --- |
   | `key` | `pingora` |
   | `name` | `Pingora AI OS gateway (Cloudflare Container)` |
   | `transport` | `streamable-http` |
   | `url` | `<aios-pingora-gateway Worker base URL>` (owner/Host deploy output) |
   | `authRef` | `AIOS_GATEWAY_CLIENT_TOKEN` |
   | `tools` | `["container_invoke"]` |
   | `required` | `true` |

   The URL is read from this row, never from the caller — the tool must not accept a caller-supplied
   URL (SSRF guard).
3. **One secret on the MCP server**: `AIOS_GATEWAY_CLIENT_TOKEN` (same value as the Worker secret).
   The MCP server sends it as `x-aios-gateway-token`; the Worker and the container both check it.
   `OPENAI_API_KEY` stays only in the container's runtime env.
4. **One resource token in Lap 0**: the `project_payload` phase 0 `resources` list for the
   task/goal includes `container:pingora-aios-gateway`. The tool refuses with `missing_resources`
   when it is absent, naming the missing item(s). Reuses `project_payload`; no new lap table.
5. **A handler** (in the existing MCP server) that: validates the envelope against the input
   schema → resolves runbook/step/endpoint from D1 → checks Lap 0 resource → calls the Worker's
   `/v1/responses` internally with `x-aios-gateway-token` → parses the structured model output →
   validates it against the step's existing `runbook_gates.outputSchema` → returns the structured
   result; the existing step then records it with `output_submit` / `planning_artifact_submit` /
   `classify_finding` / `receipt_reference` as it already does.

Explicitly **not** in scope:

- No MCP JSON-RPC server, tool registry or schema validator inside the Rust gateway. That would
  duplicate the existing MCP server and validator and would require D1/runbook access in the
  container. The container stays the network plane; **all structure validation stays at the MCP
  boundary** (lead directive).
- No raw `/v1/responses` passthrough in `container_invoke` (no `body`/`headers`/`url` fields, no
  caller `model` passthrough beyond an allowlisted id). The handler composes the OpenAI Responses
  request internally from `input`, `instruction` and the step's output schema.
- No new gate engine or verdict. `container_invoke` returns structured output + a receipt
  reference; gate pass/fail and independent review stay with the existing runbook steps/gates
  (G0–G5; independent review is G5, not G4; the author never records the verdict).
- No new tables: `runbook_endpoints`, `project_payload`, `runbook_gates.outputSchema`,
  `receipt_reference` and `planning_artifact_*` are reused.
- No secret in prompts, logs, receipts or tool results. Receipts store the structured
  input/output digest and references, not the prompt, caller headers or either secret.

## 3. Tool contract (`container_invoke`)

### Request (MCP tool arguments)

| Field | Required | Meaning |
| --- | --- | --- |
| `runbookId` | yes | Existing `runbooks.id`, e.g. `rb/research-lap`. |
| `stepKey` | yes | Existing `runbook_steps.key` of the step making the model call, e.g. `G3` or `G4`. |
| `callId` | yes | Caller-generated idempotency key, unique per step. Same `callId` + same input digest returns the recorded result; same `callId` + different digest → `idempotency_conflict`. |
| `input` | yes | Structured input object for this call (not a bare prompt string). Shape is the step's input contract (existing handoff / `runbook_parameters` / `research_findings@1` pieces); the tool rejects non-objects and unknown top-level fields. |
| `payloadId` / `taskId` | one, or resolved from the step's task | Existing `project_payload` / board task used for the Lap 0 resource check (`payload_get`). |
| `instruction` | no | Bounded task instruction (≤2000 chars) for the model call; not the contract and never a substitute for `input`. |
| `model` | no | Allowlisted model id only; default from the MCP server's config. The OpenAI key and org remain the owner's (single-tenant). |
| `capabilities` | no | Requested tools/capabilities; must be a subset of the step's existing `runbook_steps.plugin` grant and the endpoint's declared tools. Unknown/extra capability → `invalid_input`. |
| `maxOutputTokens` | no | Positive integer bound. |

### Response

Success (`ok: true`): `callId`, `runbookId`, `stepKey`, `outputSchema` (from
`runbook_gates.outputSchema`), `output` (validated against that schema at the MCP boundary),
`receipt.endpointKey`, `receipt.transport`, `receipt.status`, `receipt.latencyMs`, `receipt.at`,
and an optional subject reference to the existing receipt/artifact row.

Error (`ok: false`): `error.code` ∈ `unknown_runbook`, `unknown_step`, `endpoint_not_container`,
`missing_resources` (with `missingResources`), `invalid_input`, `idempotency_conflict`,
`upstream_unavailable` (container/Worker 5xx such as the wrapper's generic 503), `invalid_output`.
Messages are short and never include secrets, tokens, raw upstream bodies or stack traces.

### Validation boundary (all at the MCP server)

1. Envelope: input schema (`additionalProperties: false`), `input` is a JSON object.
2. Runbook/step: `runbook_get` → runbook active, step exists and active, has `gateKey` and
   `endpointKey`.
3. Endpoint: the step's `endpointKey` resolves to the `pingora` row; the URL comes from D1. A step
   pointing at `findings` or `local` may not invoke the container through this tool.
4. Lap 0: `project_payload` exists and phase 0 `resources` includes
   `container:pingora-aios-gateway`; `payload_missing` must not list required Lap 0 fields.
5. Capability grant: `capabilities ⊆ step.plugin` (existing runbook grant).
6. Output: the parsed model output is validated against the step's existing
   `runbook_gates.outputSchema` (reuse the existing schema/validator; do not write a second one).
   Failure → `invalid_output`, no artifact/receipt is recorded.
7. Receipt: recorded through the existing evidence/receipt path, not a new store.

The Rust gateway is not asked to validate any of this. It only enforces the network-plane rules
(path allowlist, caller-credential stripping, server-side key, Host/SNI, egress allowlist in the
wrapper) and returns the OpenAI response.

## 4. How a runbook step uses it (reusing existing steps — no new worker set)

| Owner worker | Existing runbook step | How `container_invoke` fits |
| --- | --- | --- |
| Researcher | `rb/research-lap` G1–G3 (scope, capture, extract/verify) | Local tools still discover/capture sources; at G3 the structured extraction call can be `container_invoke` with `input` = captured sources + subquestions and the step's `findings_verified@1` output schema. Evidence still goes through `evidence_add` / `evidence_reresolve`; `output_submit` records the step. |
| Classifier | `rb/research-lap` G4 “Classify and package” | `list_domains` / `classify_finding` / `bash` stay the tools; `container_invoke` can supply the classification call with verified findings and the `research_findings@1` schema; `add_finding` / `planning_artifact_submit` still record the artifact. |
| Validator | `rb/research-lap` G0/G5 + independent review | G5 is the independent reviewer; the reviewer is a separate agent and does **not** use `container_invoke` to self-approve. Verdicts stay with the existing planning/gate-result tools. |
| Coding Agent / Tester / Publisher | `rb/delivery-lap` G1/G2/G4/G5 | Not model-call steps in Phase 1; `container_invoke` is not needed for the build/test/release gates. |

The runbook steps remain ordered and gated exactly as they are; `container_invoke` is a tool used
*inside* a step, not a new lap runner and not a replacement for `step_open` / `output_submit`.

## 5. Example

Request (MCP `tools/call`):

```json
{
  "name": "container_invoke",
  "arguments": {
    "runbookId": "rb/research-lap",
    "stepKey": "G4",
    "callId": "rb-research-lap-G4-20261224-01",
    "payloadId": "ply_c23e0aca-3c7e-40d0-99eb-690fd1bfb455",
    "input": {
      "question": "Which gateway paths and credentials are exposed?",
      "findings": [
        { "id": "gw-001", "title": "…", "rule": "…", "evidence": [ { "url": "…", "quote": "…", "location": "…" } ] }
      ]
    },
    "instruction": "Classify each finding and return the research_findings@1 document.",
    "capabilities": ["list_domains", "classify_finding"]
  }
}
```

Response (truncated):

```json
{
  "ok": true,
  "callId": "rb-research-lap-G4-20261224-01",
  "runbookId": "rb/research-lap",
  "stepKey": "G4",
  "outputSchema": "research_findings@1",
  "output": { "schema": "research_findings@1", "system": "…", "findings": [] },
  "receipt": {
    "endpointKey": "pingora",
    "transport": "streamable-http",
    "status": 200,
    "latencyMs": 1840,
    "at": "2026-12-24T22:00:00Z",
    "receiptRef": "existing receipt_reference / planning artifact ref"
  }
}
```

## 6. Implementation checklist for the owning lane

1. Confirm the authoritative MCP server + D1 (board drift) that hosts `runbook_*` / `payload_*` /
   `planning_*`; add `container_invoke` there.
2. Add the `pingora` endpoint row to `runbook_endpoints` and add `container_invoke` to the relevant
   step plugin strings / endpoint `tools` (e.g. `rb/research-lap` G3/G4) only after owner approval.
3. Set `AIOS_GATEWAY_CLIENT_TOKEN` as a secret on the MCP server; keep `OPENAI_API_KEY` only in the
   container env.
4. Implement the handler per §3–§4, reusing the existing schema/validator and receipt path.
5. Probe: unknown runbook/step; non-container endpoint; Lap 0 missing `container:pingora-aios-gateway`;
   invalid input; invalid output; Worker 503; same `callId` replay; secret-redaction of logs and
   receipts. Then a real runbook step call through MCP to the deployed Worker.

**Not done in this lane:** items 1–5 (outside `pingora-aios-gateway/**`), and the live deploy that
would make the Worker URL real. No `container_invoke` handler, runbook row or D1 write is claimed.
