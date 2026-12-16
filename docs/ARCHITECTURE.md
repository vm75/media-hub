# Architecture

Media Hub is a deployed Stalker IPTV and YouTube media application. The initial feature implementation is complete; the server and signed Android TV releases are in production use. The project is now maintained through incremental changes. Deployment and publication do not imply every hardware, security or recovery scenario has been qualified; see [known issues](KNOWN-ISSUES.md).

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
| `apps/desktop`, `src/media_hub_tui` | GTK/GStreamer and Python/Textual reference clients, not production clients. |

Preserve shared backend and protocol behavior; avoid a second production UI. Keep the reference clients isolated from the production database. See [protocol](PROTOCOL.md), [database](DATABASE.md) and [engineering guide](../AGENTS.md).

## Server, identity and storage

- The Axum server exposes versioned REST under `/api/v1` and authenticated WebSocket events. Each configured portal/account has a worker; requests, provider identities, caches and playback leases are scoped to their account and authorized profile. Provider IDs are not globally unique.
- Provisioned grants and password-authenticated revocable sessions authorize requests. An explicit profile selection is checked against grant membership. Portal and Google credentials stay server-side; Android credentials are encrypted through Keystore. Browser uses same-origin requests; the native bridge restricts origin and navigation. HTTPS and explicit cleartext-provider policy protect remote use.
- SQLite is the durable query source; transactional migrations preserve profile and watch rows. Independent WAL readers serve cached data while a writer commits changes. Events are published after commits with topic, profile and title/category scope. Reconnect triggers resynchronization, not a global reload on every progress event.
- A global parental PIN controls adult live-channel visibility and playback through session-scoped, profile-scoped unlocks. Password and PIN reset require provisioned-token authorization. Profile exclusions filter views without deleting cached content.
- Redact secrets and media URLs; validate provider redirects, origins and media access. Use validated FFmpeg arguments, not shell commands. Do not expose arbitrary filesystem paths or execute provider-supplied commands.

## Catalog, search and refresh

The server uses independent WAL readers for browsing, history and counts. Compact authorized catalog indexes carry a snapshot revision; visible cards are fetched in bounded ID batches. The shared UI keeps memory-scoped indexes and virtualizes rich rows. Cold scans publish verified pages; warm scans stage and reconcile atomically. Provider namespaces and activation generations isolate catalog IDs from different portal identities while logical profile/login IDs stay stable.

On capable servers, `GET /api/v1/catalog?window=true`, `search?window=true`, `favorites?window=true` and `catchup/channels?window=true` expose revision-checked random-access windows. FTS search uses authorized row projections; catch-up derives its public revision from eligible channels. Only requested windows are hydrated. Coverage and refresh state are separate; older clients retain compatible response formats. Compact indexes are capped at 10,000 titles and 2 MiB; hydration accepts up to 200 IDs. The viewport retains at most 120 mounted cards/rows.

Series browsing reads cached seasons and episodes immediately, then uses scoped, deduplicated refresh jobs. Episode fetch priority follows the selected order and current profile's Watch Next needs. Newest seasons and episodes are the default. Partial coverage is explicit; cached episodes remain usable during refresh. See [episode refresh recovery](EPISODE-REFRESH-RECOVERY.md).

The portal worker admits bounded queued requests, prioritizes playback and foreground work, and yields between pages for background refresh. Cache-first metadata and guides avoid unnecessary portal calls. Catch-up refreshes the selected channel/date, not every channel. Stale cache survives failure; local reads and mutations remain available during upstream stalls. Per-portal stream limits are configurable. See [performance design](verification/CATALOG-PROPOSAL.md) and [verification](verification/CATALOG-PERFORMANCE.md) for detailed contracts and remaining measurement limits.

## Personalization and watch state

- Profiles own history, resume, exclusions, preferences, watched status, favorites and Watch Next. The portal favorite set is reconciled from the authorized profile union with retries; local changes do not wait for upstream reconciliation.
- Progress is recorded from actual playback with checkpoints and final flushes, not buffering. Live tuning history is separate; removing a channel from recent history does not permanently exclude it.
- Watch Next can be explicitly removed/restored; marking an episode or latest episode watched is a separate operation. Known unwatched episodes remain eligible even if the full hierarchy is not cached. Refresh discovers new episodes.
- YouTube authorization, encrypted subscription feed caches and watched/favorite state are profile-specific. External player handoff is used on both clients; SmartTube or the official app on TV and a browser tab on web. External players own playback, ads, and SponsorBlock if supported; no embedded YouTube media extraction or unsupported progress inference.

## Shared UI and playback

The shared React components implement Home shelves, Live TV/EPG, catch-up, Movies, TV Shows, search, favorites, history, downloads, YouTube and Settings. Platform-specific functions use typed adapters. Stable focus identities, deterministic directional navigation, virtualized lists, scroll restoration, modal dismissal and browser Back/Forward keep input local. Mutations preserve focus; errors and slow operations keep available content visible. See [navigation rules](UI_NAVIGATION.md).

Server-resolved playback leases bind the media and provider session to the authorized client/profile. Short-lived descriptors contain only required media access information, not portal credentials. The player checkpoints observed progress, rejects stale generation events and stops/releases on teardown, cancellation, idle timeout or server shutdown. The server can relay authorized media/artwork as needed.

Android uses bundled WebView UI, Kotlin HTTPS/WebSocket transport, Media3 native video surfaces and a libVLC Live TV compatibility fallback. Browser uses same-origin Fetch/WebSocket and HTML video/HLS; a browser-local conversion worker can retry incompatible Live TV on the same lease. The server is not a general-purpose transcoder. See [Android TV](ANDROID-TV.md) and [browser integration evidence](verification/BROWSER.md).

## Downloads and recordings

Persistent transfer jobs support movie, episode, season, series and catch-up downloads and immediate Live TV recordings. FFmpeg handles acquisition; jobs expose progress, cancellation, retries and recording stop. Completed media is served with scoped tickets and HTTP Range support, with confirmed deletion and persistent mounted storage. Existing saved-media playback is independent of optional external folder indexing.

## Authenticated remote control

Local assistants use an authenticated MCP Streamable HTTP endpoint with scoped bearer credentials. The server registers opted-in Android TV devices, resolves cached media titles using exact/fuzzy/phonetic matching, and routes commands through authenticated outbound WebSocket connections to a lightweight Kotlin foreground service. The service uses private IPC to deliver approved commands to the existing player. Stable IDs, expiring commands, acknowledgements/results, deduplication, profile authorization and playback lease enforcement constrain execution. Device status reports actual playback progression rather than treating an ACK as successful playback. Remote control is not a browser feature. See [MCP usage](MCP-USAGE.md) and [remote control design](verification/REMOTE-CONTROL-DESIGN.md).

## Deployment and verification

The production server builds natively with Cargo or runs in one Docker/Podman Compose deployment using persistent data and media volumes and shared environment configuration. GitHub CI validates relevant PR changes; version increases on main trigger tagging and publication to Docker Hub/GHCR and signed Android APK releases. See [deployment](DEPLOYMENT.md), [release](RELEASE.md) and [CI](CI.md).

The initial architecture and feature implementation are owner-accepted as complete. Published releases and deployed clients establish delivery; ongoing qualification covers real authorized media, device lifecycle, long-running memory/latency, recovery, security, migration, backups and provider concurrency. Retain historical [verification evidence](verification/README.md); do not mark untested scenarios as passed.
