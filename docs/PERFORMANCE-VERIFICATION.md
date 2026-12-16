# Catalog performance verification

Status: **implementation in progress; latest CI qualification pending.**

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

- Dedicated count reader, scoped catalog events, cached index retention for non-ordering watch changes, bounded rich-row rendering for Live TV/Catch-up/Favorites/Search/History, and paginated search/favorites.
- Direct bounded offset pages for oversized indexes (no replay from offset zero; distinct from continuous virtual scrolling).
- Page-boundary withdrawal, retry cooldowns, separate category discovery freshness and periodic expired staging cleanup (schema v26).
- Provider-specific physical catalog/profile namespaces behind logical client profiles, persisted legacy ownership and generation guards (schema v27). Ambiguous legacy multi-provider records remain on disk but are not automatically assigned to a provider. Single-owner records retain their existing namespace.

## Automated evidence

At revision `67223382329720e6c53bf70a4021ef320ff74621`, [A2 CI](https://github.com/vm75/media-hub/actions/runs/49714198664) compiled all Rust crates. Core: 23 passed, 1 ignored (FFmpeg). Library: 40 passed including new large-catalog and scan tests. Provider unit tests: 5 passed. Provider protocol tests: 9 passed, 1 failed because a formerly accepted identical overlapping row was rejected. Revision `5c516ffc208382727023c81ee6641dc4561e5ba8` corrects this by preserving identical overlaps and rejecting conflicting records. A follow-up protocol test covers the conflict. Subsequent CI results must be checked before qualification.

Local checkout/build unavailable (GitHub DNS resolution failed in the execution environment); no live portal, physical TV, latency or memory measurements have been performed.

The A2 server and container workflows passed at `eddc5fa243d833c51f79aedc8ec393b3801da122`; browser tests passed 19 of 20 (live category-selection restoration failed). After namespace changes, the Rust suite compiled and passed 43 of 44 server tests; the remaining test detected invalidation of an existing playback lease on stream-limit change. A subsequent fix preserves same-provider leases. New scoped-cache and namespace tests are committed; the final combined CI results must be checked.

## Outstanding required work

- Deterministic end-to-end large/fault fixture and baseline timings; measured query plans, count contention and byte/memory budgets.
- End-to-end provider switch and restart verification, including repeated A→B→A, and an operator recovery/import path for ambiguous historical data.
- Complete viewport/focus regression coverage, continuous virtualization of oversized indexes (currently bounded offset pages), and verification of progress-only visible-card refreshes.
- Durable recovery/fault and mixed-workload tests.
- Browser, Android TV, upgrade/rollback, MCP and security qualification.

Optional native portal search and parallel portal requests remain gated on serial qualification, provider evidence and explicit authorization. No live probes, concurrency increase, release, or performance acceptance claim has been made.

## Additional synthetic coverage

- `make test-performance` runs deterministic server tests for the 6,000-movie / 50,000-title workload, a held provider page, restart-safe checkpoints, failed final-page reconciliation and colliding provider IDs. The large fixture emits 50 warm search timings and compact response bytes with `--nocapture`.
- `make test-performance-browser` builds the server/browser and runs the opt-in production browser fixture on loopback. It exercises End navigation, local filtering and bounded mounted cards while an unrelated provider response is held. It uses the synthetic control endpoints only in the fixture, never in Media Hub.
- At `2790db35e79784f23788bfd3ad6c6084f3e8f5c3`, [A2 CI](https://github.com/vm75/media-hub/actions/runs/49719563101) passed all 46 server tests, including the 50,000-title workload and provider-switch/restart test; the container workflow also passed. Browser CI still failed last-channel restoration; the warm snapshot retention fix is in a later revision and requires verification. The newly added interrupted-scan and production large-browser tests are not yet verified.
