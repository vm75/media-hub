# Architecture
The Rust workspace contains provider adapters, application services, SQLite storage, and a GTK/GStreamer desktop reference. GTK uses the shared Rust services in a single process through typed commands and events. The Python terminal reference has its own Stalker transport.

The [implementation plan](ANDROID-TV-FIRST-IMPLEMENTATION.md) defines the server and client sequence. Android TV and browsers use the same React UI through typed platform and playback adapters. The browser is the desktop client; no separate production desktop UI is planned. A wrapper is conditional on unresolved browser playback limitations. See the [A0/A1 record](A0-A1-VERIFICATION.md#implementation) for the WebView, Media3 and data boundaries.

Provider adapters: Stalker generic and STBEmu MAG520 request profiles, eventually Xtream and M3U/XMLTV. Compose device identity and compatibility behavior instead of inheritance. Keep provider IDs scoped by account and kind; episodes may require parent IDs. Resolve playback on demand with required media headers, cookies and lifecycle context; never persist ephemeral URLs as identity.
Application services: catalog/sync, watch, profiles, collections/favorites, metadata, playback, downloads, subtitles. SQLite is the query source; refresh in bounded cancellable batches, preserve old data during partial failure, publish changes after committed transactions.
Playback events drive resume and completion, with periodic checkpoints and final flush. The library implements a 10-second checkpoint, 30-second history minimum, and 90% completion. These thresholds are currently fixed. User overrides and new episodes must be handled explicitly.
Security: store credentials in platform secret storage; redact device IDs, tokens, URLs and capture fixtures; do not execute portal-provided shell commands; enforce origin boundaries for API authentication.

## Shared core and storage
- `media-hub-core` owns the portal command/event worker, playback selection and URL resolution, and serialized database worker. GTK consumes those same interfaces. The worker currently targets Stalker; provider-neutral adapters are incremental future work.
- `media-hub-library` uses transactional SQLite user_version migrations (legacy unversioned schema to v1). Existing profile and watch rows remain intact.
- GTK/GStreamer renders video in the desktop prototype.

## Personalization and watch state
- SQLite schema v3 adds watch sessions, profile preferences, ordered collections and account-scoped portal favorites. Watch state is retained from legacy databases; earlier episode caches are backfilled into the hierarchy.
- Playback records actual playing intervals; checkpoints and final flushes serialize through the database worker. Short sessions can retain resume progress without appearing in Recent. Live sessions are separate from VOD history.
- Personalized queries and series completion are shared library services. Profile category exclusions are applied without deleting underlying state. A complete nonempty series is caught up only when all known episodes are watched. Full refresh invalidates coverage until traversal succeeds.
- The temporary GTK panels exercise these APIs; the shared provider worker handles portal favorites and series discovery. Profile switching reuses the portal account and catalog.

## Shared playback services and GTK reference

- `media-hub-core` defines playback controls, track selection, status and failures independently of GTK and GStreamer. The desktop implements the interface with GStreamer `playbin` and `gtk4paintablesink`.
- The portal worker resolves stream links and releases links dropped before the desktop accepts them. The player checkpoints progress on teardown and requests a fresh link once after a recoverable stream failure. Window close gives queued portal cleanup up to five seconds to finish.
- The shared library owns adjacent channel and episode lookup, profile playback preferences and the account-scoped short EPG cache.

## A2 server foundation

The `media-hub-server` crate composes the existing serialized Store and an independent portal worker for each configured account. An administrator provisions a client token bound to one account/profile; no globally selected portal or profile is shared between clients. REST handlers expose sanitized cached data and commit-scoped WebSocket invalidations. Profile events for movie and series mutations can include an optional `item` with `kind` and `id`. Clients fall back to topic-wide invalidation for older events and live channels, whose IDs may be hidden by parental controls. Playback is resolved by the originating provider worker; client-owned leases hold the original provider session, checkpoint the existing library watch state, and release on stop, idle timeout or graceful shutdown. See [A2 verification](A2-VERIFICATION.md) for the configuration, implemented routes and accepted configuration and recorded exceptions. The reference clients are unchanged.

## A3 Android TV integration

The Android host exposes a second origin-scoped message bridge for REST and WebSocket access. Client grants authorize one server account and its configured default profile plus additional profiles created under that connection. Each authenticated request and WebSocket may carry an explicit `X-Profile-ID`; the server checks membership and binds leases to the originating profile. Favorites are portal-account-wide on the server; watch and Home data remain profile-specific. Grants are encrypted at rest using Android Keystore, and never sent to media providers. HTTPS is mandatory for server requests. Media3 accepts server-resolved lease URLs and their user agent, with cleartext media requiring an explicit grant option. React consumes catalog and history snapshots, refreshes on invalidation and resync, and serializes playback lease transitions with periodic checkpoints and best-effort cleanup. The browser fixture entry remains available for regression tests; the production TV entry uses the server bridge. See [A3 verification](A3-VERIFICATION.md) for outstanding validation.

## A4 browser foundation (accepted)

The standalone Rust server can serve the production browser build. Both clients use the shared React screens, typed API and server-owned profile, catalog and lease state. The browser uses same-origin Fetch and an origin-checked WebSocket. Its HTML video adapter uses the same lease checkpoints as Android TV. A [browser worker](A4-VERIFICATION.md#browser-compatibility-fallback) can convert incompatible live HLS segments locally on the same lease after a codec failure. The server can relay configured provider artwork and media to the browser over the application’s HTTPS origin. Android TV uses the native REST/Events bridge and Media3, with a [libVLC fallback for Live TV](ANDROID-TV.md#live-tv-compatibility-playback). Browser credential storage, setup and platform limits are in [A4 verification](A4-VERIFICATION.md).

## A5.1 YouTube external playback (accepted)

The server manages Google TV-device authorization, caches YouTube subscription uploads, and stores profile-scoped watched flags and favorites. Both production clients open YouTube playback externally (SmartTube or official YouTube on Android TV, new tab in browsers) rather than embedding a player. See [A5.1 verification](A5.1-VERIFICATION.md).

See [known issues](KNOWN-ISSUES.md) for current gaps. Password login is planned in A5.2; current server authentication still uses provisioned grants. Local Library is the last planned feature.

## Catalog performance path

The server uses independent WAL readers for browsing, history and counts. Compact authorized catalog indexes carry a snapshot revision; visible cards are fetched in bounded ID batches. The shared UI keeps memory-scoped indexes and virtualizes rich rows. The server publishes kind/category-scoped events after durable commits. Cold scans publish verified pages; warm scans stage and reconcile atomically. Provider namespaces and activation generations isolate catalog IDs from different portal identities while logical profile/login IDs stay stable. See the [performance plan](PERFORMANCE-IMPROVEMENT-PLAN.md) and [verification status](PERFORMANCE-VERIFICATION.md); optional parallel/native-search paths remain gated.

On capable servers, `GET /api/v1/catalog?window=true`, `search?window=true`, `favorites?window=true`, and `catchup/channels?window=true` expose revision-checked result windows. Clients request logical offsets directly and never have to replay previous pages. Search uses the FTS index before joining media and caches ordered authorized rowids and their digest within a reader data version (four projections, at most 250,000 rowids each). Catch-up caches a compact profile-authorized channel projection against SQLite's reader data version, but derives its public revision from the ordered eligible channels instead of unrelated database writes. Both paths hydrate only the requested window. `GET /api/v1/catalog/status` separates durable coverage from refresh state; completed job counts are replaced with the requesting profile's visible catalog count; shared provider checkpoint counts are not exposed. Older clients retain existing response formats. The compact index is capped at 10,000 titles and 2 MiB; hydration accepts up to 200 distinct IDs. The virtual viewport retains at most 120 mounted cards/rows, with an overscan and focused item retained within that cap. Server and client memory caches are bounded; the observed physical-device memory budget remains unqualified.
