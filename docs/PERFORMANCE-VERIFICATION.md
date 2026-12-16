# Catalog performance verification

Status: **partial implementation; no acceptance gate passed**.

Starting revision: `dd958b88859df80fd1f0e94107b4677648d14aa4` on `a5.6`. The [implementation plan](PERFORMANCE-IMPLEMENTATION.md) remains authoritative for scope and order.

## Changes implemented

- Step 3 (partial): catalog card resume progress and canonical series season counts are fetched in batches constrained to the authorized page IDs. Season roots use the existing empty-string storage convention. No new schema or dependencies. Added library tests for requested IDs, duplicate/missing IDs, account/profile scope and kind.
- Step 5 (partial): catalog and favorites reads accept cancellation through the existing transport; obsolete requests are canceled when the selected scope changes. Cache misses are dispatched on the next animation frame instead of after a fixed 200 ms delay. Existing preview/archive delays are unchanged. Added cache tests for canceled reads and retry.

## Evidence and blockers

GitHub source changes were committed and the changed-file scope was reviewed. Local repository checkout was unavailable because the execution environment could not resolve GitHub. No build, automated test, query plan, physical Android TV, live portal or timing measurement was completed in this session. GitHub push CI was triggered but its results were not available at the time of writing.

The required step 1 baseline remains outstanding. Run the existing regression checks before proceeding, then capture fixture and authorized live baselines independently. No performance targets are claimed as achieved.

## Remaining delivery

- Steps 1–2: deterministic large/fault fixture, baseline, scope provenance and revision contracts.
- Steps 3–6: counts contention, compact catalog index and item batch endpoints, bounded cache and virtualized focus/scrolling.
- Steps 7–9: scoped priority jobs, durable progressive pages, safe restart/reconciliation and cold browsing.
- Steps 10–11: indexed category/global search and serial mixed-workload qualification.
- Steps 12–13: optional provider capabilities only after their evidence/authorization gates.
- Step 14: integration, upgrade/rollback, security, MCP, browser and Android TV qualification.

Portal concurrency remains unchanged (serial); no live capability probes or release were performed.
