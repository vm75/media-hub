# Architecture

Media Hub is a deployed Stalker IPTV and YouTube media application. The initial feature implementation is complete; the server and signed Android TV releases are in production use. The project is now maintained through incremental changes. Deployment and publication do not imply every hardware, security or recovery scenario has been qualified; see [qualification](DEVELOPMENT.md#physical-and-performance-qualification) and [known issues](KNOWN-ISSUES.md).

## System overview

One Rust server owns persistent data, portal sessions, authorization and background work. Android TV and browsers share a React/TypeScript interface and typed API; device-specific adapters handle input, credentials and playback. The browser is the desktop client.

```mermaid
flowchart TD
    TV["Android TV: React / Kotlin / Media3"]
    WEB["Browser: React / HTML video"]
    AGENT["Local assistant"]
    API["Rust: Axum / Tokio / REST v1 / WebSocket"]
    CORE["Application services"]
    DB["SQLite / WAL / artwork cache"]
    ST["Stalker provider worker"]
    MEDIA["Downloads and recordings / FFmpeg"]
    YT["Google YouTube metadata"]
    TV <-->|"Authenticated API and events"| API
    WEB <-->|"Authenticated API and events"| API
    AGENT -->|"Authenticated MCP"| API
    API -->|"Approved remote command"| TV
    API --> CORE
    CORE --> DB
    CORE --> ST
    CORE --> MEDIA
    CORE --> YT
    ST --> PORTAL["Authorized IPTV portal"]
    TV -.->|"External playback"| YTPLAYER["SmartTube or YouTube"]
    WEB -.->|"External playback"| YTPLAYER
```

## Repository and responsibilities

| Path | Responsibility |
| --- | --- |
| `crates/media-hub-providers` | Stalker request profiles and portal protocol. |
| `crates/media-hub-library` | SQLite migrations, queries, metadata, watch and transfer state. |
| `crates/media-hub-core` | Shared application services, typed commands/events, playback and worker orchestration. |
| `crates/media-hub-server` | API, auth, portal sessions, jobs, browser hosting, media relay and remote control. |
| `apps/web-ui` | Shared production UI, adapters, fixtures and regression tests. |
| `apps/android-tv` | Kotlin host, WebView, Media3/libVLC, secure credentials and remote service. |
| `mockup` | Visual and workflow baseline. |
| `src/media_hub_tui` | Python/Textual reference client, not a production client. |

Preserve shared backend and protocol behavior; avoid a second production UI. Keep the reference client isolated from the production database. See the protocol and storage sections below and the [engineering guide](../AGENTS.md).

## Server, identity and storage

- The Axum server exposes versioned REST under `/api/v1` and authenticated WebSocket events. Each configured portal/account has a worker; requests, provider identities, caches and playback leases are scoped to their account and authorized profile. Provider IDs are not globally unique.
- Provisioned grants and password-authenticated revocable sessions authorize requests. An explicit profile selection is checked against grant membership. Portal and Google credentials stay server-side; Android credentials are encrypted through Keystore. Browser uses same-origin requests; the native bridge restricts origin and navigation. HTTPS and explicit cleartext-provider policy protect remote use.
- SQLite is the durable query source; transactional migrations preserve profile and watch rows. Independent WAL readers serve cached data while a writer commits changes. Events are published after commits with topic, profile and title/category scope. Reconnect triggers resynchronization, not a global reload on every progress event.
- A global parental PIN controls adult live-channel visibility and playback through session-scoped, profile-scoped unlocks. Password and PIN reset require provisioned-token authorization. Profile exclusions filter views without deleting cached content.
- Redact secrets and media URLs; validate provider redirects, origins and media access. Use validated FFmpeg arguments, not shell commands. Do not expose arbitrary filesystem paths or execute provider-supplied commands.

## Catalog, search and refresh

The server uses independent WAL readers for browsing, history and counts. Compact authorized catalog indexes carry a snapshot revision; visible cards are fetched in bounded ID batches. The shared UI keeps memory-scoped indexes and virtualizes rich rows. Cold scans publish verified pages; warm scans stage and reconcile atomically. Provider namespaces and activation generations isolate catalog IDs from different portal identities while logical profile/login IDs stay stable.

On capable servers, `GET /api/v1/catalog?window=true`, `search?window=true`, `favorites?window=true` and `catchup/channels?window=true` expose revision-checked random-access windows. FTS search uses authorized row projections. Catch-up uses one cached, eligible live-channel projection for both full and windowed reads. Servers advertising `catchup_tools` support a literal, case-insensitive channel-title substring (`q`, up to 512 UTF-8 bytes before trimming), Live TV sort choices (`sort`, default ascending channel number) and favourites pinning (`pin_favorites`, default true). Pinning groups channels before recent-play and fallback sorting. The window revision binds scope, normalized options and the ordered eligible rows. An anchor resolves to its absolute rank and containing page. Only requested windows are hydrated. Coverage and refresh state are separate; older clients retain compatible response formats. Compact indexes are capped at 10,000 titles and 2 MiB; hydration accepts up to 200 IDs. The viewport retains at most 120 mounted cards/rows.

Series browsing reads cached seasons and episodes immediately, then uses scoped, deduplicated refresh jobs. Episode fetch priority follows the selected order and current profile's Watch Next needs. Newest seasons and episodes are the default. Partial coverage is explicit; cached episodes remain usable during refresh. See [episode refresh recovery](USER_GUIDE.md#episode-refresh-recovery).

The portal worker admits bounded queued requests, prioritizes playback and foreground work, and yields between pages for background refresh. Cache-first metadata and guides avoid unnecessary portal calls. Catch-up toolbar refresh forces the guide for the selected channel and date. Stale cache survives failure; local reads and mutations remain available during upstream stalls. Per-portal stream limits are configurable. Do not enable parallel provider requests or native portal search without provider-specific evidence and explicit approval.


### Scoped episode refresh and ordering

- Selected-season refresh uses a one-hour freshness TTL; **Refresh season** bypasses it for the selected season alone. Episode scans tolerate a short count only when all pages arrive and every row has a unique identity with strictly increasing episode numbers spanning 1 through the advertised total. Persist accepted pages progressively; failed pages retain previously known episodes. Only fully validated scopes advance full freshness. Keep old omissions until complete hierarchy reconciliation. Cache-only browse responses do not wait for the portal.
- Newest-first is the default for seasons and episodes; preserve explicit oldest-first preferences and the selected season. Discover page bounds from page 1, then traverse tail-to-head for newest-first and forward for oldest-first. Commit canonical order independent of fetch order. Never invent provider sort parameters; qualify actual provider ordering.
- Refresh jobs deduplicate by provider and scope, survive HTTP admission, and allow browsing handles to be withdrawn. Already-running commands finish before releasing the provider guard. Playback outranks interactive series/details work, then active-profile Watch Next, then catalog scans and maintenance.
- Active-profile Watch Next refresh runs on startup, profile change, foreground return and every 30 minutes while visible (a target, not guarantee). Include tracked caught-up shows, exclude unauthorized or hidden shows, refresh the season directory and newest season, and coalesce notifications. A tail probe uses a stable first-page anchor and matches cached identities, titles, numbers and ranks; it merges observations without certifying full coverage or deleting history. Reconcile fully every 24 hours; older seasons refresh when opened or explicitly requested. Schema 28 stores completed scope timestamps; schema 29 adds separate probe timestamps.
- Catalog freshness for movie/series category discovery is distinct from scoped episode freshness; do not shorten the seven-day category TTL or enable parallel provider requests without measured benefit. Catch-up guide freshness is five minutes for today/yesterday, 24 hours for older guides; prune after 30 days. Background archive availability scans are opt-in and limited to channels in a real category visible to at least one profile.

## Personalization and watch state

- Profiles own history, resume, exclusions, preferences, watched status, favourites and Watch Next. The portal favourite set is reconciled from the authorized profile union with retries; local changes do not wait for upstream reconciliation.
- Progress is recorded from actual playback with checkpoints and final flushes, not buffering. Live tuning history is separate; removing a channel from recent history does not permanently exclude it.
- Watch Next can be explicitly removed/restored; marking an episode or latest episode watched is a separate operation. Known unwatched episodes remain eligible even if the full hierarchy is not cached. Refresh discovers new episodes.
- YouTube `watch-next` action `startfrom` uses cached channel and video identity to save a per-profile publication cutoff, with video ID breaking ties. The server updates cached uploads and tracking together and applies the rule once to later pages. Subsequent manual edits take priority. Watch Next uses the selected upload until it or a newer upload is watched. Launch recency stays independent.
- YouTube playlists use the existing read-only grant and profile-specific request cache. The server pages through `playlists.list(mine=true)` and adds the authenticated Liked videos playlist (`LL`) on the first page. It reads `playlistItems` on demand. Entry IDs preserve repeated videos and positions preserve source order. Watched state remains keyed by video ID. Playlist favourites use a separate profile preference (`youtube_playlist_favorites`). Channel tracking and publication cutoffs apply only to channel feeds.
- Manual playlist links store only validated public or unlisted playlist IDs in the profile preference `youtube_playlist_links`. The server extracts the ID from an input URL and queries YouTube directly. It batches linked metadata on the first page and keeps unavailable links visible by ID for removal. Unlinking removes the ID and its playlist favourite together.
- YouTube authorization, encrypted subscription feed caches and watched/favourite state are profile-specific. External player handoff is used on both clients; SmartTube or the official app on TV and a browser tab on web. External players own playback, ads, and SponsorBlock if supported; no embedded YouTube media extraction or unsupported progress inference.


### Product behavior and watch semantics

- Everything is a query over included category membership; deduplicate titles and preserve an item if any of its categories remains visible. Exclusions filter browsing, counts, search, favourites, history and derived views but never erase data. Separate local quick filter from global search. Preserve coverage indicators, numeric channel numbers, loaded season/episode counts, placeholders, asynchronous artwork caching and unambiguous iptv-org fallback.
- Live TV, TV Shows and YouTube default to Recently played, with remembered fallback ordering for unplayed items. Movies retain their own order. A–Z/Z–A, provider channel number (Live TV) and last observed update (movies/series) are supported; missing channel numbers sort last. Favourites supports A–Z/Z–A and last update (newest/oldest first) from its top toolbar. Pin favourites is optional, with stable ID tie-breaks. Last update differs from provider added time and first-seen time; unchanged refreshes do not change it.
- Favourites and Watch History merge IPTV and YouTube entries into a single ordered list on the `All` tab (by the active Favourites sort or watch recency), while keeping dedicated `YouTube` tabs separate. Favourites are profile-owned; production collections were retired and migrated into favourites. New profiles start empty. Reconcile portal live/VOD favourites to the union of authorized profile favourites; YouTube favourites remain private. The Python reference client keeps its own state.
- History keeps a durable indexed per-profile/title/channel recency summary (schema 31), backfilled from existing playback sessions. The server prunes closed raw sessions older than 30 days at startup and daily, preserving watched flags, resume eligibility, Watch Next and recency. History pages are bounded to 50 rows; older clients retain their original response shape. Adult live history is excluded from both raw sessions and summaries.
- Record actual playing time, not buffering. Save checkpoints every 10 seconds and at teardown; a 30-second threshold governs recent/Continue Watching, and the library completion threshold is 90%. Dismissing Continue Watching preserves progress/history, and a qualifying replay restores it. A completed title replays from the beginning. Live history clearing closes/reset old session counters so late checkpoints cannot resurrect them; new sessions are unaffected. Adult live channels never store viewing history, even when unlocked. Allocate playback lease IDs from a persistent numeric high-water mark independently of history rows; no channel ID, title, profile or timestamps are written to history for protected live playback. Use conservative classification (flags, category membership, incomplete protected category coverage) at creation and checkpoint. Schema 30 purges positively classified adult live history for all profiles, preserving the high-water mark; live catalog classification updates purge newly identified adult entries. Filter protected items before limiting the Home shelf as defense in depth. Playback and favourites are otherwise unchanged.
- On movie or episode end, the shared UI replaces the player with Home and waits for the final checkpoint before reading resume and next items. A keyboard or pointer action cancels pending focus. Focused Home cards always show their outline, including after pointer-initiated playback. The next history view accepts `after_series` (catalog ID) or `after_download` (transfer ID) to prioritize a visible series for that visit. The YouTube queue accepts `after_channel` to include a subscription for that request. Neither changes tracking. The client keeps playlist order and the page cursor for consecutive returns from YouTube, using foreground return or tab closure as the navigation trigger. See [Home focus rules](USER_GUIDE.md#continue-watching-and-watch-next).
- Explicit Watch Next membership survives completion and new episodes; suppression persists until the show is explicitly restored. Next is the first unwatched episode after the furthest watched episode (or first if none), using known cached episodes without waiting for all seasons. Continue Watching temporarily takes precedence for that series. Mark current or latest known episode watched independently; marking unwatched recalculates the shelf. Bulk season/series toggles require complete coverage. **Watch from this episode** (`startfrom`) is always available on episode menus and applies without confirmation or playback. The server atomically marks earlier cached episodes watched, resets the selected and later episodes to unwatched, clears resume positions and enables Watch Next. For incomplete shows it saves the selected episode identity per profile and fetches missing seasons in the background. Cache writes fill missing progress without overwriting later edits, including after portal failures. Complete coverage retires the saved selection. Display ordering never changes canonical chronology.
- Movie actions: Play/Resume, Watched, Download, Favourite. Series Resume prefers last incomplete episode in canonical order, then next unwatched, then first episode when all watched. Series and season bulk downloads require confirmation; episode download is direct. Watch Next toggle, watched and favourite actions retain focus. Home episode information displays available episode number/title, date and synopsis on focus/hover. Live TV has preview/play, record, favourite and catch-up only where supported.
- Parental classification is automatic for live channels using provider flags and adult category names; no adult VOD classification or manual overrides. Global four-digit PIN, unlock credentials in memory scoped to client/profile, lock on restart/profile switch/logout/reset; no inactivity timeout. Enforce on every data and playback route, including derived counts and archive access. Close revoked playback leases; already-issued direct URLs cannot be independently revoked by the client.
- Password login is per provisioned client, not profile. PBKDF2-SHA256 (600,000 iterations), salted, bound to provisioned token/account/base profile; store no plaintext. Persistent session digests survive restart; reset revokes that client's sessions. Provisioned token is required for password/PIN reset, not a password-session token; enforce rate limits and cross-client binding. Browser password sessions use HttpOnly cookies; legacy tokens use tab session storage. Android uses Keystore. Password-only sign-in resolves an unambiguous matching configured client; no manual Client ID field.

## Shared UI and playback

The shared React components implement Home shelves, Live TV/EPG, catch-up, Movies, TV Shows, search, favourites, history, downloads, YouTube and Settings. Platform-specific functions use typed adapters. Stable focus identities, deterministic directional navigation, virtualized lists, scroll restoration, modal dismissal and browser Back/Forward keep input local. Mutations preserve focus; errors and slow operations keep available content visible. See the navigation rules below.

Server-resolved playback leases bind the media and provider session to the authorized client/profile. Short-lived descriptors contain only required media access information, not portal credentials. The player checkpoints observed progress, rejects stale generation events and stops/releases on teardown, cancellation, idle timeout or server shutdown. The server can relay authorized media/artwork as needed.

Android uses bundled WebView UI, Kotlin HTTPS/WebSocket transport, Media3 native video surfaces and a libVLC Live TV compatibility fallback. Browser uses same-origin Fetch/WebSocket and HTML video/HLS; the server relay stream-copy remuxes raw MPEG-TS streams to fragmented MP4 for browser playback (with PTS-based VOD duration and byte-range seeking), and a browser-local conversion worker can retry incompatible Live TV on the same lease. The server is not a general-purpose transcoder. See the [user guide](USER_GUIDE.md) for client setup.

## Downloads and recordings

Persistent transfer jobs support movie, episode, season, series and catch-up downloads and immediate Live TV recordings. FFmpeg handles acquisition; jobs expose progress, cancellation, retries and recording stop. Completed media is served with scoped tickets and HTTP Range support, with confirmed deletion and persistent mounted storage. Existing saved-media playback requires no external folder indexing.

## Authenticated remote control

Local assistants use an authenticated MCP Streamable HTTP endpoint with scoped bearer credentials. The server registers opted-in Android TV devices, resolves cached media titles using exact/fuzzy/phonetic matching, and routes commands through authenticated outbound WebSocket connections to a lightweight Kotlin foreground service. The service uses private IPC to deliver approved commands to the existing player. Stable IDs, expiring commands, acknowledgements/results, deduplication, profile authorization and playback lease enforcement constrain execution. Device status reports actual playback progression rather than treating an ACK as successful playback. Remote control is not a browser feature. See [remote control setup](USER_GUIDE.md#authenticated-mcp).


### Remote control security and lifecycle

- Distinct credential audiences: TV normal grant enrolls/starts playback; device credential authenticates its own WSS; agent bearer authorizes only permitted device/profile/tools. Secrets are generated randomly (256 bits), delivered once, stored as server digests and protected in Android Keystore. New devices grant no agent access. Provisioned grant/password session binding and revocation generations survive restart.
- Registration issues an opaque scope tied to active device, owner, profile and provider; reconnect or any scope change invalidates old selections, commands and state. Never fall back to a different saved connection or default profile. Remote search and playback always use locked parental visibility, even if local TV is unlocked. Recheck authorization and scope at admission, dispatch, execution and status lookup.
- WSS `/api/v1/remote/ws`, independently versioned JSON transport, validates message sizes, IDs and types. Registration, command, ACK, execute approval, playback state and result are separate. ACK cannot launch a player; require explicit execution approval before deadline. Duplicate requests/approvals are deduplicated; idempotent retry returns original selection, conflicting arguments fail. One current socket per device; ignore stale socket events. Bounded in-memory queues and command ledger do not survive restart; never replay pending work after reconnect. An uncertain execution result is unknown, not a proven failure; verify fresh state before further mutations.
- Native `:remote` process contains secure settings/socket/reconnect/private IPC only, not player/WebView. Main process validates exact request and scope through same-UID non-exported IPC and waits for authenticated UI readiness; no arbitrary Intent, URL, shell or JavaScript commands. Reuse local playback lease/checkpoint path. Success requires observed actual playing progression/state, not buffering or Activity start. Control is on Media Hub player, never external playback or system volume. Stop releases lease; resume does not start background audio. 
- Foreground service is opt-in with notification, optional background launch permission and optional boot restore. OS restrictions/force-stop may prevent launch; notification may open app but cannot replay expired work. Reconnect only while enabled. Logout, disable, revocation and scope changes clear or invalidate pending work; disconnected disable may require server-side revocation. Keep idle PSS target under 50 MiB.
- MCP is narrow stateless Streamable HTTP revision 2025-11-25, bearer authentication, JSON responses, no OAuth or SDK dependency in server. Reject browser-originated calls. Search is cache-only, bounded title candidate FTS/trigram ranking with exact/fuzzy/phonetic matching, scope and visibility before ranking, ambiguity handling, no raw provider URLs. No extra library/player or generic mutation API.

## Deployment and verification

The production server builds natively with Cargo or runs in one Docker/Podman Compose deployment using persistent data and media volumes and shared environment configuration. GitHub CI validates relevant PR changes; version increases on main trigger tagging and publication to Docker Hub/GHCR and signed Android APK releases. See [user guide](USER_GUIDE.md) and [development reference](DEVELOPMENT.md).

The initial architecture and feature implementation are owner-accepted as complete. Published releases and deployed clients establish delivery; ongoing qualification covers real authorized media, device lifecycle, long-running memory/latency, recovery, security, migration, backups and provider concurrency. See [qualification](DEVELOPMENT.md#physical-and-performance-qualification) and [known issues](KNOWN-ISSUES.md). Historical design and test evidence is available at the [pre-consolidation revision](https://github.com/vm75/media-hub/tree/bf8db24beba8207ef8f9b3d10d35f1c231100078/docs); do not mark untested scenarios as passed.

## Stalker protocol and compatibility

The Python clients in `src/media_hub_tui/lib/stalker.py` and `stbemu.py` are the reference for Generic MAG250 and STBEmu MAG520 behavior. The Rust implementation lives in `crates/media-hub-providers/src/stalker.rs` and exposes UI-independent portal operations.

- Generic authentication supports the legacy HTTP 404 handshake fallback and derives default serial and device IDs from the configured MAC. MAG520 discovers the same-origin shell and JavaScript assets, then authenticates with provisioned identifiers. A replacement profile token applies to subsequent requests. The provider retries transient reads and refreshes rejected authentication within a bounded request sequence.
- MAG520 loads the live channel snapshot during initialization and polls the watchdog while connected. A forced catalog refresh fetches a fresh snapshot. When the snapshot is unavailable, the provider uses the ordered-list endpoint.
- Catalog categories follow the Python naming rules. Ordered-list rows determine whether a title is a movie or a series. The provider checks advertised page coverage before publishing catalog, season, episode, or file results. It preserves provider order and deduplicates identifiers at the relevant scope.
- Live portal favourites send the complete updated channel ID list. Movie and series portal favourites send a per-title mutation. Both paths verify the resulting list before replacing the local portal favourites snapshot. A refresh fetches live favourite channel rows by ID and validates the filtered VOD list before caching favourite titles.
- Playback resolves file and episode IDs at play or capture time. The media client receives the signed URL and content user agent. API authorization headers and cookies stay with the portal. Cleanup uses the session that issued the playback link and preserves encoded query parameters in release requests.
- Metadata and short EPG use dedicated endpoints, with cached data available when a refresh fails. Short EPG responses can contain malformed slots. Keep usable programmes, reject a nonempty schedule with no valid entries and accept an explicitly empty schedule. Catalog metadata supplies title information on portals that decline the dedicated movie details endpoint. Account information is available to the shared provider.

[Run the protocol regression checks](DEVELOPMENT.md#regression-and-testing) for synthetic HTTP fixtures and the opt-in authorized portal test. The fixtures use synthetic data modeled on the Python tests and sanitized capture summaries. Keep raw captures and provisioned device data out of the fixtures.

The shared playback worker makes a resolved MAG520 live link available before recording the last channel with the portal.

The [server differential fixture](DEVELOPMENT.md#regression-and-testing) compares actual Python and Rust HTTP traces against the same synthetic portal. It supplements the reference protocol suite, not evidence of complete parity; the fixture checks query-key order and decoded values; exact HTTP byte encoding, remaining optional operations and live validation remain open.

Catalog scans remain serial and yield between pages. VOD/series checkpoints validate the previously accepted page and advertised coverage before resuming; identical overlaps are accepted, conflicting rows or missing reliable totals cannot authorize removal. Rate-limited API responses honor numeric and HTTP-date Retry-After (bounded to 24 hours) without sleeping while holding a provider request slot. Catalog retries and maintenance cool down separately from cached local reads.

No native portal search or parallel metadata mode is enabled. Serial scheduling retains independent cached-read access; a browse request can promote an already waiting catalog page. The local full-scope search and random-access catalog APIs do not issue provider calls.

## Local Library

Read-only, administrator-configured movie and TV show roots (`accounts[].local_libraries`) are isolated per logical account under the `catalog-v1/<hash>/local` namespace (schema version 32: `local_library_roots`, `local_library_files`), reusing existing `categories`, `media`, `membership`, `metadata`, `series_nodes`, `series_episodes`, `episode_identity` and `series_coverage` tables. Access is opt-in per client via `clients[].local_library` (`none` default, `read`, `manage`). All filesystem discovery, NFO/artwork reads and playback streams use directory-relative, no-follow opens (`openat` with `O_NOFOLLOW | O_CLOEXEC` on Linux) verifying file identity (`dev`, `ino`, `size`, `modified`) without exposing paths in APIs, logs or events. Local playback reuses `/api/v1/saved/stream/{client}/{ticket}` with HTTP Range support (`200`, `206`, `416`) while bypassing provider locks and stream slots.

## Storage invariants and schema

SQLite migrations are additive where possible and transactional. Keep database, configuration, encryption keys and managed media backed up together; never share a live database between the server and the Python reference client. The authoritative schema and migration sequence are in `crates/media-hub-library`; the following records durable behavior rather than an exhaustive duplicate table listing.

| Area | Important tables / invariants |
| --- | --- |
| Catalog and hierarchy | `media`, `categories`, `membership`, `sync_state`, `series_nodes`, `series_scopes`, `series_episodes`, `episode_identity`, `series_coverage`, `catalog_order`, `metadata`. Scoped provider IDs and JSON-array episode watch keys; incomplete/failed refresh never authorizes removal. |
| Profiles | `profiles`, `client_profiles`, `profile_preferences`, `exclusions`, `favorites`, `portal_favorites`, `server_favorites`. Profile IDs survive rename; deletion of inactive profile removes its own personalization only. Legacy collection data retained for migration/reference. |
| Playback | `watch`, `watch_sessions`, `watch_delivery`. Latest delivery receipt tracks Continue Watching eligibility independently of resume. Closed-lease checkpoint retry requires same client/profile/session/start idempotency key, non-regressing played counters; newer delivery or explicit watch mutation supersedes old receipt. Retry grants no stream access. No signed URLs persisted. |
| Guides/archive | `epg_programs`, `epg_refresh`, `archive_availability`, `archive_scan`. Per-account/channel snapshot replacement is atomic; failed refresh preserves cached result, including explicit empty snapshot. |
| Transfers | `transfers` stores relative filename, scoped media identity, status, bytes and errors, not stream URLs/headers. Saved episodes share streamed resume identity; recordings and catch-up use transfer IDs. Reserve filename, publish atomically, reconcile file/DB interruptions; restart interrupted VOD/catch-up, mark interrupted live recordings failed. |
| Auth | `client_sessions` stores SHA-256 session digests bound to password record. Reset password and delete its sessions atomically. Remote credential/device/agent grant storage holds digests and revocation generations, not plaintext or command payloads; last validated profile is discovery metadata, not access. |
| YouTube | Profile `youtube_played_at` controls recent order independent of manual watched changes. Encrypted `youtube.feed.v1` snapshot AES-256-GCM binds profile/cache version/refresh-token digest; TTL begins at 15 minutes and increases with subscription count. Clear on disconnect or authorization; mismatches/expiry are misses. |
| Catalog recovery | `catalog_scan`, `catalog_scan_rows` durable page checkpoints/staging; recheck prior boundary before resume, reconcile warm membership only after verified completion. Cold VOD partial publication permitted; no unsafe partial live publication. Prune staging without removing published snapshot. |
| Provider namespace | Account key hashes endpoint/MAC; later namespace includes established provider identity and generation. Stable logical login/profile/YouTube IDs map to isolated provider-specific cached state. Ambiguous legacy data retained under old account, never arbitrarily assigned. |
| Episode refresh | `series_scope_refresh` stores fully validated scope time and separate probe freshness. Missing timestamp is stale/unvalidated, not empty. |
 
Indexes cover title, provider video ID, last observed update, numeric channel number, episode history and bounded trigram remote title candidates. Provider last update uses `COALESCE(updated_at,added,first_seen)`; invalid channel numbers sort last. Stage at most 250,000 observations and 256 MiB per category. Independent reader projections are cached only for the observed SQLite data version (search up to four projections of 250,000 rowids). Keep memory bounded; do not equate a cache hit with fresh provider coverage.

## Navigation contract

The shared React UI separates directional selection from explicit activation. The same rules apply to Android TV remotes and browser arrow keys. Tab, programmatic focus restoration and mouse hover do not activate selectors.

| Screen | Select with directional focus | Explicit activation |
| --- | --- | --- |
| Sidebar | Home, Live TV, Catch-up, Movies, TV Shows, YouTube, Search, Favourites, Watch History, Downloads, Settings | Profile menu, profile and connection switching, mobile drawer |
| Home | None | Media cards, play/resume, context menus, favourites, watched, Watch Next |
| Live TV | All Channels, favourites and categories; delayed channel preview | Fullscreen, Catch-up shortcut, recording, favourites, parental rules, category editor |
| Catch-up | Toolbar refresh, sort, pin favourites and channel search | Date navigation, watch/download recording, favourites, Go live |
| Movies/TV Shows | Categories and seasons | Grid and list context menus expose title toolbar actions. On Android TV, Blue opens title information from the grid and details, including episode rows. Movie and show details initially focus Play or Resume. Up and Down scroll long title information dialogs. Details, episodes, play/resume, synopsis, downloads, favourites, watched, reverse order, Watch Next, [episode long-press actions](USER_GUIDE.md#continue-watching-and-watch-next) |
| YouTube | Subscriptions and Playlists tabs with all, favourites and individual selections | Open video, external playback, channel menu, account, refresh, watched and queue mutations. Green toggles watched, and Yellow toggles the focused subscription or playlist favourite. |
| Search/Favourites/History | Media type tabs; local text filtering as edited | Media rows, external YouTube search submission, pagination, mutations |
| Downloads | Status tabs and transfer rows | Down enters the list. Arrows move between enabled actions. See [Downloads navigation](#screen-specific-navigation). |
| Settings | Section tabs; fixture category-management tabs | Portal/profile changes, credential and PIN reset, parental unlock, category visibility, appearance, Google authorization |
| Common | Content tabs | Sort, list/grid, pin favourites, refresh, retry, checkbox/switch, dialog actions, submit, Back |
| Player | None | Play/pause, mute, skips, tracks, speed, fullscreen and settings; Previous/Next buttons or dedicated media keys change episodes/channels; Up/Down changes channels in fullscreen Live TV and navigates controls in other playback modes or while playback settings are open; Left/Right adjusts the focused seek bar |

Local selectors update synchronously. Matching cached catalog pages display immediately. New catalog, catch-up archive and YouTube feed requests wait 200 ms; stale responses are ignored using the existing load-generation guards. Entering a loading results pane flushes its pending read and restores the intended focus once results exist, unless another key or pointer action cancels that intent. Live channel preview waits 350 ms after directional focus and cancels pending changes on blur. Directional sidebar entry alone does not start playback.

Opt in using `selectOnFocus` on shared Button/Row or `data-navigation="select-on-focus"` on a navigation link. Supply selected state through aria-pressed/aria-current; do not add automatic selection to mutation or playback buttons. The directional engine activates only the explicitly marked target when reached by an arrow key. Ordinary Tab, mouse hover and restoration are not selection events. Existing click/Enter handlers remain the authoritative selection path.

Browser history pushes the first directional sidebar transition and replaces consecutive sibling transitions until focus leaves the sidebar; explicit routes retain history. Catch-up appears as a subordinate Live TV sidebar destination. Opening a live channel from another screen creates a fullscreen Live TV route. Back returns to the source screen. Expanding a preview within Live TV keeps the same route and playback lease, and the player’s Back control returns to the preview.

Selected automatic navigation controls use their existing filled selection state with subtle brightness on focus, without an extra rounded/rectangular focus outline. Live preview rows lose the outline only once selected. Unselected Tab targets, pending previews, explicit actions, and forced-colors accessibility mode keep a visible outline. The standalone mockup mirrors these policies and directional sidebar selection.
### Screen-specific navigation

- Reverse direction retraces the most recent crossing of regions, restoring originating control and scroll position; moving within a toolbar does not erase its origin. Held Up/Down stops at first/last row, including progressive loads; a released and repeated single tap crosses regions. Stable focus identifiers prevent loss on mutations and virtualization. Disabled controls are skipped.
- Settings menu Up/Down stay within sections, Left returns to sidebar, Right enters active panel; panel and modals follow visual row order, Left from leftmost panel control returns to the section. Deferred external folder settings cannot be opened, including from stale routes.
- Movie details initially focus Play/Resume; Up goes to Back, Down restores toolbar; Left returns to sidebar. Series initially focuses selected season; Right enters loaded episodes, Left returns to that season, then sidebar. Up traverses season/episode actions, refresh/show-more and title toolbar to Back; Down retraces. Reordering scrolls to the first displayed row, not the oldest episode.
- Catch-up opens on the Live TV shortcut channel, restored selection or first eligible result. Reordering and filtering re-anchor by channel ID. The selected date survives while the channel remains eligible. Right from the channel list enters loaded recordings. Up from recordings reaches the date row, and Up from dates reaches Back. A fresh Up from the first channel reaches Refresh. Left/Right traverse heading actions, Down retraces entry, and Back dismisses the active dialog or search before leaving the route.
- Downloads: Right from sidebar enters selected status tab; Left/Right within tabs, Down enters transfer actions; Up from first row returns to tab, Down at last stays. Left/Right within actions; Left from first returns to sidebar. Focus falls back to a surviving action or tab after mutation.
- Live TV/Movies/TV Shows browse header actions (Refresh, view, Sort, Pin favourites) remain grouped left of search on the right; browser and Android TV use icon buttons for Sort, Pin favourites, and collapsible Search. YouTube also uses an icon button for Unwatched only, and Favourites uses an icon button for Sort. Preserve fullscreen live channel Up/Down following the current category/Favourites order and live preview sound.
- Mobile browser (`<= 650px`): the sticky top bar renders the screen title between the Media Hub banner and menu toggle (`Live TV / Catch-up` falls back to `Catch-up` when narrow); the navigation drawer uses column-first ordering so `Catch-up` sits directly below `Live TV`; Detail views keep only a Back action and single heading; `Catch-up` slices dates to fit one row; `Downloads` condenses the top area to storage usage and tabs; and horizontal tab bars either fit one row or switch to a `<select>` dropdown. YouTube uses a fixed button in the mobile category row to open a library selection dialog.
