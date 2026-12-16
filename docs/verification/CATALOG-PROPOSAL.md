# Catalog performance improvement plan

See the [detailed implementation plan](CATALOG-DESIGN.md) for delivery order, proposed API and storage contracts, verification and rollback.

Status: **serial catalog implementation landed; production qualification pending**. See [verification and remaining work](CATALOG-PERFORMANCE.md). Owner report: December 15, 2026.
Base: `a5.6` at `8c10d6cb2a468d2ab2a8e153ffcba8a654b688ee`.
This is a follow-up to [A5.7 hardening](HARDENING.md), not a reversal of its historical acceptance or a new numbered milestone. New live reports supersede the earlier performance assessment for qualification purposes. The existing A5.7 single-connection precaution remains the default until the explicit concurrency gate below passes.

## 1. Objective and scope

Make catalog navigation, filtering and search feel local, regardless of portal latency. The reported English Movies category contains approximately 6,000 entries; the owner observes long loading/scroll delays and frequent “The upstream service is unavailable. Retry shortly. Showing previously loaded data” messages. Other clients on the same portal reportedly behave much better. Neither their internal design nor the precise cause of the deployed errors has been measured.

- Retain Rust/Axum, SQLite and the shared React UI for browser and Android TV. Preserve the Android remote service, MCP API, stream leases, parental restrictions, profile data and provider compatibility.
- Treat catalog titles, IDs, category memberships, counts and sort keys as durable local data. Separate artwork, rich metadata, episodes, EPG, catch-up and playback resolution from catalog hydration.
- Make warm browsing independent of upstream availability. Make cold and incomplete data available progressively, with honest completeness indicators. Do not require a full catalog crawl before presenting search results.
- Prevent background metadata requests from starving interactive work, without exceeding provider limits. Do not create additional authenticated identities or evade account/stream restrictions.
- No implementation, dependencies, workflow changes or release changes are part of the planning commit.

### First delivery — fast browsing with one portal request at a time

Qualify the following path with parallel requests disabled. Start with English Movies in the shared UI. Measure each change against the same fixture before expanding to other views.

1. **Open a warm category.** Paint the first visible rows from memory or request them immediately from SQLite. Let counts, progress badges and images arrive independently. A client cache miss currently incurs up to [200 ms](../../apps/web-ui/src/navigation.ts) before the request starts, even with warm SQLite. Coalesce rapid focus changes and cancel superseded reads through the browser and [TV bridge](../../apps/android-tv/app/src/main/java/top/aalay/mediahub/TvServer.kt). Keep deliberate delays for expensive previews separate.
2. **Filter locally and jump directly.** While displaying the first rows, load a compact ordered list of authorized IDs and titles for the selected category at the same revision. Filter in memory, preserve sort order and fetch display data in batches only for visible IDs plus overscan. Virtualize from the first page. Jump directly to item 5,900 without fetching intervening pages. If the title list exceeds the device budget, use bounded chunks and query SQLite for missing matches after typing settles. Preserve [quick filtering](../REQUIREMENTS.md) without a request per keystroke. Indicate incomplete coverage while loading.
3. **Keep the view stable during sync.** Patch badges in place. If membership or order changes, refresh the relevant index and visible window around the focused ID. Unrelated updates must cause zero reads for the open category. Keep rendering the authorized snapshot while its replacement loads. Discard superseded work before it enters a queue where possible.
4. **Open a cold category.** Send an explicit, deduplicated priority hint for the settled selection when coverage is missing. Promote that category at the next page boundary, publish its first validated page, then fill ahead of the viewport before resuming idle sync. Keep catalog GETs local. Never require earlier categories to finish first. If the portal only supports sequential pagination, show available matches and progress as pages arrive.

Measure warm SQLite with an empty client cache separately from a repeat visit in the same client. Run both while a background portal request is stalled. Only portal-dependent actions should be waiting on that request.

## 2. Source audit and hypotheses

| Observation on base branch | Consequence / verification required |
| --- | --- |
| [Provider catalog pagination](../../crates/media-hub-providers/src/stalker.rs) calls `get_ordered_list` one page at a time, accumulates rows and filters/deduplicates at the end. | Cold catalogs need many requests. Count requests, reported page size, time and repeated/overlapping pages; a 6,000-entry category with 14 rows/page needs 429 requests (illustrative only). |
| [API refresh and maintenance](../../crates/media-hub-server/src/api.rs) loops through category steps, yields the portal guard between pages and commits through `merge_category` only after the full category succeeds. Background sync checks hourly and skips complete snapshots less than six hours old. | Partial results are invisible on cold sync; interrupted refresh loses new progress. Expired large categories trigger expensive recrawls. A working previous snapshot is retained. |
| [Portal scheduler](../../crates/media-hub-server/src/scheduler.rs) has one connection owner, priority admission and bounded queues; queue waits time out after ten seconds. Manual refresh initially uses `try_lock`. | A running slow command cannot be preempted. Refresh can fail just because the worker is occupied. The provider client has a 15-second HTTP timeout and retries some transient reads; the existing worker also imposes command deadlines (see A5.7). Measure effective deadlines rather than assuming every command lasts 30 seconds. |
| [Library](../../crates/media-hub-library/src/lib.rs) already enables SQLite WAL, stores full snapshots, supports partial merges, and uses ordered-ID selection followed by page hydration. The catalog query uses OFFSET and may sort category membership; the API also looks up movie progress or season counts. | Existing design is a good foundation. Measure SQL query plan, membership scans, high offsets, per-page personalization, writer contention, raw JSON decoding and serialization before replacing anything. |
| `GET /catalog`, categories, counts and [search](../../crates/media-hub-server/src/media.rs) are already local reads. [MCP title index](../../crates/media-hub-library/src/remote-search-schema.sql) provides trigram FTS5. | Do not blame all slow reads on portal I/O. Audit request bridge queues, DB workers, HTTP proxy, event fan-out, query costs and artwork. Reuse the index where semantics permit; regular search is not automatically using it. |
| [Shared browse screen](../../apps/web-ui/src/server-app.tsx) starts with 100 entries, appends pages, reloads the requested window on revision changes, maps all accumulated items into DOM, and filters only loaded items. | Increasing DOM/render work and repeated page reads. Category filtering misses unloaded matches. Unrelated sync events may invalidate useful client data; quantify. |
| A [catalog event](../../apps/web-ui/src/server-api.ts) evicts pages across kinds. The UI restarts at offset zero and awaits each page before publishing the replacement. | At 6,000 loaded items this can replay 60 sequential 100-item reads. Another revision can interrupt and restart the replay. Trace reads started, canceled and completed per event alongside time to usable results. |
| The [server](../../crates/media-hub-server/src/state.rs) uses one [SQLite browse worker](../../crates/media-hub-core/src/store.rs) for catalog pages, counts, search and some profile checks. Each movie or series page can also load [all matching progress or season counts](../../crates/media-hub-library/src/personalization.rs) for that profile or account. | A slow count or obsolete page can delay unrelated reads even with an idle portal. Measure queue wait separately from SQL time. Scope extras to visible IDs, coalesce counts by visibility and revision, and isolate expensive reads if contention remains. |
| [Client API errors](../../apps/web-ui/src/server-api.ts) map unknown 502/503 responses to the reported generic upstream error; the status component appends previously-loaded-data text. Known provider codes have more specific messages. | Correlate the exact API path, HTTP status, safe error code and proxy/server logs; generic message alone cannot distinguish reverse-proxy failure from upstream failure. |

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
5. Establish the serial baseline with one slow background page, an interactive request and playback. Record actual portal calls in flight, timing, token generation, correctness and errors. Defer all parallel probes to P3, including detection of provider support.
6. Capture DB EXPLAIN QUERY PLAN and timing for category size 6k, 50k+ total titles, high offset, counts, favorite-pinned and recently played ordering, global search and writes during reads. Measure real response sizes for compact vs existing payloads.

Build the [shared fixture](#p6--integration-fault-injection-and-release-qualification) here with 6k English movies, 50k+ mixed titles, request counters, stalled responses and revision events. Set payload and memory budgets from physical TV measurements. Add fault cases as each package needs them. Capture the route and code for each stall. In particular, distinguish a 429 `portal_busy` from a proxy 502/503, a queued SQLite read and a blocked render.

**Gate:** owner reviews sanitized baseline, capability matrix per portal/profile type and selected fetch/search strategy. If live portal unavailable, continue only fixture-verifiable local improvements. Keep concurrency and native-search expansion disabled.

### P1 — Isolate cached reads, errors and refresh admission

- Inventory all API/Android bridge/browser request paths against [A5.7 endpoint review](HARDENING.md#scheduling-and-endpoint-review). Cached catalog, categories, counts, search and ordinary profile actions must never wait for a portal lock, connection, catalog sync or artwork. Keep local transport lanes independent and prevent a large response or long request from monopolizing them. Check reverse-proxy timeouts and HTTP error response format rather than simply increasing timeouts.
- Extend the existing asynchronous sync route with optional kind/category scope and job status. Preserve unscoped sync and the synchronous refresh response for older clients. Move the shared UI to the asynchronous path and distinguish admission from completion. Coalesce by provider identity, kind and category, promote existing work and return status even when the portal is occupied. Support retry and cancellation. Cancel obsolete jobs on portal replacement and retain intentional refreshes across navigation.
- Separate cache availability, freshness, completeness, last success, active refresh and last error. A warm snapshot is usable indefinitely until explicitly cleared, provider identity changes, or authorization/visibility policy prohibits access. Offline/stale status is informational, not a full-screen error. Distinguish server/proxy unreachable, queue timeout, upstream timeout/auth/HTTP/rate limit/invalid response, storage error, and unavailable cold data. Preserve specific errors across browser and TV transport.
- Use request/event generation IDs to discard obsolete UI responses, avoid broad invalidation on unrelated changes and publish scoped catalog changes at a bounded cadence. Coalesce updates instead of reloading every previously loaded page.

**Gate:** with a silent portal and reachable server, warm browsing/search, profile actions and local saved playback remain functional. No cached catalog GET causes a provider request. Manual refresh returns quickly and shows job state. Separately inject proxy 502/503 and server disconnection. Keep already authorized client data usable within its authorization lifetime, report unavailable operations accurately and recover on reconnect without losing focus. Server-only data and saved streams require connectivity.

### P2 — Durable progressive catalog and restart-safe reconciliation

- Use existing SQLite tables and partial merge support where practical. Introduce only the schema fields/tables needed for per-identity/category generation, last complete snapshot, observed counts, fetched page checkpoints and stable provider ranks. Migrate transactionally; preserve watched/favorites/watch-next, download links and catalog IDs. Keep raw/provider-sensitive fields server-side.
- On cold sync, persist validated page results in small bounded transactions, deduplicate by provider identity/kind/item ID and category membership, and publish newly available titles/search entries after the first page. Show partial count and progress rather than treating it as the total. On refresh with a complete snapshot, preserve prior membership and stable display until successful reconciliation; safe new upserts may appear without removing unseen old rows. Persist staged generation and page progress; resume same generation where validated. If upstream ordering/total changes, revalidate overlapping boundaries or restart reconciliation safely rather than blindly skipping pages.
- Complete only after page coverage and termination criteria pass: verify positive page size, bounded maximum pages, uniqueness, totals where reliable, and no repeated-page loop. Out-of-order responses (if P3 permits) use page number plus row index, not completion order. A final transaction replaces membership/order, applies verified removals and publishes the new generation. Never delete based on failed, partial, searched or inconsistent response; do not erase profile history for removed content. Preserve accurate account and category visibility, including adult locks.
- Use `get_all_channels` where supported and membership fields validated, avoiding duplicate live category walks. For VOD/series prefer validated bulk/all-category paths only if membership and type are reliable; otherwise use paginated category requests. Deduplicate overlapping catalogs and avoid repeated requests where safe. Fetch title, stable ID, category, basic sort/display fields and artwork reference only; no per-title detail/season/episode hydration or image downloads during catalog scan.
- Schedule visible/requested categories first, then remaining categories enabled in at least one profile, maintaining honest search coverage. Define behavior for hidden categories and later enabling; do not crawl hidden-only categories by default unless needed for an explicit supported operation. Pause background scanning during sustained interactive pressure; ensure fair eventual progress.
- Preserve server-side fields needed for [playback](../../crates/media-hub-core/src/lib.rs), series identity and [parental checks](../../crates/media-hub-library/src/parental.rs) even when sending only titles and IDs to clients. For locked sessions, withhold live channels with unresolved restriction status from all views, counts and playback. Check protected memberships even in hidden categories. Test an unflagged channel listed first under General and later under a hidden adult category, including after interruption and restart.
- Replace unconditional six-hour full VOD/series recrawls with adaptive freshness. Proposed initial policy: category list check on demand/start and daily; cheap recent-item probes for active catalogs every 1–6 hours only if sort semantics validated; full reconciliation roughly weekly or explicit refresh, staggered by category. Live channels retain separate freshness policy. A successful recent probe is not proof of a complete snapshot; deletions, moves and edits require reconciliation. Without reliable timestamps/sort or deltas, run resumable full walks at bounded intervals. Track per-category successful reconciliation independently.
- Use exponential backoff with jitter, honor Retry-After, stop/cool down on authentication failures or repeated errors, cancel obsolete identity jobs. Bound pending jobs, memory, disk and request budgets; do not retry entire categories indefinitely. Preserve last good data after restart and outages.

**Gate:** simulated 6k category first page becomes usable before last; kill/restart at intermediate pages, fail last page, inject duplicates/reordering and malformed totals. Existing warm snapshot remains intact, search includes verified available rows, successful completion exactly matches fixture membership/order, and no cross-profile/portal leakage.

### P3 — Shared-session concurrency and starvation prevention (capability gated)

**Portal settings.** Add **Allow parallel portal requests** to the shared [portal editor](../../apps/web-ui/src/server-app.tsx) for users who can manage that portal. Help text: “Allow up to two requests at once so browsing or playback can continue during a refresh. Leave off if your provider allows only one request at a time.” Keep the existing stream setting separate.

- Persist `allow_parallel_requests` per saved portal through [portal settings](../../crates/media-hub-core/src/portal_settings.rs) and the [management API](../../crates/media-hub-server/src/portals.rs). Default off for new and existing portals. Preserve the value on omitted fields from older clients editing the same identity. Reset to off when replacing the provider identity. Never inherit the previous portal’s setting on a switch.
- **Off:** serialize portal requests, including probes. Yield between pages, prioritize playback and bound each background operation below the interactive queue deadline. The switch must be usable while sync is busy. On disable, stop admitting overlapping calls immediately and drain outstanding work without disrupting playback.
- **On:** after owner authorization, compare the serial baseline with at most two concurrent portal API requests across all clients and jobs for the identity. Allow at most one background request. Give playback and cleanup first claim on the next free slot, then interactive work. Pause background admission while interactive work waits. Keep the limit independent of media streams, artwork and local API reads.
- On rate limiting, authentication churn, inconsistent responses or playback interference, stop parallel admission, honor cooldowns and return to serial operation. Show the effective mode and reason in portal settings. Persist the fallback to off and require explicit re-enabling before another parallel attempt. Never probe automatically when off.

- Separate session coordinator from transport. Maintain one authenticated identity/token and consistent device headers, cookie state and provider profile. Make authentication/refresh single-flight; use token generation checks so a stale 401 cannot invalidate newer credentials. Coordinate requests with auth changes; refresh once for retry-safe reads; never blindly retry non-idempotent writes or ambiguous playback starts. Keep portal identity changes atomic and cancel old generation work.
- Enforce admission at the shared transport, including retries. Count active requests, excluding idle pooled sockets. Maintain a request-rate budget, deadlines, bounded fair queues, cancellation and deduplication. Release capacity during retry backoff.
- Serialize handshakes, profile changes, favorites writes and playback session transitions. If the provider serializes requests internally, keep serial mode. Never create extra identities, logins or media streams to improve catalog throughput.
- Keep connection/metadata concurrency configuration independent of existing `allow_multiple_streams`. Multiple HTTP metadata requests do not authorize multiple media streams. Preserve single-stream policy, playback link lifetime, cleanup and MCP operations across both paths.
- Test response generation, cookie handling, concurrent 401s, timeouts, 429/503, rate-limit fallback, queue saturation, shutdown, portal switch and streaming alongside reads. Retain one-account serial mode for incompatible portals.

**Gate:** assert peak request counts with simultaneous browser and TV clients, including retries, legacy settings, restart, switching between differently configured portals, disabling during sync and forced fallback. Verify both modes with multiple streams disabled. Require a measured improvement over serial operation on an authorized compatible portal without token churn, wrong data, account lockout, stream-limit regression or playback starvation. Otherwise ship the serial improvements alone.

### P4 — Compact local catalog API, indexed search and native search fallback

- Keep existing paged API/MCP clients compatible. Introduce a bounded compact catalog projection or snapshot endpoint (choose after P0): stable ID/kind/title, basic sort fields, category membership or scoped category ID, optional artwork reference, minimal profile flags. Return snapshot revision/completeness/count; use compression/conditional requests where effective. Avoid raw JSON, full metadata, stream commands, and unnecessary per-page joins. Bulk-load 6k compact entries if measured payload/TV memory permits; otherwise fetch a first window and bounded chunks ahead, retaining title index and stable random access. No requirement to load all rich records or entire catalog into device memory.
- Optimize SQLite only against measured query plans. Candidate improvements: category+sort index, cursor/keyset pagination or snapshot-stable index ranges, scoped counts, batch profile overlays for requested IDs, reuse season-count/progress results per revision. Preserve provider/name/recent/favorite ordering and profile semantics, tie-break by stable ID. Never mix pages across revisions without reconciliation.
- Category filter and global search must cover all eligible cached rows, not just current DOM or first 100 items. Reuse FTS5 trigram/index primitives from MCP, with exact/prefix/substring ranking, normalized Unicode/case/diacritics where appropriate, safe parameter binding and tested short-query fallback. Keep MCP fuzzy/phonetic lookup semantics intact. Query visibility first or in the same SQL query before exposing counts/results; verify index updates for inserts, deletes, rename and account changes.
- Hybrid search: local results appear immediately; if coverage is incomplete, optionally issue bounded native portal search for that identity and supported kind/category. Debounce ~250–400 ms, require a useful query length (proposed 2–3 characters), cancel superseded queued jobs, deduplicate identical in-flight queries, cap pages/time/requests and support explicit next results if needed. For warm complete catalogs use local search by default; optional explicit upstream lookup for very recent titles. No automatic full portal scan per keystroke.
- Probe request example (illustrative, URL-encode values; use the negotiated MAG profile):
  `type=vod&action=get_ordered_list&category=*&search=Interstellar&p=1&JsHttpRequest=1-xml`.
  Verify exact parameter spelling, endpoint, wildcard behavior, returned type and matching semantics; handle supported series variant/fallback. Detect ignored search by checking unrelated results and controlled no-match queries. If unsupported, mark capability and use local search plus normal background fill. Native results may be cached as partial item observations only, not a complete category or trusted membership unless proven. Enforce profile/category/parental visibility on native hits; omit unknown-scope items when authorization cannot be determined. Merge by stable item ID and present stable ordering/focus; label incomplete or failed upstream search without hiding local matches.
- Invalidate short-lived native query cache on relevant revision/identity/authorization changes. Never persist queries or remote search payloads outside existing privacy policy. Keep cache-only global search and offline search independent of provider.
- Before offering an uncached hit as playable, validate its real membership and resolve the minimal server record required by [details](../../crates/media-hub-server/src/media.rs) and [playback](../../crates/media-hub-server/src/sessions.rs). Recheck visibility on selection. Verify search → details → playback before the normal crawl reaches that title. Keep quick filtering local to the selected category.

**Gate:** matches beyond first 100 available in category and global search. Cold fixture finds uncached known title with native search without full crawl; ignored parameter, missing/partial pages and auth errors fall back honestly. No adult or other account results leak. Cached API targets and payload budgets met with realistic catalogs.

### P5 — Shared UI virtual scrolling, client cache and lazy assets

- Prototype the existing bounded episode-window approach vs TanStack Virtual for movie/series list and poster grid, Live TV, catch-up channel list and search. Use a single shared implementation where semantics match. Keep DOM proportional to viewport plus overscan, not accumulated entries; preserve responsive column geometry, placeholders and scroll anchors.
- Navigate by logical index and stable item key rather than only mounted DOM. On D-pad/keyboard movement across virtual boundary, scroll target into view, mount it, and focus after layout; cancel stale focus requests. Preserve selected key, category, sort, filter, scroll and focus on Back, artwork updates, favorite/watch toggles, and catalog revisions. Handle rapid repeat, first/last item, missing/deleted selection, list/grid toggle, resizing, and browser pointer/wheel without accidental playback. Follow [navigation rules](../UI_NAVIGATION.md); update mockup only for intentional behavior/layout changes during implementation.
- Cache compact snapshots/windows keyed by server, identity/grant, profile, parental state, sort, category and revision; retain usable last-known list while updating; bound entries/bytes and evict least-recently used windows. Clear protected data on account/profile/unlock transitions and logout. Prefer memory cache with server persistence; consider device persistence only if measured startup needs justify secure partitioning and invalidation.
- Load visible/near-visible artwork only, with stable placeholders and fixed aspect ratio. Deduplicate, bound concurrency/cache size, cancel offscreen requests and back off on failures; use small thumbnails and independent transport. Do not let artwork failures affect title rendering or focus. Fetch detail, episode lists, current-channel EPG and selected catch-up date only on demand; retain existing on-demand cache rules. Never prefetch stream URLs.
- Remove sequential UI page replay on broad revision events. Prefetch only neighboring compact windows, coalesce selection changes, apply item-specific state updates without remounting large grids, and separate metadata readiness from image readiness. Display completeness/progress and retry unobtrusively; user can browse cached results while sync is running.

**Gate:** 6k category and 50k+ catalog fixture; sustained fast D-pad/keyboard/wheel movement to end and back with bounded DOM/memory, no focus disappearance, correct ordering and no artwork storm. Validate physical Android TV and browser Chrome/Firefox; compare against approved mockup and current episode navigation.

### P6 — Integration, fault injection and release qualification

- Extend the deterministic Stalker fixture from P0 with overlapping categories, 10k episodes, realistic pagination, variable page size, changing totals, partial native search and supported/unsupported sort. Exercise delays, hangs, 401 token rollover, 429 Retry-After, 502/503, duplicate pages, stale responses, proxy failures and connection caps. Assert backend and client contracts.
- Test cold/warm/restart, interrupted sync, offline portal, portal/profile switches, concurrent searches and repeated requests, explicit refresh, full scan while playback/mutations/EPG run, favorites/watch history and single-stream limits, logout and parental lock. Verify no leaked workers, growing queues, stale generation writes or leaked leases; check existing A5.6 MCP remote playback and search regression.
- Add targeted Rust unit/integration and shared Playwright tests and Android bridge tests. Run existing `make regression`, backend tests and relevant workspace/browser/Android checks per [AGENTS.md](../../AGENTS.md); build/test APK and use physical TV on authorized portal. No bypassing existing checks. Record fixture vs real measurements separately, revisions, commands, test outcomes and remaining limitations. Update [architecture](../ARCHITECTURE.md), [database](../DATABASE.md), [protocol](../PROTOCOL.md), [known issues](../KNOWN-ISSUES.md) and roadmap/verification as applicable during implementation, not as part of this isolated proposal.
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
- P1 + focused P4/P5 work: demonstrate the first delivery on a warm 6k English Movies category with a stalled portal. Include an empty client cache, last-title filter, jump to the end and repeated unrelated sync events.
- P2: prioritize cold selections, demonstrate progressive results, safe restart and warm use during a portal outage.
- Finish P4/P5 across views and both production clients. Qualify local browsing in serial mode before any parallel experiment.
- P3: optional per-portal parallel requests after the above measurements. Verify the off switch and fallback before live experiments.
- P6: complete mixed-workload, security, browser, TV and MCP verification. Owner reviews before merge/release.

Use small reviewable commits by package, maintain regression coverage at each gate, and report unverified provider assumptions explicitly. Keep this proposal separate from A5.6 implementation work. No changes to CI policy are needed for this Markdown-only branch; see [CI documentation](../CI.md#documentation-only-changes).
