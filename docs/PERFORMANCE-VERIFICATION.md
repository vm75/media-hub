# Catalog performance verification

Status: **implementation in progress; manual qualification not requested yet.**

Starting revision: `dd958b88859df80fd1f0e94107b4677648d14aa4` on `a5.6`. The [implementation plan](PERFORMANCE-IMPLEMENTATION.md) remains authoritative for scope and delivery gates.

## Landed work

- Page-scoped resume progress and canonical series season counts.
- Immediate cached reads and cancellation through browser/Android transport.
- Compact title index and revision-checked item batches, with profile, kind, category, ordering and parental visibility checks. Whole index cap: 10,000 entries; batches: 200 IDs.
- Shared movie/series virtual grid and list, local title filtering, visible-window hydration and logical keyboard navigation. Existing paged fallback remains for old servers and oversized indexes.
- Scoped refresh admission/status/withdrawal, deduplicated provider flights and priority promotion at page boundaries, retaining single-request portal concurrency.
- Schema v25 durable scan checkpoints, boundary revalidation on resume, cold VOD publication, warm staging and atomic reconciliation. Withhold live channels from locked profiles when protected-category coverage is unknown.
- FTS5 trigram title search for eligible literal queries, retaining metadata and short/non-ASCII substring matching.
- Regression coverage for 6,000 titles, last-title search, batch ordering/authorization, cold/warm scan publication, migrations, and conflicting provider identities.

## Automated evidence

At revision `67223382329720e6c53bf70a4021ef320ff74621`, [A2 CI](https://github.com/vm75/media-hub/actions/runs/49714198664) compiled all Rust crates. Core: 23 passed, 1 ignored (FFmpeg). Library: 40 passed including new large-catalog and scan tests. Provider unit tests: 5 passed. Provider protocol tests: 9 passed, 1 failed because a formerly accepted identical overlapping row was rejected. Revision `5c516ffc208382727023c81ee6641dc4561e5ba8` corrects this by preserving identical overlaps and rejecting conflicting records. A follow-up protocol test covers the conflict. Subsequent CI results must be checked before qualification.

Local checkout/build unavailable (GitHub DNS resolution failed in the execution environment); no live portal, physical TV, latency or memory measurements have been performed.

## Outstanding required work

- Deterministic end-to-end large/fault fixture and baseline timings; measured query plans, count contention and byte/memory budgets.
- Persisted provenance for legacy multi-entry accounts, including safe isolation of existing records across provider replacement; current generation guard prevents late scan commits but does not solve ambiguous historical records.
- Fine-grained catalog event invalidation and progress-only updates, complete viewport/focus regression coverage, bounded rendering for Live TV, catch-up, favorites and search, and windowing for oversized indexes.
- Full queue withdrawal/cancellation, startup/maintenance dispatcher and retry/cooldown policy; durable recovery/fault and mixed-workload tests.
- Browser, Android TV, upgrade/rollback, MCP and security qualification.

Optional native portal search and parallel portal requests remain gated on serial qualification, provider evidence and explicit authorization. No live probes, concurrency increase, release, or performance acceptance claim has been made.
