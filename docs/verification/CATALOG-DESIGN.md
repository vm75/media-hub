# Catalog performance implementation plan

**Serial catalog implementation landed; see the verification record for remaining qualification gates.** See [verification and remaining work](CATALOG-PERFORMANCE.md). The [performance proposal](CATALOG-PROPOSAL.md) owns the workload, evidence, provider constraints and [timing targets](CATALOG-PROPOSAL.md#6-proposed-measurable-acceptance-criteria). This document defines the work order and proposed contracts. The proposed contracts below describe the delivery design; the verification record identifies the implemented contracts, compatibility paths and gates. Record measured results separately in `docs/verification/CATALOG-PERFORMANCE.md` starting with step 1.

## Delivery sequence

The first useful release should let a user open English Movies, filter for the last of 6,000 cached movies and select it while a portal request is stalled. Use a single portal request at a time for every required step. Keep the shared React implementation for browser and Android TV.

| Delivery | Steps | Depends on | Review demonstration |
| --- | --- | --- | --- |
| Baseline (P0) | 1 | Current build | Reproduce or bound each reported stall with traces |
| Warm browsing (P1, P4, P5) | 2–6 | Baseline | Empty client cache, warm SQLite, stalled portal, rapid navigation |
| Cold browsing (P1, P2) | 7–9 | Scope and read contracts from 2–4 | Prioritize selection, filter partial results, kill and restart safely |
| Other views and search (P4, P5) | 10–11 | Warm browsing and coverage | Browse TV and series, search beyond the first window, play a result |
| Optional portal capabilities (P3, P4) | 12–13 | Serial behavior qualified, provider evidence and owner authorization | Independently demonstrate benefit and safe fallback for each capability |
| Qualification (P6) | 14 | Required steps and any enabled options | Compare to baseline, exercise upgrade and recovery, review release evidence |

Use one reviewable change per numbered step, splitting server and client changes when useful. Land additive server capabilities before clients consume them. Keep a working serial build at each checkpoint. Optional capabilities can be omitted without delaying local improvements.

## 1. Reproduce and attribute stalls

1. Record the exact commit, build mode, deployment path, target TV and WebView, browser, catalog sizes, profile exclusions, memory and connection policy. Separate a cold database, a warm database with a fresh client, and a repeat visit in the same client. Use a disposable database for cold runs.
2. Extend the [synthetic portal](../../tests/a2_server_integration.py) and [production browser fixture](../../tests/a4_browser_fixture.py) with an opt-in large dataset. Generate stable IDs, expected order and counts independently of the application. Include the [P0 workload](CATALOG-PROPOSAL.md#p0--baseline-and-provider-capability-investigation-mandatory-first), mixed kinds sharing IDs, overlapping categories, hidden and restricted items, tied sort keys and a unique final title. Keep ordinary CI fixtures small.
3. Provide deterministic controls to pause a particular page until released, change membership between pages, inject errors and count starts, finishes, cancellations, retries and peak requests in flight. Run the production client against the real server. Use a fake bridge only for focused state tests.
4. Correlate the [existing traces](HARDENING.md) across input, client cache, transport dispatch, server admission, [SQLite queue and execution](../../crates/media-hub-core/src/store.rs), serialization, response bytes, render and focus. Record safe route names, status and error code. Omit credentials, raw URLs, identifiers, titles, query text and response bodies. Use monotonic elapsed times per process.
5. Repeat category open, held D-pad, scroll to end, last-title filter, Back and explicit refresh with idle sync, paused sync and repeated unrelated events. Compare direct API, proxied API, browser and physical TV. Correlate 429 `portal_busy`, proxy failures, queued reads and render stalls separately. Include a second client and a non-default profile.

**Exit evidence.** Publish a baseline table with scenario, device, revision, sample count, p50/p95/max, errors, database wait/execution, API and portal call counts, bytes, mounted rows and peak/settled memory. Set explicit byte and memory budgets for title lists, hydrated windows and artwork from TV measurements. Record unconfirmed hypotheses. If live access is unavailable, proceed with fixture-verifiable work only.

## 2. Define scope, visibility and revision rules

- Trace [portal selection](../../crates/media-hub-server/src/portals.rs) through [authentication, catalog reads and events](../../crates/media-hub-server/src/api.rs). The stable account key owns profiles and can outlive an active entry change. Bind new work to the active provider identity and an activation generation that changes even on A → B → A. Reuse existing scope helpers where their lifetime matches. Never expose device identifiers in API tokens.
- Before enabling a fast path, verify which provider owns the existing snapshot. Persist provenance for reusable snapshots where needed. If a legacy account has ambiguous ownership, retain its data, withhold ambiguous results and rebuild the affected scope. Preserve profile IDs, exclusions, favorites, watched state, downloads and history. Exercise two portal entries with colliding item IDs through legacy and new reads, search, details and playback.
- Derive visibility from the authenticated grant, selected profile, current exclusions and parental authorization on every request. Use the existing [membership rules](../../crates/media-hub-library/src/lib.rs) and [parental predicates](../../crates/media-hub-library/src/parental.rs) before counts, sorting and limits. Close protected views and discard pending results immediately on lock, expiry, revocation, profile change or logout.
- Define an opaque snapshot revision for the authorized ordered result. Change it when membership, title, ordering inputs or visibility change. Separate progress-only changes from ordering changes unless the sort depends on progress. Read rows and revision in one SQLite read transaction. Do not use the process-wide WebSocket event counter as the snapshot revision. Revalidate after restart or reconnect.
- Publish changes after commit in [Events](../../crates/media-hub-server/src/state.rs). Keep the existing topic for older clients. Include only authorized scope information. Where a category ID would reveal hidden content, use an opaque scope token or a safe broader invalidation. Account for shared favorites, overlapping categories and All. Treat a lost event or reconnect as a request to revalidate the current view.

**Exit evidence.** Inject late replies, overlapping memberships, a profile switch, parental relock, portal replacement and missed events. No cross-scope title, count, image or selection survives. A revision for one unrelated movie category leaves the active movie category untouched.

## 3. Make visible rows the cheapest server read

1. Capture query plans for [server_catalog and catalog_counts](../../crates/media-hub-library/src/lib.rs) and the [catalog handler](../../crates/media-hub-server/src/api.rs). Measure default, reverse, recent, pinned and high-offset reads. Verify sort ties and reference ID order before changing SQL.
2. Restrict [resume and season lookups](../../crates/media-hub-library/src/personalization.rs) to the requested IDs in a batch. Preserve the distinction between catalog ID and canonical series ID. Exclude raw JSON parsing, artwork resolution and detail joins from the title projection. Keep existing server records needed by playback.
3. Return the first window independently of sidebar counts. Collapse equivalent count jobs and key reusable results by scope and relevant revisions. Discard obsolete queued reads. If measured queue waits still dominate, isolate expensive counts on a bounded read connection using the [existing WAL setup](../../crates/media-hub-server/src/state.rs). Keep the in-memory database path correct. Avoid adding a general connection pool without evidence.
4. Compare query plans again. Add an index only for a demonstrated scan or sort bottleneck. Measure write cost and database size after each index change.

**Exit evidence.** Compare ordered IDs, flags and counts with the legacy queries. Stall the portal and delay a counts request. First rows must still meet the warm API target. The number of progress queries must stay bounded as item count grows.

## 4. Add a compact read contract

Proposed additions under `/api/v1`. Advertise `catalog_index` in [capabilities](../../crates/media-hub-server/src/api.rs) only when both new reads work. Keep existing paged reads compatible. Mirror the types in [ServerApi](../../apps/web-ui/src/server-api.ts).

| Request | Input | Result and behavior |
| --- | --- | --- |
| GET `catalog/index` | Kind, category or All, sort, pin preference, offset, bounded limit, optional expected revision | Ordered compact ID/title rows, revision, available count, coverage state and next offset. Include channel number for Live. No upstream call. |
| POST `catalog/items` | Same scope, revision and up to 200 distinct IDs in display order | Read-only batch of visible card data in request order. Use a JSON body to avoid TV URL limits. Recheck membership, profile and parental rules. Never trust client IDs as authorization. |
| Existing GET `catalog` | Existing paging parameters | Preserve payload and add an optional revision when supported so the initial window and index can be matched. |

- Start rendering the first window without waiting for the full index. Request remaining compact titles in byte-bounded chunks. Size the initial chunk and upper bound using step 1. Measure Android JSON decoding, bridge copies and JS memory. Keep the existing rich page limit separate from compact limits.
- Pin subsequent reads to the first revision. On a mismatch, return a typed 409 for stale snapshots, discard incompatible batches and rebase around the focused ID. Coalesce repeated changes. Do not loop indefinitely when pages arrive continuously. Treat lost authorization as an immediate purge, even if the old list was usable.
- If a full title list exceeds the TV budget, retain bounded windows. Use existing local catalog filtering after typing settles, extend it for matching semantics as necessary and fetch any requested window directly. Never represent unloaded matches as an empty result. Benchmark the fallback with the same workload.
- Keep the cached API path free of portal admission. Apply existing authentication, origin checks, size limits and safe error handling. Old clients use existing endpoints. New clients fall back to the paged path when capabilities are absent.

**Exit evidence.** Contract checks cover invalid bounds, duplicate IDs, hidden IDs, stale revisions, old clients and old servers. For each supported order compare the compact IDs and batched cards to the existing paged result over the same stable dataset.

## 5. Replace page replay with a bounded client cache

1. In [ServerBrowse and useCatalogPages](../../apps/web-ui/src/server-app.tsx), separate the ordered title index, visible card windows, selection and sync status. Use stable kind and ID keys. Include server, grant, profile, active identity generation, visibility, kind, category, sort, pin preference and snapshot revision in cache scope. Evict least recently used inactive entries by measured byte and entry limits.
2. Paint a valid memory hit immediately. On a miss, start the first local read without the fixed [browse delay](../../apps/web-ui/src/navigation.ts). Collapse repeated directional selections, hydrate only the final visible range and keep expensive preview debouncing separate. Cancel pending work when its last consumer leaves.
3. Pass cancellation through [browser Fetch](../../apps/web-ui/src/browser-server.ts), the [TV bridge](../../apps/web-ui/src/server-bridge.ts) and [TvServer](../../apps/android-tv/app/src/main/java/top/aalay/mediahub/TvServer.kt). Classify index and batch requests as cancelable cached reads, including the read-only POST. Bound queued work and remove canceled request IDs. Preserve independent mutations and playback cleanup.
4. Filter compact titles in memory as the user types. Preserve the selected ordering, show partial coverage and reapply the filter to arriving rows. Keep quick filtering independent of native portal search. Patch badges in place. Reorder only when a changed field affects the chosen order.
5. On a relevant catalog event, keep the authorized list interactive, coalesce updates and replace only the affected index/window. Handle cancellation separately from errors. A stale response cannot clear a newer result or steal focus. On a proxy outage, distinguish unavailable server operations from an empty catalog.

**Exit evidence.** Extend [cache checks](../../apps/web-ui/tests/server-cache.spec.ts) and [TV workflows](../../apps/web-ui/tests/a3-server.spec.ts). At the last movie, inject repeated unrelated events and verify zero active-category reads. A relevant update must avoid sequential replay from page one. Exercise input during loading, cancellation, stale responses, cache eviction and logout.

## 6. Render a bounded list and grid

- Prototype the [episode window](../../apps/web-ui/src/server-app.tsx) approach first. Compute visible rows from scroll position, measured row height and responsive column count. Reserve space for unmounted rows and artwork. Add small overscan and retain the focused row until focus transfers. Adopt a dependency only if the prototype fails measured navigation or geometry requirements.
- Track logical index, selected ID, column and scroll anchor independently of mounted elements. On D-pad repeat calculate the destination, request missing cards, scroll, then focus after layout if still current. Handle the final short row, first/last item, Back from details, resize, filter changes, removed titles and list/grid toggles. Follow the [navigation checklist](../UI_NAVIGATION.md#acceptance-checklist).
- Fetch near-visible artwork with bounded concurrency, reuse existing caches and cancel obsolete loads. Failed images leave stable placeholders. No detail, episode, EPG or stream requests from scrolling movie cards. Preserve intentional live preview behavior.
- Keep the [existing large catalog test](../../apps/web-ui/tests/a3-server.spec.ts) for the legacy paged fallback. Its assertion that 2,500 cards stay mounted is incompatible with virtualization. Add a capability-enabled case that asserts the same logical reach, ordering and focus retention while enforcing the DOM limit and checking that obsolete pages are never replayed.

**Warm delivery gate.** In [production browser checks](../../apps/web-ui/browser-tests/production.spec.ts) and on TV, open English Movies with warm SQLite and an empty client cache. Hold a portal page open, jump to the last title, filter for it, clear the filter, open details with cached metadata and return. Record mounted rows, request counts, focus, timings and memory against the proposal. Repeat after cache expiry, with slow images and with rapid event bursts. A jump cannot require loading all preceding rich pages.

## 7. Admit refreshes without waiting for the portal

Keep the current [refresh and sync handlers](../../crates/media-hub-server/src/api.rs) compatible. Advertise scoped sync separately so new clients never assume an older server accepted a category priority hint.

| Proposed operation | Behavior |
| --- | --- |
| POST `catalog/sync` with no body or `{}` | Retain existing background scheduling and `scheduled` response. |
| POST `catalog/sync` with kind, optional category and intent | Accept `browse` for missing coverage or `refresh` for an explicit request. Return 202 with an opaque job ID and current state. A kind-only refresh updates categories. |
| GET `catalog/sync/{id}` | Return authorized state, available count, reliable total if known, last success and safe error/retry information. Recover missed events without constant polling. |
| DELETE `catalog/sync/{id}` | Withdraw the caller's interest. Cancel queued work with no remaining demand. Do not cancel another client's refresh or a required maintenance task. |
| POST `catalog/refresh` | Preserve synchronous count and status semantics for legacy clients. Use the same underlying work where possible. |

1. Validate visibility before accepting a scope and when serving status. Deduplicate work by active provider generation, kind and category. Keep caller handles separate from shared work. Bound queue depth and completed job retention. Return a specific retryable admission error only on actual saturation. Retry joins or resumes eligible work.
2. Replace the all-or-nothing background sync permit with one bounded dispatcher per active identity. Route startup, reconnect, hourly maintenance, explicit refresh and settled browse demand through it. Promote a queued category and yield after every page. Prioritize playback and cleanup, then interactive work, then idle sync. Bound background time below the [scheduler wait](../../crates/media-hub-server/src/scheduler.rs), including retries. Release capacity before retry backoff.
3. Keep SQLite writes and event publication outside the portal guard. Check generation again inside the serialized write. Publish queued, running, progress, completed, failed and canceled states. A job ending does not imply complete coverage. Detach when navigating away from an intentional refresh. After restart, recover coverage from durable state and replace expired job handles.
4. In the shared UI, distinguish loading local data, filling a partial category, refreshing a usable snapshot, offline with cached results and failure with no data. Show a nonblocking retry for the affected scope. Never erase the current list on a refresh error.

**Exit evidence.** Stall background category A, request B from two clients and issue playback. Both B requests receive prompt admission, exactly one B walk starts at the next eligible boundary and playback has priority. Exercise duplicate refresh, cancel one caller, shutdown, provider switch, queue saturation and legacy responses.

## 8. Persist validated pages and reconcile atomically

Implement in dependency order. Keep existing whole-category behavior available until the staged path has passed fault checks.

### 8a. Provider and core page contract

Refactor [OrderedPages and catalog_step](../../crates/media-hub-providers/src/stalker.rs) and [CategoryStep](../../crates/media-hub-core/src/lib.rs) to return a bounded validated page plus continuation state. Preserve the existing collector for callers needing the complete list. Keep raw page counts separate from eligible rows after kind filtering and deduplication. Report missing totals explicitly. A short or empty response without trustworthy termination evidence cannot authorize deletion. Preserve MAG request order and existing deadline handling.

### 8b. Storage and migration

Use the next available version in [migrate](../../crates/media-hub-library/src/services.rs), currently after v24. Update fresh initialization, upgrade assertions and [database documentation](../DATABASE.md) together. Prefer existing tables where semantics match.

| Durable data | Key and invariant |
| --- | --- |
| Committed catalog | Retain media, membership, catalog_order and sync_state. A complete snapshot stays readable until replacement commits. |
| In-progress scan | Provider scope, kind, category and generation. Store the next page, observed counts, reported total if reliable, ordering parameters, boundary evidence and last progress. One active generation per scope. |
| Staged observations | Generation plus stable item ID, validated server fields and provider rank. Replayed pages are idempotent. Keep the first valid rank for duplicates and flag ambiguous coverage. |
| Published state | Track available count, completeness, last successful reconciliation and revision separately from transient job/error state. A recent probe cannot mark a walk complete. |

### 8c. Commit and recovery protocol

1. Acquire one page, release portal admission, then validate page bounds, total consistency, duplicate loops, row identity and active generation. Preserve commands, series IDs and parental fields without exposing them to clients.
2. Commit validated observations and the next checkpoint in the same short transaction. For a cold category publish authorized partial rows and searchable titles in that transaction. Do not overwrite shared fields of a known good record with incomplete data. For a warm category stage changes privately. Calling the existing [merge_category](../../crates/media-hub-library/src/lib.rs) with `complete=false` on a warm category would change its completeness flag.
3. After commit, notify the first usable page immediately. Coalesce subsequent events and always send terminal status. Protect the focused selection when the provider order changes. Withhold unresolved live restrictions even if the channel first appears in a general category.
4. On restart, verify provider scope, fetch parameters, totals and overlapping page boundaries. Restart the scan if validation fails or continuity cannot be proven. Never infer deletion from a partial, searched, malformed or ambiguous walk. Keep stale observations distinguishable from the new generation.
5. On proven completion, reconcile that category's membership and rank, update media and search indexes, preserve other memberships and personalization, advance revision and mark complete atomically. Publish after commit. Garbage-collect obsolete staging in bounded batches. Measure writer time, WAL growth and disk pressure.
6. Apply the [freshness policy](CATALOG-PROPOSAL.md#p2--durable-progressive-catalog-and-restart-safe-reconciliation) only after recovery is proven. Use validated bulk live membership where available. Prioritize newly enabled categories and avoid repeated full walks after failures.

**Exit evidence.** Upgrade a populated copy and start a fresh database. Interrupt before and after page commit, during finalization and on the last page. Exercise inconsistent totals, overlapping pages, reordered IDs, missing rows, empty categories, disk errors and portal changes. Compare final ordered membership to fixture truth and verify no history, favorite, download or series association was lost.

## 9. Connect cold browsing to progressive results

Send a single scoped browse hint once selection settles and the server reports incomplete coverage. A warm category needs no hint. Render partial titles as soon as authorized, show available versus known total and distinguish zero known matches from a completed empty result. Keep the typed filter active. Back removes speculative demand. A manual refresh continues until canceled or terminal.

**Cold delivery gate.** With page two blocked, the first page is usable and filterable. Release the final matching page and verify the active filter finds it without retyping. Restart halfway, complete the walk and revisit with the portal offline. Repeat with a failed warm refresh. Confirm last-good ordering, no extra portal calls from cached filtering and no false completion.

## 10. Extend the shared view and indexed search

- Reuse the measured window and focus logic for movie and series lists/grids, Live TV, catch-up channels, Favorites and search. Keep each view's selection semantics. Verify adjacent channel cycling, favorite pinning, Everything deduplication, live preview cancellation, catch-up date retention and Back from a series episode.
- Compare [local search](../../crates/media-hub-server/src/media.rs) against the [existing FTS index](../../crates/media-hub-library/src/remote-search-schema.sql). Reuse candidate lookup only when it preserves all matches. Apply visibility before ranking and pagination. Keep literal exact, prefix and substring matches stable with kind and ID tie-breaks. Escape FTS syntax and bind inputs. Use a bounded results page over a correct local fallback for short or unsupported terms.
- Compare against a reference scan including punctuation, non-ASCII case, diacritics, short terms, renamed and removed titles and matches outside the loaded range. Preserve [MCP ranking](../../crates/media-hub-library/src/remote_search.rs) and test visibility before limiting. Report coverage across eligible categories for each profile.

**Exit evidence.** Validate the same filtered order on TV and browser in both layouts. Verify no portal catalog request occurs on the cached path. Include excluded, shared and restricted entries in counts and search assertions.

## 11. Qualify serial operation under contention

Run the mixed workload with a held background response, then a delayed retry. Open cached screens, change profiles, toggle a favorite, play a saved file and request live playback. Check queue depth, oldest wait and active request counts. Verify local operations progress immediately, portal-dependent actions yield at page boundaries, and playback cleanup cannot be starved by new scans. Exercise browser and TV together with a single stream allowed.

**Decision.** Record the remaining delay attributable to the active portal request after local work meets its targets. If no meaningful contention remains, skip step 12. Evaluate step 13 separately for cold search. Neither option is required for warmed category acceptance.

## 12. Optional parallel portal requests

The [per-portal policy](CATALOG-PROPOSAL.md#p3--shared-session-concurrency-and-starvation-prevention-capability-gated) defines the default, maximum, fallback and authorization requirements. Implement the control before attempting any live parallel requests.

1. **Persist and expose the policy.** Add optional `allow_parallel_requests` in [PortalSettings](../../crates/media-hub-core/src/portal_settings.rs), [portal management](../../crates/media-hub-server/src/portals.rs) and shared API types. Round-trip the primary and additional entries. Distinguish missing from false on edits. Preserve permission checks, persistence failure handling and the existing stream policy. Return the effective mode and a safe fallback reason.
2. **Make disable work under load.** A policy-only edit must not require the connection guard currently acquired by `update_entry`. Serialize policy updates with portal selection, check the entry identity, block new overlap immediately and drain outstanding requests. Do not implicitly reconnect or interrupt an active lease. If fallback persistence fails, keep the runtime serial and report the unsaved change.
3. **Add the shared control.** In [Portal Management](../../apps/web-ui/src/server-app.tsx), place **Allow parallel portal requests** beside the stream setting with the proposal's help text. Show it only for supported servers and authorized editors. Verify focus, cancel, save, reopen, restart, editing an inactive portal and switching between different policies. Update the approved mockup for this intentional change.
4. **Change dispatch, then measure.** The current [core command loop](../../crates/media-hub-core/src/lib.rs) awaits a mutable provider. More HTTP connections alone cannot make those commands overlap. Preserve one owner for credentials and state changes. Extract a bounded read path for a background page using an immutable authenticated request context. While it runs, allow one foreground request under the shared budget. Include maintenance, search, guide, playback resolution and retry traffic in that budget. Serialize mutations and lease transitions. Do not hold the connection guard across an independent background read.
5. **Handle invalidation.** Stamp outcomes with provider and token generation. Discard obsolete results and cookie updates. Coordinate one token refresh, retry only eligible reads, and suppress further overlap on rejection. Verify shutdown and switch while requests are in flight. Record the actual maximum at the synthetic portal, including retry and reconnect paths.
6. **Compare modes.** Exercise off, on, off during a stalled scan, concurrent 401s, 429 with Retry-After, malformed results, provider serialization and playback failure. Confirm no tests or automatic probes overlap requests while off. Repeat only on an authorized compatible portal after fixture evidence and owner review. Require measured foreground benefit and no regression to stream limits, lease cleanup or MCP playback.

## 13. Optional native search for incomplete catalogs

Probe only supported kinds using the [P4 capability checks](CATALOG-PROPOSAL.md#p4--compact-local-catalog-api-indexed-search-and-native-search-fallback). Keep existing local search independent. For an incomplete scope, show cached hits immediately and run a separate bounded, cancelable lookup after typing settles. Share the portal request budget. Detect ignored parameters with known positive and negative controls, deduplicate by kind and stable ID, and suppress unverified visibility. Do not write search results as completed category membership.

**Exit evidence.** On a cold fixture, select a verified hit before the crawl reaches it, open details and play through the ordinary authorized path. Recheck after relock or profile switch. Unsupported search, timeouts, cancellation and out-of-order responses must preserve local results and focus. Disable the capability for an incompatible provider.

## 14. Verification, rollout and recovery

Use the repository checks below as implementation progresses. Run the relevant rows after each change and the full regression before release. Use the linked guides for prerequisites, setup and physical checks.

| Scope | Commands or procedure |
| --- | --- |
| Provider, library, core and server | `cargo test --locked -p media-hub-server -p media-hub-library -p media-hub-core -p media-hub-providers` |
| Shared UI | [Shared verification](ANDROID-FEASIBILITY.md#re-run-checks), including `npm --prefix apps/web-ui run build` and `npm --prefix apps/web-ui test` |
| Production clients | [Chromium and Firefox](BROWSER.md#build-serve-and-test) and [Android TV](../ANDROID-TV.md), including `apps/android-tv/gradlew -p apps/android-tv :app:assembleDebug :app:testDebugUnitTest :app:lintDebug` |
| End to end | `make regression`, [MCP checks](REMOTE-CONTROL.md), physical TV D-pad and playback, authorized portal through the deployed proxy |
| Cross-workspace changes | `cargo test --locked --workspace` with [native prerequisites](../DESKTOP.md) |

1. Compare each scenario to step 1 with the same fixture seed, hardware and build type. Report every [acceptance metric](CATALOG-PROPOSAL.md#6-proposed-measurable-acceptance-criteria) as pass, fail or unverified, with raw sample counts and links to sanitized evidence. Keep wall-clock targets on representative hardware and deterministic correctness, bound and request-count assertions in CI.
2. Before migration, capture a consistent SQLite backup including committed WAL contents and save matching configuration. Rehearse upgrade with a populated copy. Deploy the compatible server first, verify old clients, then update browser and TV. Test reconnect with an older cached browser build and an older APK.
3. Rehearse recovery in order. Disable optional portal features, stop new sync jobs, drain workers and serve the last verified snapshot through the compatible API. Fall back to legacy reads on the migrated server. The current migration guard rejects newer database versions. Never point an older binary at a newer schema. Prefer a forward fix preserving new writes. Test restoring the matching backup and binary on a separate copy and account for post-backup changes before any live restore.
4. Update [architecture](../ARCHITECTURE.md), [database](../DATABASE.md), [protocol](../PROTOCOL.md), client guides and [known issues](../KNOWN-ISSUES.md) as their corresponding changes land. Record remaining limitations and owner review before merge or release. Fixture success alone cannot establish provider compatibility or physical TV acceptance.
