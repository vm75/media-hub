# performance, usability and playback hardening

**Accepted December 15, 2026.** The owner considers performance acceptable. Automated regression and CI results are recorded by revision in [PR #15](https://github.com/vm75/media-hub/pull/15). Physical TV and authorized provider checks remain open as follow-up qualification items.

## Implemented on the hardening branch

- [Android TV libVLC retry on the existing Live TV lease](../ANDROID-TV.md#live-tv-compatibility-playback). A synthetic interlaced HLS stream advanced through the fallback in the Android emulator.
- [Browser-local compatibility retry for Live TV](BROWSER.md#browser-compatibility-fallback). Chromium played short samples of both reported channels. Sustained playback and device checks remain open.
- [Android Home exit confirmation and Recently played sorting](../ANDROID-TV.md) for Live TV, TV Shows and YouTube. [Physical TV checks](ANDROID-TV.md) remain open.

- SQLite schema v20 persists catch-up schedules by active provider identity, channel and date. Authenticate and check channel visibility before serving data.
- Fresh guides bypass the portal; stale guides are served immediately and refreshed only if the portal is idle, with the cache preserved on failure. Cold misses recheck after acquiring the lock. Explicit refresh targets only the displayed channel/date.
- Recent guides (today and yesterday) have a five-minute freshness window; older guides 24 hours. Entries older than 30 days are pruned on write. Bulk scheduled availability scanning is opt-in via MEDIA_HUB_CATCHUP_REFRESH_TIME. The separate availability API remains available.
- Cache-first metadata reads; already-known empty series are not fetched again. Bounded client caching for catch-up and YouTube queue; title-specific invalidation for details mutations. Guide retries replace the selected cache entry on success. Changing channel or day cancels an outstanding manual catch-up refresh. Playback links and leases remain uncached.
- Background catalog and archive jobs yield between units of work; favorites reconciliation starts only when idle, yields between pages and changes, verifies the resulting set and retries with bounded exponential backoff. This does not preempt an already-running provider command.
- Stable focus identifiers and focusable pending detail actions; Watch Next toggle with explicit add/hide semantics. Episode ordering is a device-local profile preference and moves to the first displayed row after a sort. Large seasons render a bounded window with directional navigation. Artwork placeholders preserve the artwork container.

## Remaining work / qualification gates

1. Capture baseline with performance tracing; separately measure lock waits, provider, SQLite and serialization times, request volume and cache hit ratio.
2. Verify page handoff and playback cleanup against the authorized provider, including single-stream accounts, expired credentials and cancellation.
3. Confirm the [endpoint audit](#scheduling-and-endpoint-review) with live traces, including explicit refresh, profile switches, YouTube feed reuse after restart and no prefetch of other catch-up channels.
4. Audit every screen against UI_NAVIGATION.md. Cover keyboard, D-pad, pointer, errors, modal transitions and Back. Verify focus never disappears on mutation, with optimistic updates and rollback where appropriate.
5. Verify 10,000-episode seasons, long labels, window boundaries, rapid key repeat, back restoration, season changes, ordering and artwork fallback on both clients.
6. Follow up on the [channel 198 and 265 playback findings](BROWSER.md#live-channel-compatibility-investigation-december-14-2026). Verify authorized playback and provider concurrency, Chrome/Firefox/Android TV playback, offline recovery and mixed workload stress. No extra provider connections as a contention workaround.

## Proposed targets (measure before declaring complete)

- Cached API p95 <100 ms; warm screen p95 <200 ms; directional response <50 ms on target hardware.
- Zero unexpected focus loss and zero playback lock timeouts caused by background work in the mixed workload.
- No new provider calls for fresh cached guides, revisiting warm titles or ordinary toolbar state updates.
- Run make regression, CI, and real Android TV and provider tests before merging/releasing. Do not claim production targets from static inspection alone.

## Slow and failed operations

- Distinguish Media Hub connection failure from provider busy, timeout, unreachable, authorization, HTTP and invalid-response failures. Never expose raw upstream bodies, URLs or credentials.
- Show a nonmodal slow-operation message after three seconds. Keep navigation, local actions and previously loaded content available; never display an empty-state message in place of an error.
- Separate Android transport lanes for playback, local mutations, cached reads, catch-up, other metadata and upstream refreshes. Keep lease transitions serialized. Report definitive playback errors immediately; only recover ambiguous transport failures with the same idempotency key.
- Qualification: inject stalled provider commands and failures while browsing cached screens, switching selections, changing watch state and navigating Back on both clients. Verify late responses cannot replace a newer selection. A stalled in-flight provider request can occupy the worker until its deadline.

## Scheduling and endpoint review

The server admits at most 32 queued operations per portal, with a ten-second admission deadline. Read admission stops at depth 22 and periodic work at 24. Playback starts take precedence, with the oldest waiting request served every eighth handoff. Cleanup sends Finish directly to the provider worker. The queue cannot interrupt a running HTTP call. Authentication, interactive metadata and scheduled page commands have an eight-second worker deadline. Catalog, favorites, series synchronization and selected catch-up guides yield between pages. Cold episode playback reads only the season list and selected season, yielding between metadata pages before taking playback priority to resolve the stream. Concurrent cold selections share these metadata reads. Leaving playback cancels pending metadata pages. Final catalog and episode snapshots are committed after complete pagination. Concurrent details, guide and series lookups share work within the active provider identity.

| API paths under /api/v1 | Data and freshness boundary |
| --- | --- |
| health, capabilities, login, password, parental, parental/unlock, profiles and profile edits | Local configuration, authenticated session or profile records. Never reuse unlock or login responses. |
| portals, portal details and connection | Local configuration and connection status. Explicit connect and disconnect use the account worker. |
| categories, catalog, catalog/counts, live/adjacent, search | Local library under visibility rules. Refresh targets categories or one category's items. Catalog sync skips fresh categories. |
| watch, watch-next, history, favorites | Local profile state. Reconcile the favorite union separately. Portal-favorites GET reads the local snapshot. POST refreshes it or schedules reconciliation after a local toggle. |
| details, series, epg | Persistent metadata, episode hierarchy and guide caches. Recheck cold misses after admission. Series POST and forced EPG refresh request fresh data. |
| catchup, catchup/channels, catchup/refresh | Guide key includes identity, channel and date. Playback and download queuing reuse a fresh snapshot to validate the selected programme. Cold or stale snapshots refresh in pages before playback resolves the link. Availability maintenance is separate from viewing a guide. |
| youtube/status, youtube/connect, youtube/subscriptions, youtube/videos, youtube/library, youtube/queue, youtube/watch-next, youtube/watched, youtube/favorite | Separate grants and caches per profile. OAuth and missing metadata require Google access. [Encrypted feed persistence](../DATABASE.md#youtube-subscription-feed-cache) avoids refreshing a fresh snapshot after restart. |
| artwork, browser/artwork | Authenticated image retrieval. Preserve the layout on failure. |
| transfers, transfer actions, saved/stream | Local job list and saved files. Series download enqueue uses the complete local hierarchy to validate selections and preserve episode numbers. Cold requests share the paged series refresh. Saved playback needs a local ticket only. |
| playback, browser/playback, playback by ID, browser/stream | Session-specific leases and relay tickets. Never persist a playback link in the response cache. Browser and TV stop a continuously opening or buffering session after 30 seconds. Explicit player errors also dispose of the player before releasing its lease. Retry starts a new generation. |
| events, browser/events | Scope watch and favorite invalidations by [profile and title](../ARCHITECTURE.md). Reconcile on reconnect. |

## Qualification procedure

Use a provisioned test account, a reachable test server and a paired TV. Replace the example ADB address with the connected device serial. Keep logs private.

```sh
make regression
cargo test --locked --workspace
MEDIA_HUB_TRACE=1 MEDIA_HUB_CONFIG="$HOME/.config/media-hub/server.json" make run-server 2> /tmp/media-hub-a57.trace
```

In another terminal run

```sh
make apk-dev
adb devices -l
export DEVICE_ID=TV_IP:DEBUG_PORT
make apk-install
adb -s "$DEVICE_ID" shell am start -n top.aalay.mediahub/.TvActivity
```

- Repeat the [navigation checklist](../UI_NAVIGATION.md#acceptance-checklist) on Chrome, Firefox and the TV. Include mouse, Tab, arrow repeat, D-pad and Back. Record focus before and after each mutation, failure, modal and refresh.
- Warm the catalog and one guide. Simulate a silent upstream using a test fixture while leaving the Hub reachable. Search, change favorites and watch state, play a completed download and leave a pending screen. Restore connectivity and check the current selection, retries and reconciliation.
- Open a 10,000-episode season. Sort both directions, cross window boundaries, change seasons and return from playback. Check long labels and missing artwork.
- Run a catalog sync while switching channels and episodes, then exit during startup. Confirm cleanup and concurrent-stream limits with the provider. Compare the same authorized stream in each client sequentially. Record container, codecs, browser version, Media3 result and sanitized errors. Check the 30-second stall and retry path.
- Compare cold and warm trace samples separately. Record sample counts, p95 API and screen timings, key-to-focus latency, cache hits and misses, lock timeouts and focus failures. Keep device measurements separate from fixture timings. No production latency or focus target is signed off yet.

### Client diagnostics and request lifetime

Set `sessionStorage.setItem('media-hub-trace', '1')` in the web console and reload. Debug messages report cache hits and misses, arrow event to animation frame time, missing focus and read-to-frame time. React Profiler render durations require a profiling or development build. The read timer includes deliberate debounce and transport latency. A frame callback alone cannot establish physical TV display latency. Remove the setting with `sessionStorage.removeItem('media-hub-trace')` and reload.

When the last screen using a pending details, EPG, series or selected guide read leaves, the client cancels the transport. For foreground series and catch-up reads, the active command keeps ownership of its session through the reply. Disconnecting cancels admission for subsequent pages. The Android bridge removes queued reads by request ID and cancels active OkHttp calls. Mutations and playback lease transitions stay independent. Detail watched and Watch Next actions and IPTV favorites show pending changes immediately and revert on failure. The YouTube Refresh button requests fresh subscription and visible video data. Flag mutations continue to reuse cached metadata.


### Synthetic mixed workload

```sh
MEDIA_HUB_TRACE=1 cargo test --locked -p media-hub-server refresh_uses_existing_provider_worker_and_keeps_committed_snapshot -- --nocapture > /tmp/media-hub-mixed.log 2>&1
cargo test --locked -p media-hub-server silent_portal_times_out_without_blocking_local_state
cargo test --locked -p media-hub-providers favorite_sync_yields_between_pages_writes_and_verification
```

The mixed phase uses one loopback provider with single-stream restrictions. Six movie starts and stops run alongside twelve background category reads and fifty each of cached catalog and search reads. In the local debug fixture, nearest-rank p95 over the last fifty successful GETs per route was 4 ms for catalog and 3 ms for search. The slowest of the six starts was 20 ms. All leases were closed and the subsequent descriptor requests returned 404. These are in-process Axum measurements for a small synthetic catalog. They do not establish network, production, display or TV latency. The silent fixture separately accepts a connection and sends no response headers. During that stall, both playback entry points issue and revoke a saved-media lease and serve a byte range. Cached series downloads queue with duplicate suppression while catalog reads and watch and favorite changes proceed.

### Warm browser navigation sample

With the A4 production fixture at 1440 × 810, warm Movies and TV Shows once, then alternate sidebar clicks 25 times per screen. Measure from the capturing click listener to the first animation frame with a visible matching title button. Use nearest-rank p95 and count category and catalog requests after warm-up.

| Headless client | Movies before / after | TV Shows before / after |
| --- | --- | --- |
| Chrome for Testing 151 | 213 / 11.4 ms | 213.8 / 11.4 ms |
| Playwright Firefox 153 | 218 / 17 ms | 228 / 18 ms |

Both runs made zero category or catalog requests after warm-up. The earlier build (`ebcf6da`) delayed even cached pages by 200 ms. The change skips that delay on cache hits. This small fixture measures title availability, excluding artwork completion, physical display latency and other screens.
