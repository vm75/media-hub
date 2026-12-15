# Catalog performance improvement plan

Status: **proposed; implementation not started**. Owner report: December 15, 2026.
Base: `a5.6` at `8c10d6cb2a468d2ab2a8e153ffcba8a654b688ee`.
This is a follow-up to [A5.7 hardening](A5.7-HARDENING.md), not a reversal of its historical acceptance or a new numbered milestone. New live reports supersede the earlier performance assessment for qualification purposes. The existing A5.7 single-connection precaution remains the default until the explicit concurrency gate below passes.

## 1. Objective and scope

Make catalog navigation, filtering and search feel local, regardless of portal latency. The reported English Movies category contains approximately 6,000 entries; the owner observes long loading/scroll delays and frequent “The upstream service is unavailable. Retry shortly. Showing previously loaded data” messages. Other clients on the same portal reportedly behave much better. Neither their internal design nor the precise cause of the deployed errors has been measured.

- Retain Rust/Axum, SQLite and the shared React UI for browser and Android TV. Preserve the Android remote service, MCP API, stream leases, parental restrictions, profile data and provider compatibility.
- Treat catalog titles, IDs, category memberships, counts and sort keys as durable local data. Separate artwork, rich metadata, episodes, EPG, catch-up and playback resolution from catalog hydration.
- Make warm browsing independent of upstream availability. Make cold and incomplete data available progressively, with honest completeness indicators. Do not require a full catalog crawl before presenting search results.
- Prevent background metadata requests from starving interactive work, without exceeding provider limits. Do not create additional authenticated identities or evade account/stream restrictions.
- No implementation, dependencies, workflow changes or release changes are part of the planning commit.

## 2. Source audit and hypotheses

| Observation on base branch | Consequence / verification required |
| --- | --- |
| [Provider catalog pagination](../crates/media-hub-providers/src/stalker.rs) calls `get_ordered_list` one page at a time, accumulates rows and filters/deduplicates at the end. | Cold catalogs need many requests. Count requests, reported page size, time and repeated/overlapping pages; a 6,000-entry category with 14 rows/page needs 429 requests (illustrative only). |
| [API refresh and maintenance](../crates/media-hub-server/src/api.rs) loops through category steps, yields the portal guard between pages and commits through `merge_category` only after the full category succeeds. Background sync checks hourly and skips complete snapshots less than six hours old. | Partial results are invisible on cold sync; interrupted refresh loses new progress. Expired large categories trigger expensive recrawls. A working previous snapshot is retained. |
| [Portal scheduler](../crates/media-hub-server/src/scheduler.rs) has one connection owner, priority admission and bounded queues; queue waits time out after ten seconds. Manual refresh initially uses `try_lock`. | A running slow command cannot be preempted. Refresh can fail just because the worker is occupied. The provider client has a 15-second HTTP timeout and retries some transient reads; the existing worker also imposes command deadlines (see A5.7). Measure effective deadlines rather than assuming every command lasts 30 seconds. |
| [Library](../crates/media-hub-library/src/lib.rs) already enables SQLite WAL, stores full snapshots, supports partial merges, and uses ordered-ID selection followed by page hydration. The catalog query uses OFFSET and may sort category membership; the API also looks up movie progress or season counts. | Existing design is a good foundation. Measure SQL query plan, membership scans, high offsets, per-page personalization, writer contention, raw JSON decoding and serialization before replacing anything. |
| `GET /catalog`, categories, counts and [search](../crates/media-hub-server/src/media.rs) are already local reads. [MCP title index](../crates/media-hub-library/src/remote-search-schema.sql) provides trigram FTS5. | Do not blame all slow reads on portal I/O. Audit request bridge queues, DB workers, HTTP proxy, event fan-out, query costs and artwork. Reuse the index where semantics permit; regular search is not automatically using it. |
| [Shared browse screen](../apps/web-ui/src/server-app.tsx) starts with 100 entries, appends pages, reloads the requested window on revision changes, maps all accumulated items into DOM, and filters only loaded items. | Increasing DOM/render work and repeated page reads. Category filtering misses unloaded matches. Unrelated sync events may invalidate useful client data; quantify. |
| [Client API errors](../apps/web-ui/src/server-api.ts) map unknown 502/503 responses to the reported generic upstream error; the status component appends previously-loaded-data text. Known provider codes have more specific messages. | Correlate the exact API path, HTTP status, safe error code and proxy/server logs; generic message alone cannot distinguish reverse-proxy failure from upstream failure. |

Hypotheses are not verified production root causes. Preserve current behavior until measurements identify regressions and tests cover replacement behavior.

## 3. References and decisions

Study these implementations as design references; do not copy code without checking license compatibility and provenance.

- [IPTVnator TV architecture](https://github.com/4gray/iptvnator/blob/master/docs/architecture/tv-application.md): virtual collection, seamless page append and Stalker provider-side sort. Compare its navigation, overscan, retry and focus handling with Media Hub's existing bounded episode window.
- [YnotV Stalker client](https://github.com/tbeezy/ynotv/blob/main/packages/local-adapter/src/stalker-client.ts): bounded native searched ordered-list walks; investigate query variants, category scope, series fallback and validation of search results. Treat support as provider-specific.
- [Stalker Portal Proxy](https://github.com/selva005/stalker-portal-proxy): investigate central authentication and separation of background and real-time connection pools. This is a reference, not a guarantee of compatible concurrency on this portal.
- [StalkerRelay](https://github.com/robleigh1991/stalkerrelay): shared authenticated session and stream-limit preservation; not a reason to add another service.
- [TanStack Virtual](https://tanstack.com/virtual/latest/docs/api/virtualizer): headless React windowing, stable keys and index-based scroll. Prefer extending existing windowing if it meets requirements; add a dependency only after a D-pad prototype demonstrates clear value.
- [SQLite FTS5](https://sqlite.org/fts5.html): reuse existing trigram indexing; assess Unicode, short terms and literal matching.

OTT Navigator and STBEmu are behavior benchmarks, not sources of verified open-source implementation details. No reverse engineering is required.

## 4. Target architecture

```text
Browser / Android TV shared UI
  virtualized lists + bounded metadata cache + lazy artwork
             | local snapshot/search API
             v
Axum -> local SQLite readers (WAL) -> compact catalog + FTS + profile overlay
             ^ page upserts / atomic snapshot reconciliation
             |
    resumable sync jobs, scoped invalidation, native search on demand
             |
    per-identity session coordinator (single-flight authentication)
             |          |                  |
         playback    interactive      background
        reserved      reserved         bounded
             \          |                 /
              authorized Stalker portal
```

Logical lanes are distinct from HTTP sockets, login sessions and media streams. Keep independent local readers and transport capacity even if provider concurrency is unsupported. Default to the existing serial provider behavior until authorized live verification. Do not add a second server, external cache or search engine.

## 5. Work packages and gates

### P0 — Baseline and provider capability investigation (mandatory first)

1. Record revision, server and reverse-proxy deployment, browser/TV models, catalog sizes, category and profile configuration (redacted), and upstream request profile. Test an authorized portal; coordinate exclusive test use if another player login could invalidate the session. Do not collect raw credentials, bearer tokens, MAC addresses, stream URLs or response bodies into committed logs.
2. Reproduce cold English Movies, warm revisit, full category scroll and last-item selection, category-filter hit in an unloaded page, global search, rapid category changes and play/EPG while syncing. Include browser, Android TV, direct server API, proxy endpoint and offline upstream. Run direct-client comparisons on the same network sequentially where session conflicts are possible.
3. Use existing traces (`MEDIA_HUB_TRACE=1`, client sessionStorage trace) and add instrumentation in implementation: correlation ID; route/status/error code; lane; queue depth/wait; HTTP duration and retries; page size/count; token generation/refresh count; DB queue/query/write/serialize time; bytes; client transport wait, parse/render/focus latency; cache hits/misses and artwork requests. Record p50/p95/p99, maximum, sample count, request counts, memory and CPU. Do not log search text by default.
4. Audit `get_all_channels`, VOD/series `get_ordered_list` category and page arguments, native `search`, optional `sortby=added` / `sortby=name`, wildcard and series endpoint variants. Compare first, middle and final pages with direct fixture truth. Test whether all-category queries preserve category membership, whether any page-size/bulk option is honored, whether reported totals change, and whether server-side search/sort is genuine or ignored. No assumed bulk/page-size capability or unbounded requests.
5. Compare same-token read-only request concurrency 1, 2, then 4 with one slow background page and a known lightweight interactive request; check token generation, response correctness, throughput, upstream errors, rate limits, server-side serialization, and normal playback. Separate pools vs one shared HTTP client with reserved permits: choose the simplest effective option. Stop on auth churn, provider errors, rate limits or playback interference; no concurrent independent handshakes. Keep the existing serial path as control.
6. Capture DB EXPLAIN QUERY PLAN and timing for category size 6k, 50k+ total titles, high offset, counts, favorite-pinned and recently played ordering, global search and writes during reads. Measure real response sizes for compact vs existing payloads.

**Gate:** owner reviews sanitized baseline, capability matrix per portal/profile type, concurrency results and selected fetch/search strategy. If live portal unavailable, continue only fixture-verifiable local improvements; keep concurrency and native-search expansion disabled.

### P1 — Isolate cached reads, errors and refresh admission

- Inventory all API/Android bridge/browser request paths against [A5.7 endpoint review](A5.7-HARDENING.md#scheduling-and-endpoint-review). Cached catalog, categories, counts, search and ordinary profile actions must never wait for a portal lock, connection, catalog sync or artwork. Keep local transport lanes independent and prevent a large response or long request from monopolizing them. Check reverse-proxy timeouts and HTTP error response format rather than simply increasing timeouts.
- Change explicit catalog refresh into an accepted asynchronous job (existing sync route pattern), with scoped progress/status, deduplication and explicit retry/cancel behavior. Coalesce requests by provider identity, kind and category; current catalog remains visible. No busy error just because the background job owns a guard. Prioritize requested category, not all categories. Respect cancellation on portal replacement, not accidental navigation away from an intentional durable refresh.
- Separate cache availability, freshness, completeness, last success, active refresh and last error. A warm snapshot is usable indefinitely until explicitly cleared, provider identity changes, or authorization/visibility policy prohibits access. Offline/stale status is informational, not a full-screen error. Distinguish server/proxy unreachable, queue timeout, upstream timeout/auth/HTTP/rate limit/invalid response, storage error, and unavailable cold data. Preserve specific errors across browser and TV transport.
- Use request/event generation IDs to discard obsolete UI responses, avoid broad invalidation on unrelated changes and publish scoped catalog changes at a bounded cadence. Coalesce updates instead of reloading every previously loaded page.

**Gate:** inject a silent portal and reverse-proxy 502/503 separately. Warm browsing/search, profile actions and local saved playback remain functional, correct and responsive. No cached catalog GET causes a provider request. Manual refresh returns quickly and shows job state; errors do not erase data or steal focus.

### P2 — Durable progressive catalog and restart-safe reconciliation

- Use existing SQLite tables and partial merge support where practical. Introduce only the schema fields/tables needed for per-identity/category generation, last complete snapshot, observed counts, fetched page checkpoints and stable provider ranks. Migrate transactionally; preserve watched/favorites/watch-next, download links and catalog IDs. Keep raw/provider-sensitive fields server-side.
- On cold sync, persist validated page results in small bounded transactions, deduplicate by provider identity/kind/item ID and category membership, and publish newly available titles/search entries after the first page. Show partial count and progress rather than treating it as the total. On refresh with a complete snapshot, preserve prior membership and stable display until successful reconciliation; safe new upserts may appear without removing unseen old rows. Persist staged generation and page progress; resume same generation where validated. If upstream ordering/total changes, revalidate overlapping boundaries or restart reconciliation safely rather than blindly skipping pages.
- Complete only after page coverage and termination criteria pass: verify positive page size, bounded maximum pages, uniqueness, totals where reliable, and no repeated-page loop. Out-of-order responses (if P3 permits) use page number plus row index, not completion order. A final transaction replaces membership/order, applies verified removals and publishes the new generation. Never delete based on failed, partial, searched or inconsistent response; do not erase profile history for removed content. Preserve accurate account and category visibility, including adult locks.
- Use `get_all_channels` where supported and membership fields validated, avoiding duplicate live category walks. For VOD/series prefer validated bulk/all-category paths only if membership and type are reliable; otherwise use paginated category requests. Deduplicate overlapping catalogs and avoid repeated requests where safe. Fetch title, stable ID, category, basic sort/display fields and artwork reference only; no per-title detail/season/episode hydration or image downloads during catalog scan.
- Schedule visible/requested categories first, then remaining categories enabled in at least one profile, maintaining honest search coverage. Define behavior for hidden categories and later enabling; do not crawl hidden-only categories by default unless needed for an explicit supported operation. Pause background scanning during sustained interactive pressure; ensure fair eventual progress.
- Replace unconditional six-hour full VOD/series recrawls with adaptive freshness. Proposed initial policy: category list check on demand/start and daily; cheap recent-item probes for active catalogs every 1–6 hours only if sort semantics validated; full reconciliation roughly weekly or explicit refresh, staggered by category. Live channels retain separate freshness policy. A successful recent probe is not proof of a complete snapshot; deletions, moves and edits require reconciliation. Without reliable timestamps/sort or deltas, run resumable full walks at bounded intervals. Track per-category successful reconciliation independently.
- Use exponential backoff with jitter, honor Retry-After, stop/cool down on authentication failures or repeated errors, cancel obsolete identity jobs. Bound pending jobs, memory, disk and request budgets; do not retry entire categories indefinitely. Preserve last good data after restart and outages.

**Gate:** simulated 6k category first page becomes usable before last; kill/restart at intermediate pages, fail last page, inject duplicates/reordering and malformed totals. Existing warm snapshot remains intact, search includes verified available rows, successful completion exactly matches fixture membership/order, and no cross-profile/portal leakage.

### P3 — Shared-session concurrency and starvation prevention (capability gated)

- Separate session coordinator from transport. Maintain one authenticated identity/token and consistent device headers, cookie state and provider profile. Make authentication/refresh single-flight; use token generation checks so a stale 401 cannot invalidate newer credentials. Coordinate requests with auth changes; refresh once for retry-safe reads; never blindly retry non-idempotent writes or ambiguous playback starts. Keep portal identity changes atomic and cancel old generation work.
- Start with one background metadata request and one interactive slot if P0 confirms same-token concurrency. Reserve capacity for playback/link resolution and cleanup; serialize lease transitions and provider mutations. Evaluate independent HTTP pools or reserved concurrency permits with existing reqwest transport; do not count idle pooled sockets as actual capacity. Only raise background parallelism to two, then at most four after real measurements; enforce an account-wide limit and request-rate budget. Maintain per-lane deadlines, bounded fair queues, cancellation, deduplication and a circuit breaker. Background retries must release capacity and back off; interactive search must not consume reserved playback capacity.
- Use page-level tasks for catalog reads with deterministic assembly; never parallelize stateful operations (handshake, profile changes, favorites writes, playback session transitions) without explicit proof. Where provider serializes internally or concurrency causes auth/stream problems, automatically or explicitly fall back to single-worker yielding with short bounded background calls and pause crawls while interactive requests wait. Do not spin up alternate MACs, duplicate logins or additional streams as a workaround.
- Keep connection/metadata concurrency configuration independent of existing `allow_multiple_streams`. Multiple HTTP metadata requests do not authorize multiple media streams. Preserve single-stream policy, playback link lifetime, cleanup and MCP operations across both paths.
- Test response generation, cookie handling, concurrent 401s, timeouts, 429/503, rate-limit fallback, queue saturation, shutdown, portal switch and streaming alongside reads. Retain one-account serial mode for incompatible portals.

**Gate:** owner-authorized physical tests show no token churn, wrong data, account lockout, stream-limit regression or playback starvation with background work. Synthetic tests prove lane isolation and bounded queues. If not met, ship serial fallback and local improvements; do not enable unsupported concurrency.

### P4 — Compact local catalog API, indexed search and native search fallback

- Keep existing paged API/MCP clients compatible. Introduce a bounded compact catalog projection or snapshot endpoint (choose after P0): stable ID/kind/title, basic sort fields, category membership or scoped category ID, optional artwork reference, minimal profile flags. Return snapshot revision/completeness/count; use compression/conditional requests where effective. Avoid raw JSON, full metadata, stream commands, and unnecessary per-page joins. Bulk-load 6k compact entries if measured payload/TV memory permits; otherwise fetch a first window and bounded chunks ahead, retaining title index and stable random access. No requirement to load all rich records or entire catalog into device memory.
- Optimize SQLite only against measured query plans. Candidate improvements: category+sort index, cursor/keyset pagination or snapshot-stable index ranges, scoped counts, batch profile overlays for requested IDs, reuse season-count/progress results per revision. Preserve provider/name/recent/favorite ordering and profile semantics, tie-break by stable ID. Never mix pages across revisions without reconciliation.
- Category filter and global search must cover all eligible cached rows, not just current DOM or first 100 items. Reuse FTS5 trigram/index primitives from MCP, with exact/prefix/substring ranking, normalized Unicode/case/diacritics where appropriate, safe parameter binding and tested short-query fallback. Keep MCP fuzzy/phonetic lookup semantics intact. Query visibility first or in the same SQL query before exposing counts/results; verify index updates for inserts, deletes, rename and account changes.
- Hybrid search: local results appear immediately; if coverage is incomplete, optionally issue bounded native portal search for that identity and supported kind/category. Debounce ~250–400 ms, require a useful query length (proposed 2–3 characters), cancel superseded queued jobs, deduplicate identical in-flight queries, cap pages/time/requests and support explicit next results if needed. For warm complete catalogs use local search by default; optional explicit upstream lookup for very recent titles. No automatic full portal scan per keystroke.
- Probe request example (illustrative, URL-encode values; use the negotiated MAG profile):
  `type=vod&action=get_ordered_list&category=*&search=Interstellar&p=1&JsHttpRequest=1-xml`.
  Verify exact parameter spelling, endpoint, wildcard behavior, returned type and matching semantics; handle supported series variant/fallback. Detect ignored search by checking unrelated results and controlled no-match queries. If unsupported, mark capability and use local search plus normal background fill. Native results may be cached as partial item observations only, not a complete category or trusted membership unless proven. Enforce profile/category/parental visibility on native hits; omit unknown-scope items when authorization cannot be determined. Merge by stable item ID and present stable ordering/focus; label incomplete or failed upstream search without hiding local matches.
- Invalidate short-lived native query cache on relevant revision/identity/authorization changes. Never persist queries or remote search payloads outside existing privacy policy. Keep cache-only global search and offline search independent of provider.

**Gate:** matches beyond first 100 available in category and global search. Cold fixture finds uncached known title with native search without full crawl; ignored parameter, missing/partial pages and auth errors fall back honestly. No adult or other account results leak. Cached API targets and payload budgets met with realistic catalogs.

### P5 — Shared UI virtual scrolling, client cache and lazy assets

- Prototype the existing bounded episode-window approach vs TanStack Virtual for movie/series list and poster grid, Live TV, catch-up channel list and search. Use a single shared implementation where semantics match. Keep DOM proportional to viewport plus overscan, not accumulated entries; preserve responsive column geometry, placeholders and scroll anchors.
- Navigate by logical index and stable item key rather than only mounted DOM. On D-pad/keyboard movement across virtual boundary, scroll target into view, mount it, and focus after layout; cancel stale focus requests. Preserve selected key, category, sort, filter, scroll and focus on Back, artwork updates, favorite/watch toggles, and catalog revisions. Handle rapid repeat, first/last item, missing/deleted selection, list/grid toggle, resizing, and browser pointer/wheel without accidental playback. Follow [navigation rules](UI_NAVIGATION.md); update mockup only for intentional behavior/layout changes during implementation.
- Cache compact snapshots/windows keyed by server, identity/grant, profile, parental state, sort, category and revision; retain usable last-known list while updating; bound entries/bytes and evict least-recently used windows. Clear protected data on account/profile/unlock transitions and logout. Prefer memory cache with server persistence; consider device persistence only if measured startup needs justify secure partitioning and invalidation.
- Load visible/near-visible artwork only, with stable placeholders and fixed aspect ratio. Deduplicate, bound concurrency/cache size, cancel offscreen requests and back off on failures; use small thumbnails and independent transport. Do not let artwork failures affect title rendering or focus. Fetch detail, episode lists, current-channel EPG and selected catch-up date only on demand; retain existing on-demand cache rules. Never prefetch stream URLs.
- Remove sequential UI page replay on broad revision events. Prefetch only neighboring compact windows, coalesce selection changes, apply item-specific state updates without remounting large grids, and separate metadata readiness from image readiness. Display completeness/progress and retry unobtrusively; user can browse cached results while sync is running.

**Gate:** 6k category and 50k+ catalog fixture; sustained fast D-pad/keyboard/wheel movement to end and back with bounded DOM/memory, no focus disappearance, correct ordering and no artwork storm. Validate physical Android TV and browser Chrome/Firefox; compare against approved mockup and current episode navigation.

### P6 — Integration, fault injection and release qualification

- Build a deterministic Stalker fixture with 6k English movies, 50k+ mixed titles, overlapping categories, 10k episodes, real-looking pagination, variable page size, changing totals, partial native search and supported/unsupported sort. Add request counters, delays, hangs, 401 token rollover, 429 Retry-After, 502/503, duplicate pages, stale responses, proxy failures and connection caps. Assert backend and client contracts, not just snapshots of rendered UI.
- Test cold/warm/restart, interrupted sync, offline portal, portal/profile switches, concurrent searches and repeated requests, explicit refresh, full scan while playback/mutations/EPG run, favorites/watch history and single-stream limits, logout and parental lock. Verify no leaked workers, growing queues, stale generation writes or leaked leases; check existing A5.6 MCP remote playback and search regression.
- Add targeted Rust unit/integration and shared Playwright tests and Android bridge tests. Run existing `make regression`, backend tests and relevant workspace/browser/Android checks per [AGENTS.md](../AGENTS.md); build/test APK and use physical TV on authorized portal. No bypassing existing checks. Record fixture vs real measurements separately, revisions, commands, test outcomes and remaining limitations. Update [architecture](ARCHITECTURE.md), [database](DATABASE.md), [protocol](PROTOCOL.md), [known issues](KNOWN-ISSUES.md) and roadmap/verification as applicable during implementation, not as part of this isolated proposal.
- Roll out behind a conservative compatibility flag only where needed (native search and parallel metadata capability); default serial until approved. Preserve existing DB and API compatibility; provide disable/fallback steps that do not delete user data. Test upgrades and rollback, document operational settings and monitoring; no release until owner verifies live behavior.

## 6. Proposed measurable acceptance criteria

All timings are goals, not current measurements. Measure p95 over at least 50 representative warm operations per route/device, with cold tests repeated at least five times; report sample counts, p50/p95/p99 where meaningful, max, errors and bytes. Specify deployment hardware, network and build type. Separate cache-warm vs cold, server-only vs end-to-end vs physical input. P0 may refine targets with owner approval, not silently relax them.

| Metric | Target |
| --- | --- |
| Cached categories, compact catalog window and indexed search API | p95 <100 ms on target server |
| Warm category switch to visible usable titles | p95 <200 ms on both production clients (artwork excluded) |
| 6,000 compact items ready for local browsing/filtering | p95 <500 ms on warm deployment LAN if bulk feasible; otherwise same visible-window goal and correct access to any index without serial replay |
| Global/category cached search | p95 <100 ms server, <200 ms usable UI excluding intentional input debounce |
| Cold first usable page | within 500 ms after successful first portal response, with progressive availability; total upstream time reported separately |
| Native cold-cache matching title | first matching portal response rendered within 500 ms; upstream latency reported separately; no full crawl prerequisite |
| Directional key-to-focus | p95 <50 ms; no missed focus transitions; aim for 60 FPS within target display limits |
| Cached scrolling and filtering | zero catalog-related portal calls; DOM bounded by viewport plus overscan (initial target <=120 movie cards or channel rows; document per-layout bound) |
| Idle/long scrolling memory | no unbounded growth; record peak and settled JS/TV/server RSS, artwork/cache budgets; no regression to A5.6 remote service accepted 50 MiB PSS target |
| Warm catalog during portal outage | browse/search/profile changes and locally saved playback remain usable; no empty replacement or generic upstream error on local-only reads |
| Refresh admission | p95 <200 ms to accepted job/status, independent of upstream latency |
| Background contention | zero starvation-induced playback admission timeouts in mixed workload; capable parallel mode interactive start not delayed by stalled background page; serial fallback bounded by active command deadline |
| Sync correctness | full membership and ordering match fixture; partial results visible; restart resumes safely; failed refresh never destroys last good snapshot |
| Upstream load | measure calls, retries, bytes and requests/second against P0; no repeated page fetch for warm browsing, no per-title enrichment during catalog crawl, no auth churn or rate-limit increase |

Never promise instant first-ever complete catalog if portal only offers sequential paginated reads. Responsiveness comes from showing valid available titles, native search when supported, durable local persistence and avoiding unnecessary work.

## 7. Implementation order and owner checkpoints

- P0: baseline + compatibility report. Approval required before enabling concurrent portal reads.
- P1/P2: local isolation and durable sync first; demonstrate cold progress, warm offline and safe restart.
- P3: parallel metadata experiment; ship only proven mode, keep fallback. P4/P5 can proceed independently of P3 approval.
- P4/P5: search, compact lists and D-pad-safe virtualization; prioritize the 6k English Movies reproduction.
- P6: complete mixed-workload, security, browser, TV and MCP verification. Owner reviews before merge/release.

Use small reviewable commits by package, maintain regression coverage at each gate, and report unverified provider assumptions explicitly. Keep this proposal separate from A5.6 implementation work. No changes to CI policy are needed for this Markdown-only branch; see [CI documentation](CI.md#documentation-only-changes).
