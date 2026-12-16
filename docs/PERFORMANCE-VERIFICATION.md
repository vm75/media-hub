# Catalog performance verification

Status: **serial catalog implementation landed; combined client qualification and owner acceptance remain open.**

Starting revision: `dd958b88859df80fd1f0e94107b4677648d14aa4` on `a5.6`. The [implementation plan](PERFORMANCE-IMPLEMENTATION.md) remains authoritative for scope and delivery gates.

## Landed work

- Page-scoped resume progress and canonical series season counts.
- Immediate cached reads and cancellation through browser/Android transport.
- Compact title index and revision-checked item batches, with profile, kind, category, ordering and parental visibility checks. Whole index cap: 10,000 entries; batches: 200 IDs.
- Shared movie/series virtual grid and list, local title filtering, visible-window hydration and logical keyboard navigation. Existing paged fallback remains for older servers. Oversized catalogs use revision-checked random-access virtual windows on capable servers.
- Scoped refresh admission/status/withdrawal, deduplicated provider flights and priority promotion at page boundaries, retaining single-request portal concurrency.
- Schema v25 durable scan checkpoints, boundary revalidation on resume, cold VOD publication, warm staging and atomic reconciliation. Withhold live channels from locked profiles when protected-category coverage is unknown.
- FTS5 trigram title search for eligible literal queries, retaining metadata and short/non-ASCII substring matching.
- Regression coverage for 6,000 titles, last-title search, batch ordering/authorization, cold/warm scan publication, migrations, and conflicting provider identities.

- Dedicated count reader, scoped catalog events, cached index retention for non-ordering watch changes, bounded rich-row rendering for Live TV/Catch-up/Favorites/Search/History, and paginated search/favorites.
- Direct bounded random-access windows for oversized catalogs, large live/catch-up lists, favorites and global search; logical Home/End and directional navigation without serial rich-page replay.
- Server-side projection/digest caches are bounded and valid only for the SQLite reader's observed data version and authorization scope. Viewport caches retain at most six 100-row windows or 400 hydrated compact cards.
- Catalog status reports durable available/complete/last-success fields, last-progress time, and active or last job state. Raw observed/reported provider counts are withheld because they are not profile-authorized. Browse demand promotes already queued pages.
- VOD staged scans retain only deduplication hashes and the current page in the provider worker; terminal reconciliation reads staged rows in order. Per-scan staging is capped at 250,000 rows and 256 MiB.
- Artwork relay: four concurrent requests, 128 queued requests, 200 entries/32 MiB in-memory cache and 30-second failure backoff; clear/abort on authorization or provider changes. Android direct artwork has a separate 64 MiB HTTP cache and four-request limit.
- Page-boundary withdrawal, retry cooldowns, separate category discovery freshness and periodic expired staging cleanup (schema v26).
- Provider-specific physical catalog/profile namespaces behind logical client profiles, persisted legacy ownership and generation guards (schema v27). Ambiguous legacy multi-provider records remain on disk but are not automatically assigned to a provider. Single-owner records retain their existing namespace.

## Automated evidence

At revision `67223382329720e6c53bf70a4021ef320ff74621`, [A2 CI](https://github.com/vm75/media-hub/actions/runs/49714198664) compiled all Rust crates. Core: 23 passed, 1 ignored (FFmpeg). Library: 40 passed including new large-catalog and scan tests. Provider unit tests: 5 passed. Provider protocol tests: 9 passed, 1 failed because a formerly accepted identical overlapping row was rejected. Revision `5c516ffc208382727023c81ee6641dc4561e5ba8` corrects this by preserving identical overlaps and rejecting conflicting records. A follow-up protocol test covers the conflict. Subsequent CI results must be checked before qualification.

Local checkout/build unavailable (GitHub DNS resolution failed in the execution environment); no live portal, physical TV, latency or memory measurements have been performed.

The A2 server and container workflows passed at `eddc5fa243d833c51f79aedc8ec393b3801da122`; browser tests passed 19 of 20 (live category-selection restoration failed). After namespace changes, the Rust suite compiled and passed 43 of 44 server tests; the remaining test detected invalidation of an existing playback lease on stream-limit change. A subsequent fix preserves same-provider leases. New scoped-cache and namespace tests are committed; the final combined CI results must be checked.

## Qualification status and limits

The required local/serial catalog paths are implemented. The following are validation gates, not a claim of production acceptance.

| Gate | Evidence/status |
| --- | --- |
| Cached reads, partial publication, durable restart, failed warm refresh, provider isolation | A2 CI passed on `dc16364228ee39e0838879f213e5d12090f5e0d4`, including the 6,000/50,000 title fixture and direct tail windows for 44,000 series. |
| Production browser and TV focus, scroll, bounded mounted rows | Production Chromium (20 tests), Firefox (18 tests), and the separate 6,000-title production stalled-portal fixture passed. Shared TV tests are the remaining automated client check. |
| Deployment and existing MCP/remote operation | Docker and Podman CI passed; A2 standalone integration, remote integration and protocol differential passed. |
| Warm/cold timings, query plans, payloads, memory, physical TV and deployed proxy | Unqualified. Synthetic observations do not establish target hardware performance; no authorized portal or physical TV was available in this environment. |
| P3 parallel metadata and P4 native search | Optional, intentionally not enabled or implemented as live paths; provider compatibility, measured serial baseline and owner approval are required before experimenting. |

The old-server compatibility path retains the legacy accumulated-page behavior. Ambiguous legacy multi-provider data remains preserved and unassigned; do not guess ownership or copy personalization between provider namespaces. Before any manual recovery, stop the service, create a consistent SQLite backup (including WAL), preserve the portal settings and verify ownership of the old records independently. Restore the backup and matching prior binary together for rollback; do not downgrade a migrated database in place. Recovery/import tooling is not supplied for unproven attribution.

No live probe, concurrency increase, release or timing acceptance claim has been made. The full local `make regression` aggregate has not been run in this environment; separate CI workflows cover the listed checks.

## Additional synthetic coverage

- `make test-performance` runs deterministic server tests for the 6,000-movie / 50,000-title workload, a held provider page, restart-safe checkpoints, failed final-page reconciliation and colliding provider IDs. The large fixture emits 50 warm narrow and broad search timings, a cold broad projection timing and compact response bytes with `--nocapture`. Warm broad windows enforce the 100 ms p95 goal; the cold fixture has a separate 5-second regression guard, not a qualification target.
- `make test-performance-browser` builds the server/browser and runs the opt-in production browser fixture on loopback. It exercises End navigation, local filtering and bounded mounted cards while an unrelated provider response is held. It uses the synthetic control endpoints only in the fixture, never in Media Hub.
- At `2790db35e79784f23788bfd3ad6c6084f3e8f5c3`, [A2 CI](https://github.com/vm75/media-hub/actions/runs/49719563101) passed all 46 server tests, including the 50,000-title workload and provider-switch/restart test; the container workflow also passed. Browser CI still failed last-channel restoration; the warm snapshot retention fix is in a later revision and requires verification. The newly added interrupted-scan and production large-browser tests are not yet verified.

## Combined revision evidence

- [A2 server CI](https://github.com/vm75/media-hub/actions/runs/49723312428) at `dc16364228ee39e0838879f213e5d12090f5e0d4`: 23 core, 41 library, 5 provider unit, 11 protocol and 47 server tests passed; one FFmpeg test remains ignored in the normal suite. Python regression (31), WSS fixture (5), protocol differential, standalone server, native deployment and A5.6 remote integration passed.
- [Container deployment](https://github.com/vm75/media-hub/actions/runs/49723312421): Docker and rootless Podman checks passed.
- [Version consistency](https://github.com/vm75/media-hub/actions/runs/49723312447): passed.
- [Browser CI](https://github.com/vm75/media-hub/actions/runs/49723312481): passed Chromium, Firefox and opt-in production large-catalog regression.
- [Android TV CI](https://github.com/vm75/media-hub/actions/runs/49723312500): debug APK assembly/lint, ephemeral release signing, APK artifact publication and 23 mockup tests passed. Shared UI/TV bridge: 92 passed, one new large live/catch-up test failed at an exact accessible-name locator (catch-up rows include a subtitle). Revision `1168c476aca5d042c007adc78c6a5317a0d1860e` changes the test to locate the existing stable focus IDs, retaining the End/Home navigation and mounted-row assertions. [Android rerun](https://github.com/vm75/media-hub/actions/runs/49724302075) must pass before automated client qualification.
- [Final A2 rerun](https://github.com/vm75/media-hub/actions/runs/49724302198) and [version consistency](https://github.com/vm75/media-hub/actions/runs/49724302127) passed on `1168c476`. The changes after `dc163642` are documentation and the test selector; production code is unchanged.
