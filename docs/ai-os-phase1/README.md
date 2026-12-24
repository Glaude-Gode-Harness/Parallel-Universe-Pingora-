# AI OS Phase 1 — architecture notes

Working notes, 2026-12-24. **Docs only:** this branch changes no code, no configuration and no build.

## What's here

| File | What it is |
| --- | --- |
| [`AI-OS-PHASE1-DECISIONS.md`](AI-OS-PHASE1-DECISIONS.md) | The decision sheet: 5 decided, 5 open, 7 blocking gates, and what each workstream may assume. **Start here.** |
| [`AI-OS-PHASE1-SYSTEM-MAP.md`](AI-OS-PHASE1-SYSTEM-MAP.md) | The authority for chat and container orchestration: canonical chat → MCP → runbooks → workers → gateway → structured output. |
| [`AI-OS-DESKTOP-HOME-ARCHITECTURE.md`](AI-OS-DESKTOP-HOME-ARCHITECTURE.md) | The surface/desktop architecture and the evidence record behind it (598-line research draft, with a canonical reconciliation at the top). |
| [`sources/`](sources/) | The two supplied source documents these notes derive from. |

Read them in the order above. The decision sheet governs where it conflicts with the other two; the desktop document carries a reconciliation header saying the same thing.

## Scope, stated plainly

These describe a **proposed** system. Nothing in them is deployed, and no claim in them is measured:

- The 88% context-consumption figure and the 2.73× parallel-execution figure are **illustrative arithmetic**, not benchmarks. Both exclude the costs the architecture adds.
- Pingora adoption is **undecided**, pending a three-configuration benchmark against direct integrations.
- The gated-node runtime, progress envelope and resource allocator are **proposed**, not built. The claim/evidence/gate modules exist as pure code and are not wired into a runtime.
- The knowledge plane exists; the retrieval index that the chat design depends on **does not**.

## Publication note

This copy has tenant identifiers redacted — Cloudflare account IDs, D1 database UUIDs, hostnames, email addresses and local filesystem paths. Internal service names are retained because the documents are unintelligible without them, and they are not actionable without the account identifiers.

The authoritative, unredacted copies live in the private workspace, along with companion standards that are referenced by name here but not included in this branch:

- `AI-OS-SHELL-UI-KIT-STANDARD.md`
- `AI-OS-STRUCTURED-APP-AND-GATED-EXECUTION-STANDARD.md`
- `AI-OS-CHAT-INGEST-AND-KNOWLEDGE-ROUTING-STANDARD.md`
- `AI-OS-CLOUDFLARE-API-INDEX.md`
- `runbook-aios-desktop-and-app.md`

## Status

**Converging, not converged.** Five open decisions and three blocking facts remain, and two of them — the Access policy read and the board source of truth — need the owner/Host route rather than a code change. The last section of the decision sheet lists them.
