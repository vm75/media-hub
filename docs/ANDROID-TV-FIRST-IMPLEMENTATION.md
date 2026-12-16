# Android TV and browser implementation plan

**Status:** A0 through A4, A5.1, A5.2, A5.3 and A5.4 are accepted. A5.5 is next. See [roadmap](ROADMAP.md), [A0/A1](A0-A1-VERIFICATION.md), [A2](A2-VERIFICATION.md), [A3](A3-VERIFICATION.md), [A4](A4-VERIFICATION.md) and [known issues](KNOWN-ISSUES.md).

**Scope:** Rust server, one shared production React UI, Android TV and browser clients. Browser is the desktop client. A desktop wrapper may be considered as the final implementation step only if playback investigation demonstrates an unresolved browser limitation; it must reuse the same UI. Native desktop and Slint development are retired.

**Precedence:** This plan defines the target sequencing in the [roadmap](ROADMAP.md). The [architecture overview](ARCHITECTURE.md) describes the current reference clients and backend. Existing requirements and verified behaviors remain in force unless explicitly changed.

## 1. Objectives and constraints

- Reproduce the approved interactive [mockup](../mockup/README.md) accurately; prioritize appearance, remote navigation, animation, scrolling and playback interaction over framework purity.
- Deliver a usable Android TV client on the actual Chromecast with Google TV and qualify the browser against the same workflows.
- Use one server for catalog, profile data, provider sessions, local library and acquisition. Clients own presentation, device interaction and media decoding.
- Prefer rapid incremental delivery and reuse the working Rust backend rather than rewriting it.
- Preserve the Python Stalker/STBEmu implementation and its request-level behavior. Protocol regressions are release blockers.
- Keep the Python terminal and GTK reference clients buildable through their documented commands and preserve their entry points during migration.
- Preserve the four approved Settings sections: Portal Management, Profile Management, Local Library and YouTube. Do not introduce additional top-level settings or navigation screens without design approval.
- Use authorized portal credentials and authorized media access only.

## 2. Technology decisions

| Layer | Choice | Rationale / validation |
| --- | --- | --- |
| Shared UI | React, TypeScript, Vite, existing CSS and Lucide icons | Reuse actual mockup components, design tokens and tests. |
| Android TV shell | Kotlin, Android WebView, AndroidX | Small native host for remote input, video surfaces, device lifecycle and secure storage. |
| Android playback | AndroidX Media3 / ExoPlayer | Native decoding, HLS, supported progressive and TS inputs, track selection and native surface rendering. |
| Browser client | Shared React UI with a browser playback adapter | Qualify playback and interaction on the supported browsers. |
| Server | Rust, Tokio, Axum | Modular monolith, versioned HTTP JSON API and WebSocket notifications. |
| Storage | Existing SQLite library and filesystem cache | Reuse existing migrations, queries and download metadata. |
| Tests | Rust tests, Python reference tests, Playwright, Android instrumentation, browser integration tests | Protocol, state, visuals, navigation and real playback coverage. |

The React/WebView approach was accepted for A1–A4 progression. If native video composition or remote responsiveness cannot meet the gate, first isolate the problem in the host integration; evaluate Compose for TV as a fallback only with explicit approval because it requires reimplementing visual components. Do not develop two production UIs in parallel.

Verify which IPTV formats, codecs and stream delivery paths work in the supported browsers.

## 3. Target topology

```mermaid
flowchart TD
    TV["Android TV: React UI + Kotlin + Media3"]
    WEB["Browser: React UI + browser player"]
    API["Rust server: REST v1 + WebSocket"]
    CORE["Application services"]
    DB["SQLite + artwork/cache"]
    PR["Stalker provider adapters"]
    LIB["Local media + transfers"]
    YT["YouTube metadata + SponsorBlock"]
    TV <-->|"Authenticated API / events"| API
    WEB <-->|"Authenticated API / events"| API
    API --> CORE
    CORE --> DB
    CORE --> PR
    CORE --> LIB
    CORE --> YT
    PR --> PORTAL["Authorized IPTV portal"]
    LIB --> DISK["Server filesystem"]
    YT --> EXT["External services"]
    TV -.->|"Authorized stream or server media endpoint"| MEDIA["Media sources"]
    WEB -.->|"Authorized stream or server media endpoint"| MEDIA
```

Deploy one server initially, on a Linux host or other supported host with access to the media library. Android and browser clients connect over the LAN or a secured remote connection. The server does not decode video or transcode by default. Support direct media playback where provider policy, network reachability and session semantics allow; otherwise use a controlled server media endpoint. Do not assume streams resolved from the server work from a different client IP. Measure provider-specific behavior and avoid unapproved concurrent streams.

## 4. Repository structure and migration

```text
crates/
  media-hub-providers/      # existing provider protocol implementation
  media-hub-library/        # existing SQLite/storage
  media-hub-core/           # existing domain and application use cases
  media-hub-server/         # NEW: composition root, HTTP/WS, config
apps/
  web-ui/              # NEW: production React UI, derived from mockup
  android-tv/          # NEW: Kotlin host and Media3 integration
  desktop/             # existing GTK reference, retain
mockup/                # approved visual/interaction baseline, retain
src/media_hub_tui/     # Python terminal/protocol reference, retain
tests/                 # existing Python tests, retain
docs/                  # architecture, decisions, verification and plan
```

Retain the existing Rust backend and GTK workspace packages. Add iptv-server without imposing GTK, Android or other client libraries on its build. Build it with a package-specific command. Do not change legacy application entry points or overwrite their databases. Tag or record the baseline commit, dependency lockfiles and reference test results before migration. Use a copied database for migration testing; document backup/restore and schema compatibility. Legacy programs must not concurrently mutate the production server database.

Freeze the approved mockup revision (currently 4c02eb116d380f369c757367d0bfac19ed171a29) and its latest approved renders. Copy reusable UI into apps/web-ui initially; replace simulated state and actions behind interfaces rather than redesigning screens. Keep mockup fixtures usable by both visual tests and development API stubs. Do not compare redesigned Settings screens against obsolete Figma screenshots; approve and pin current reference images.

## 5. Server modular design

Add modules within existing crates before creating additional crates. UI and transport concerns must not leak into core or provider code.

| Module | Responsibilities |
| --- | --- |
| api / auth | Versioned routes, client identity, access permissions, validation, error envelopes, event subscriptions. |
| portals | Saved portal accounts, credentials, provider selection, connection health, session lifecycle, per-account concurrency. |
| providers | Existing Generic MAG250 and STBEmu MAG520 adapters; provider capabilities and request compatibility. |
| catalog / epg | Background refresh, pagination, Everything, category exclusions, sorting, search, hierarchy, program guide, artwork. |
| profiles / collections | Active profile per client, local favorites, account-scoped portal favorites, category preferences and collections. |
| watch | Resume, history, live tuning history, watched status, next episode and progress checkpoints. |
| playback | Resolve media, issue session IDs, authorize media access, retry/release links, enforce provider session limits. |
| transfers | Persistent downloads/recordings, progress, cancellation, retries, authorized FFmpeg inputs and output management. |
| local_library | Configured server roots, scan jobs, metadata and artwork, incremental indexing and authorized file playback. |
| youtube | Google account authorization, subscriptions, browsing, permitted playback integration and phone queue coordination. |
| sponsorblock | Segment fetching, normalization, cache, per-profile preferences and capability-gated delivery. |
| storage / jobs | SQLite migrations and transactions, bounded background work, cancellation, cache policy and health. |

Reuse the existing portal worker and serialized database worker initially. Refactor a worker only when a concrete server integration requires it. Scope state by account, profile and client; do not copy the old desktop notion of one globally selected portal/profile into a multi-client server. Account switches must invalidate old in-flight results. Keep provider identity scoped by account and media type, including parent IDs where necessary.

Use explicit service interfaces, typed commands/events, dependency injection for transport and clock, and test doubles for provider, media and database boundaries. Publish events only after durable changes commit. Preserve cached data on partial refresh failure, surface coverage and freshness, and bound all concurrent refresh/transfer jobs.

### API contract (initial proposal)

Version routes under /api/v1. Publish an OpenAPI contract, generate TypeScript types and use shared fixtures. Endpoint names below are proposed and may be adjusted before the contract is frozen.

| Route group | Operations |
| --- | --- |
| /health, /capabilities | Readiness, supported sources, player and server features. |
| /portals, /portals/{id}/connection | CRUD, connect/test, status and refresh. Never return stored secrets. |
| /profiles, /profiles/{id}/preferences | CRUD, profile selection, preferences and category exclusions. |
| /catalog, /categories, /search | Paged browse, Everything, filters, search, ordering and coverage. |
| /items/{id}, /items/{id}/seasons, /items/{id}/episodes, /epg | Details, hierarchy, guide and catch-up availability. |
| /home, /history, /favorites, /collections | Scoped shelves, watch state and personalization mutations. |
| /playback/sessions | Create, get, checkpoint, heartbeat, refresh and stop sessions. |
| /transfers | Queue, list, cancel, retry, stop recording and remove saved files. |
| /local-library/sources, /local-library/scans | Add/remove roots, start/cancel scans, report scan state. |
| /youtube/account, /youtube/subscriptions, /youtube/queues | Authorized account connection, sync, browse and device queue. |
| /sponsorblock/segments | Authorized capability-gated segment lookup by video identity. |
| /events | WebSocket for committed changes, job progress and invalidation. |

Use opaque IDs, explicit account/profile scope, pagination, consistent timestamps and structured errors (code, message, retryability). Idempotency keys for playback creation, queued transfers and retried mutations. Treat WebSocket messages as invalidations with revisions; recover after a disconnect by refetching snapshots. Use client-generated request generations/abort signals to suppress stale responses. No request on each D-pad move or local quick-filter keystroke.

## 6. Protocol preservation (release blocker)

Read [PROTOCOL.md](PROTOCOL.md) and [protocol verification](PROTOCOL-VERIFICATION.md) first. Keep src/media_hub_tui/lib/stalker.py and stbemu.py as authoritative reference implementations. The existing Rust adapter is not a reason to invent a simplified Stalker variant.

1. Record existing Python and Rust test results and enumerate any known differences.
2. Preserve the existing Rust provider and build a differential fixture harness: run Python and Rust against identical synthetic portal responses; compare request sequence, methods, paths, ordered query serialization where significant, headers, cookies, body fields, retry and cleanup.
3. Cover generic handshake/404 fallback, MAG520 shell/JS discovery, device identifiers, token replacement, authentication refresh, watchdog and live snapshot initialization.
4. Cover categories, ordered lists, pagination/completeness, deduplication, metadata, EPG, series seasons/episodes/files, favorites verification, catch-up behavior where supported, stream resolution, content user agent and exact release behavior.
5. Test connection changes: overlapping requests, profile switching, simultaneous clients, reconnects, cancelled playback creation, expired links and server restart. Do not invent a multi-session mode unsupported by the provider.
6. Keep API tokens/cookies on the server. Pass only media-required headers to clients when direct playback is appropriate; never forward portal API authorization to an unrelated media origin.
7. Run the existing protocol regression commands and a server-level authorized portal smoke test using both available provisioned device modes. Record results without credentials, signed URLs or device identifiers. Compare actual playback, EPG, catalog, favorites and release behavior against the Python reference.

Do not change reference protocol behavior merely to make Rust tests pass. If Rust differs, fix Rust or document and obtain acceptance of an intentional compatibility change. A Python sidecar is a contingency only if a necessary operation cannot yet be ported faithfully; do not introduce one by default.

## 7. Shared UI and interaction

Retain the component structure in mockup/src: shell/session, reusable UI and navigation, library, playback, settings and YouTube. Split local presentation state from server state. Prefer straightforward React state/context plus a small query/cache layer; avoid framework churn. Use a typed platform adapter for native functions and a separate data adapter for server APIs.

- Reuse fonts, icons, colors, spacing, layouts, dialogs, shelves and focus styling. Preserve responsive browser layouts and adapt the TV layout to legibility at viewing distance without losing the approved appearance.
- Build explicit focus zones (sidebar, header, shelves, list/grid, player overlay, modal); maintain stable item IDs and deterministic direction selection. Restore focus and scroll offset when returning from a screen or closing a modal. Handle virtualization without losing the focused item.
- Map DPAD_UP/DOWN/LEFT/RIGHT, DPAD_CENTER/ENTER and BACK; handle repeats, long press and key-up without double activation. Use a single input owner; do not dispatch both Android and synthetic DOM events for one key. Respect text inputs and the system keyboard. Back dismisses transient UI, then navigates to the preceding screen.
- Keep focus, scrolling, animation and key feedback local. Use incremental loading, cancellation, image caching, bounded thumbnail sizes and a virtualized catalog where needed. Avoid re-rendering the whole application on progress ticks.
- Maintain keyboard and mouse accessibility in browsers; no hover-only essential controls. Maintain shared components with platform-specific input behavior behind adapters.
- Settings has exactly the four approved sections. Category management stays reachable from its relevant browse screen; do not silently reintroduce removed generic settings.

## 8. Media playback contract

Define one TypeScript PlayerAdapter and native message schema. Commands: load, play, pause, stop, seekTo, seekBy, setRate, setVolume, setMute, selectAudioTrack, selectSubtitleTrack, setAspect, setVideoBounds, setFullscreen, dispose. Commands and events carry session ID/generation; stale events are ignored. Events: ready, playing, paused, buffering, position, duration, seekable range, tracks, ended, error and released. Report capabilities so unsupported controls are disabled (live streams may be unseekable).

Server returns a short-lived media descriptor (session ID, source kind, authorized URL, required media headers, expiry, resume position, capabilities). Keep ephemeral URLs out of persistent media identity and logs. Resolve on demand; refresh once after eligible transient failure, then offer a manual retry. Release every issued provider link, including cancelled sessions; use leases/heartbeat and bounded cleanup after disconnect. Save progress from actual player events (retain existing 10-second checkpoint, 30-second history threshold and 90% completion initially); final flush on stop and recover last checkpoint after crashes. Avoid counting buffering as viewing. Preserve profile-scoped history and automatic next episode behavior.

### Android

Kotlin owns Media3 Player, lifecycle and Android audio focus. Start with a native SurfaceView for efficient video output; evaluate TextureView only if necessary for layering and after checking 4K, HDR and performance. The WebView renders the UI and controls; native host places the video surface into the designated viewport and handles fullscreen changes. Test embedded playback, overlay transparency, z-order, clipping, resizing, subtitles, remote focus transitions and video lifecycle on actual Chromecast hardware. Use physical/logical pixel conversion carefully on devices with a lower-resolution UI layer.

Prefer packaged local UI assets, a trusted origin, a narrow typed WebView bridge, navigation allowlists, no arbitrary remote JavaScript bridge access and no broad file access. Keep native player surfaces out of the focus chain when React controls own navigation. Handle Activity pause/resume, network change, sleep/wake, HDMI/audio changes, Android back and app exit. Do not intercept OS Home or volume handling unnecessarily.

### Browser

Reuse the shared PlayerAdapter and server session API. Qualify browser playback, including supported media formats, required provider headers, cross-origin requests, tracks, seeking, and fullscreen. Document which sources play directly and which require an authorized server media endpoint.

### Local media / network delivery

Serve authorized files with HTTP Range support, correct MIME, stable IDs and seek behavior; never expose arbitrary filesystem paths or directory traversal. Support existing downloads and recordings without duplicating files. Scan only configured roots; handle offline mounts, symlinks, rename/deletion, incremental scans and cancellation. Removing a root removes it from the index, not the files themselves. Require explicit confirmation for physical deletion. Prefer direct play and remux only when needed; transcoding is deferred until a demonstrated requirement.

## 9. YouTube and SponsorBlock

The mockup simulates one Google account per server, subscriptions, home integration and per-TV phone pairing. A5.2 supersedes the server-wide account model: each IPTV profile may independently connect or disconnect one Google/YouTube account using the existing device authorization workflow. The production service must implement only supported/authorized mechanisms; the simulated workflow does not establish that a public YouTube receiver or TV-code API exists.

- Evaluate permitted YouTube Data API authorization (browser-based OAuth with appropriate client type, minimum scopes, encrypted token storage, revocation and quota-aware sync). In A5.2, scope account authorization, credentials and subscription caches to the IPTV profile; keep provider credentials server-side.
- Validate subscriptions, video metadata, search where authorized, and playback via an official supported player on both platforms. Preserve required player controls, branding, ads and restrictions. Never use a generic stream resolver to extract protected YouTube media or circumvent access controls. If a video cannot play in the embedded player, provide an appropriate official playback handoff and report capability limitations.
- Investigate supported phone pairing/casting APIs separately. Do not claim compatibility with YouTube's own Link with TV code unless verified and permitted. A first-party app queue paired with an expiring code is a possible distinct fallback, not a substitute falsely labeled as YouTube pairing.
- Maintain app-local watch progress and Home integration only where permitted and observable; official playback handoff may not expose progress. Respect YouTube API data-retention and deletion rules.
- SponsorBlock is a separate capability, not an ad blocker. Fetch authorized segment metadata by video ID, cache with a TTL, normalize/merge overlapping selected segments and validate times against duration. Prefer privacy-preserving lookup where supported. Handle no results, API outages and invalid data without interrupting playback.
- Design shared segment preferences, timeline display, skip/undo behavior and a local timing controller for playback surfaces where this is permitted. On a supported seekable player, act once on entry to a selected segment, avoid seek loops, account for manual seeks, rate, resume and overlapping segments; allow undo without immediately re-skipping. No server round trip during playback. Never skip YouTube-served advertising.
- **Gate:** YouTube's API policies restrict altering standard player behavior. Do not enable automated SponsorBlock skipping or add overlays to the official player unless the integration is confirmed permissible. Default to disabled when unsupported; do not treat IPTV playback as proof of authorized YouTube playback. Document the supported capability matrix separately for Android TV and browsers. Use synthetic/owned media to test segment logic independently of YouTube.

References: [YouTube developer policies](https://developers.google.com/youtube/terms/developer-policies), [policy guidance](https://developers.google.com/youtube/terms/developer-policies-guide), [IFrame player parameters](https://developers.google.com/youtube/player_parameters), [SponsorBlock API](https://github.com/ajayyy/SponsorBlock/wiki/API-Docs).

## 10. Security, deployment and observability

- Separate server and client configuration; server owns portal and Google credentials, clients currently use scoped grants in platform storage. Replace manually provisioned token entry with password-based login and revocable sessions in A5.2; keep provider credentials server-side. Protect secret files with restrictive permissions; use a secret store when available. Redact credentials, MAC/device identifiers, media URLs and tokens in logs.
- Require explicit client pairing/authentication even on the LAN; use encrypted transport for remote connections, restrict listening addresses and configure TLS/reverse proxy as appropriate. Avoid open LAN media proxies. Apply CORS, origin validation, WebSocket authentication and request limits.
- Constrain media proxy URLs and provider redirects to authorized origins; guard against SSRF and DNS rebinding. Handle user-configured local portal addresses through explicit administrator-approved boundaries. Run FFmpeg with validated argument arrays, not shell commands. Enforce source-root boundaries.
- Provide a server config example, persistent data directories, backup/restore, migration procedures, a service or container deployment option, health/readiness endpoints and structured logs. Keep media files on mounted volumes and secrets out of images. Test a fresh install and restart.
- Measure catalog sync duration, queue depth, API latency, active playback leases, failures and memory usage without logging sensitive values. Client diagnostics should expose buffering, decoder, dropped frames and focus/input timing without identifiers.

## 11. Milestones and acceptance gates

Implement in the following order. Each milestone should be a small independently testable PR or series of PRs. No fixed dates until hardware and integration feasibility are known.

### A0 — Baseline and contracts
- [x] Record reference commit, mockup visual/workflow suite, Python and Rust test baseline.
- [x] Record architecture decisions, module boundaries, API draft, migration/backups and legacy preservation strategy.
- [x] Establish mock API fixtures and platform/player adapter types.
- **Exit:** reviewed design and test baseline; no loss of existing functionality.

### A1 — Android TV feasibility (first executable client)

**Accepted for A2 progression with exceptions:** the owner approved proceeding after the physical Chromecast smoke test and successful automated checks. Unchecked items below remain outstanding validation, not passed tests. See the [acceptance decision](A0-A1-VERIFICATION.md#a1-acceptance-decision-december-8-2026).

See the [device checklist](ANDROID-TV.md#chromecast-acceptance-checklist) and the [YouTube and SponsorBlock qualification](A0-A1-VERIFICATION.md#youtube-and-sponsorblock).

- [x] Package the existing mock UI in a Kotlin TV Activity; TV launcher entry and proper remote navigation.
- [ ] Exercise Home shelves, catalog, modal, settings, text entry, back and focus restore with the physical Chromecast remote.
- [ ] Integrate Media3 using representative authorized/test HLS, MPEG-TS and local media; validate embedded and fullscreen surfaces and custom controls.
- [ ] Test playback with multi-audio/subtitle, buffering/reconnect and relevant device codecs/resolutions.
- [ ] Investigate official YouTube playback and SponsorBlock policy/capability separately; test generic segment logic on owned media.
- **Exit:** user accepts real-device visuals, input, scroll and playback. If gate fails, document measured issue and evaluate the smallest alternative before proceeding.

### A2 — Rust server foundation and parity

**Accepted:** see [A2 verification](A2-VERIFICATION.md) for the standalone server, fixture checks, authorized MAG520 smoke and remaining exceptions.
- [x] Add iptv-server, configuration, startup/shutdown, authenticated API, WebSocket, SQLite migration and health.
- [x] Expose existing account/profile/catalog/watch services; preserve scoped identity, snapshots and existing DB data.
- [x] Port desktop-owned credential/session orchestration into server without GUI dependencies.
- [x] Implement differential protocol fixtures and server-level protocol parity tests.
- **Exit:** standalone server works with fixture portal and an authorized real portal; protocol parity passes.

### A3 — Android TV core vertical slice

Accepted for A4 after owner Chromecast verification. See [A3 verification](A3-VERIFICATION.md) for the observed results and remaining Android TV release checks.

- [x] Connect the UI to the real API for portal/profile selection, Home, Live TV, Movies, Series, details, EPG and search.
- [x] Play authorized live, movie and episode streams with Media3 using the session API. Support resume, seek, stop/release, reconnect, favorite and watch updates.
- [x] Persist client connections and implement loading, empty, error and offline states plus WebSocket reconnect and resync.
- **Exit:** from fresh setup to playback and restart/resume on Chromecast without mock data; user accepts remote and visual behavior.

### A4 — Browser Client Foundation

**Accepted:** see [A4 verification](A4-VERIFICATION.md) and [known issues](KNOWN-ISSUES.md).

- [x] Serve the shared browser application from the Rust server and connect A3 workflows to its API.
- [x] Automated browser, Android and server regression verification.
- [x] Owner accepted the implemented workflows with documented deferred issues.
- **Exit:** supported workflows accepted; remaining playback and release checks are tracked, not presumed passed.

### A5 — Complete shared features in both clients

Implement the following subphases in order, using the shared React UI and platform adapters. Keep the [known-issues inventory](KNOWN-ISSUES.md) current.

#### A5.1 — YouTube external playback (accepted)

- Shared server and UI provide Google device authorization, subscriptions, browsing, external playback and profile-scoped watched flags on Android TV and browsers.
- The external player handles playback, resume, ads and SponsorBlock.
- The owner accepted the milestone after completing the remaining verification checks. See [A5.1 verification](A5.1-VERIFICATION.md) and [known issues](KNOWN-ISSUES.md).

#### A5.2 — Remaining core features

- Finish personalization, collections, watch workflows, catch-up where supported, downloads, recordings and applicable Settings.
- Support one independently managed YouTube connection per IPTV profile, including profiles with no connected account. Scope authorization, subscription feeds, Watch Next, favorites and watched state to the active profile. Profile switching must work on Android TV and browsers without requiring reauthorization; connect/disconnect and background refresh must not affect other profiles. Securely store credentials server-side, enforce profile isolation, and provide a safe migration from the existing shared connection without silently sharing credentials across profiles. Preserve A5.1 external playback and watched-on-launch behavior. Verify with two profiles connected to different Google accounts and a disconnected profile, including restart, switching, disconnect and isolation.
- Replace manually entered server tokens with password-based login. Playback compatibility, artwork and concurrent playback investigation are scheduled for A5.7.
- Inventory shared UI and navigation defects as features are exercised; defer broad UI polish.

#### A5.2a — Parental controls, Watch Next and unified favorites

- Store one global hashed 4-digit parental PIN. Set or replace using Reset PIN, authorized implicitly by the saved original provisioned connection token; password sessions cannot reset it. Unlock only the active profile and app session; relock on restart, logout, profile switch or PIN reset, with no inactivity timeout.
- Detect and allow manual overrides of adult live-channel categories and individual channels. Enforce locked visibility, playback and saved recording access on the server.
- Persist a profile-level Watch Next opt-out for each series or YouTube subscription, independent of watch flags. Restore from details. Marking the latest episode/upload watched is separate and allows later content to reappear.
- Replace production collections and portal favorite indicators with profile-owned favorites; portal synchronization reconciles the union and retries failures. Migrate existing collections without reimporting removed favorites.
- Verify both clients and the regression suite before acceptance. See [A5.2a verification](A5.2a-VERIFICATION.md).

#### A5.3 — Rebranding, refresh, Stalker configuration, UI and navigation fixes

- Fix client refresh behavior: reproduce and trace the reported periodic refresh. Playback sends a checkpoint every 20 seconds; the server publishes a watch event and the shared UI increments a global revision. Keep lease heartbeats and progress persistence, but use topic- and scope-specific invalidation, suppress redundant reloads, and preserve focus, scroll, selection and playback. Keep EPG clock updates local and YouTube authorization polling limited to pending sign-in; poll transfer progress only while needed. Refresh provider catalogs/subscriptions independently on the server with appropriate caching and quota limits. Preserve reconnect/resync and cross-client updates.
- Full Stalker configuration: inventory supported portal/device/request-profile options against the provider implementation and reference clients; expose all applicable options in the shared administrative settings, including validation, secure server-side storage, existing configuration migration and connection testing. Do not expose secrets to unprivileged clients or logs.
- Rebrand as Media Hub (project/repository slug `media-hub`): inventory and update user-visible names, repository references, build/package/image names, documentation and CI where applicable. Preserve existing user data, credentials, configuration, database and media paths via compatible defaults or documented/tested migration. Avoid changing Android application identity in a way that unintentionally prevents upgrades. Coordinate the actual GitHub repository rename and update remote URLs and deployment instructions.
- Acceptance: pass `make regression` and CI; verify both production clients, including idle/active playback refresh behavior and cross-client synchronization, complete portal configuration and secret isolation, and rebrand compatibility with existing installations. Record results and remaining limitations before acceptance.
- Resolve remaining identified mockup, focus/navigation, browser history, channel-art and artwork layout issues using shared components; verify browser and physical remote behavior. Handle artwork layout and visual fallbacks here; defer deeper missing-source, relay and cache investigations to A5.7.
- Acceptance: verify responsive layouts, focus/Back/Forward, scroll restoration, dialogs, artwork fallbacks and remote navigation on both production clients; pass applicable regression tests.

#### A5.4 — Auth/settings polish, portal HTTP policy, password login and performance

- Force token authorization for password and parental PIN resets: require explicit entry/verification of the provisioned client token to set or reset the client password and the global parental PIN, rather than authorizing implicitly or hiding reset behind token-only login sessions. Preserve password-session revocation and global parental relock on reset.
- Fix Settings navigation: resolve directional/Tab focus, section switching, and Back/Escape restoration issues across Settings sections, dialogs, and controls on both Android TV and browser clients.
- Move "Allow unencrypted provider media and artwork" into portal settings when HTTP is used: move the cleartext provider media/artwork toggle out of the portal list card and into per-portal settings, shown/applicable when the portal URL uses `http://`.
- Make password login easier: streamline connection setup and password login UX on both clients so connecting with a password requires minimal manual configuration.
- Improve client and server performance: profile and reduce latency and overhead in server API/catalog/playback paths and shared React UI rendering/loading across both clients.
- Acceptance: verify token-enforced password/PIN resets, Settings navigation on browser and Android TV, conditional HTTP portal media policy in portal settings, streamlined password login, and measured client/server performance improvements; pass `make regression` and CI.

#### A5.5 — Containerization

- Container deployment and native development:
  - Retain the existing native `cargo run` development/testing workflow, including support for the existing configuration-file argument; containers must remain optional and must not be required to run regression tests or develop the server.
  - Use a single shared `.env` configuration convention for both native Cargo execution and container execution. Load application environment variables from the project-root `.env` automatically for `cargo run` and explicitly pass the same file into the container via Compose; do not assume Compose interpolation alone exports variables to the application. Document configuration precedence (explicit process environment overrides `.env` defaults), missing-file behavior and development versus container path settings. Preserve existing JSON configuration and secret storage; do not require duplicate environment files or manually sourcing `.env`.
  - Provide a version-controlled `.env.example` documenting all supported application environment variables with safe placeholders/defaults. Keep the real `.env` out of Git, image build context and logs; do not bake credentials into images.
  - Provide one OCI-compatible `Containerfile` and one `compose.yaml` for both Docker and Podman, including rootless operation. Explicitly select the Containerfile in Compose; avoid engine-specific features, privileged containers, host daemon sockets and mandatory root access. Document Docker Compose and Podman Compose prerequisites/commands, port mapping, persistent volume ownership and rootless/SELinux permissions as applicable.
  - Provide persistent config/database/cache/media volumes, health/readiness checks, non-root application execution, and documented secrets, backup/restore, upgrades and restart behavior. Verify fresh deployment and migration from an existing installation without data loss.
  - Publish the production image to GHCR and Docker Hub as vm75/media-hub and the signed APK to GitHub Releases only on stable semantic version tags. Provide release signing, deployment and Google OAuth production-publishing instructions.
  - Acceptance: verify native `cargo run` and regression tests without a container runtime; verify automatic `.env` loading and equivalent settings in both execution modes, Docker Compose and Podman Compose including rootless operation, build/start/stop/restart, writable persistent volumes, data retention and absence of secrets in images/logs. Record any platform-specific prerequisites or limitations.

#### A5.6 — Authenticated MCP server (accepted December 16, 2026)

Owner-confirmed complete. See the [verification record](A5.6-VERIFICATION.md); outstanding release checks carry forward to A6 without blocking milestone acceptance.

- Separate milestone following A5.5, with independent implementation and acceptance.
- MCP: provide an authenticated server-side Model Context Protocol interface reusing existing application services for catalog browsing/search, favorites, watch history, watched/Watch Next actions and supported playback controls. Enforce account/profile scope, parental restrictions, and existing playback lease limits; distinguish read-only operations from explicit mutations. Do not expose provider secrets, raw tokens or unauthorized media URLs. Document supported tools, configuration and client setup; do not introduce a second media library or player.
- Acceptance: verify authorized tool discovery and operations, rejected unauthenticated and out-of-scope requests, parental restrictions, profile isolation, playback lease enforcement, and regression tests. Document setup and remaining limitations.

#### A5.7 — Playback hardening and conditional desktop wrapper (accepted December 15, 2026)

Owner-confirmed complete on December 16. See the [hardening record](A5.7-HARDENING.md); remaining qualification checks carry forward to A6. A desktop wrapper remains conditional, not a required deliverable.

- Investigate browser playback compatibility, missing artwork and authorized multi-client/provider concurrency limits. Keep the current single-stream guard until verified. Resolve or document findings before deciding whether a desktop wrapper is needed.
- Only if browser playback investigation demonstrates an unresolved limitation, evaluate a minimal wrapper with a suitable media adapter. Reuse the same UI and server; do not revive separate native desktop development. Skip if browser playback suffices.
- Acceptance: record browser compatibility, artwork source/relay/cache findings, authorized concurrency and real-device playback results; pass applicable regression tests. Document the wrapper decision and verify the wrapper if implemented.

#### A5.8 — Local Library (deferred indefinitely)

Not a prerequisite for A6 or a scheduled feature. The following scope is retained only for possible future reconsideration.

- Support server-local Jellyfin-organized folders, multiple user-configured libraries, existing per-folder metadata and artwork, and incremental scans. Do not require a Jellyfin server. Support authorized playback on both clients; preserve user files.

### A6 — Release qualification

- Verify both clients with authorized media, including sustained sessions, restart, recovery, isolation, migrations and performance.
- Qualify the Android TV APK and browser deployment (and wrapper only if needed), review remaining known issues, and obtain owner acceptance.

## 12. Test strategy and quality targets

Targets below are proposed engineering budgets, not measured results. Adjust only after reviewing real-device traces and user feedback.

| Area | Acceptance |
| --- | --- |
| UI fidelity | Playwright compares every approved screen/dialog with frozen current references; capture actual TV and browser views and manually review fonts, focus, layout, overlays and scaling. |
| Remote responsiveness | Target p95 key-to-focus paint under 100 ms on target Chromecast; no lost/double presses, focus traps or unexpected jumps during long repeat sequences. |
| Scrolling | Aim for display-refresh-rate interaction with no sustained visible stutter; verify populated catalog/shelves and bounded memory. |
| Playback | Hardware decoding where device/codec supports it; test 1080p and supported 4K inputs, startup, seek, buffering, tracks, subtitle rendering, aspect, fullscreen and audio sync. |
| Protocol | All existing Python/Rust regression suites plus new differential fixtures and authorized smoke tests; no unapproved request differences. |
| API/storage | Contract tests, permissions, isolation, migration, idempotency, cancellation, stale events, restart and partial failures. |
| Transfers/library | Restart queue, range/seek playback, cancellation, removal without accidental deletion. Local Library root-scan checks are deferred with A5.8. |
| Reliability | Extended real-device session and channel switching with stable memory, no orphaned playback leases and no unreleased provider links. |

CI: keep the current Rust checks and existing Python regression suite; add server-only build/test and generated contract checks; shared UI type-check/build and Playwright tests; Android build/lint/instrumentation; browser playback and interaction checks. Use real Chromecast and supported browsers for playback acceptance. Never put real portal credentials or production data in CI.

## 13. Immediate next tasks

1. Proceed to A6 release qualification; carry forward documented outstanding checks from earlier milestones. Do not schedule A5.8 unless the owner explicitly reopens it.
2. Reuse the production shared UI, Rust server and mockup; verify both clients with appropriate tests.
3. Record capability limitations and new defects in [known issues](KNOWN-ISSUES.md), without broad UI refactoring.
4. Follow the [roadmap](ROADMAP.md) for the subsequent phases.

Keep [architecture](ARCHITECTURE.md), [roadmap](ROADMAP.md), [requirements](REQUIREMENTS.md) and the [README](../README.md) in sync. Retain historical acceptance evidence without treating retired milestones as current work.

### Platform references

- [Media3 on Android TV](https://developer.android.com/media/media3/ui/androidtv)
- [Media3 surface selection](https://developer.android.com/media/media3/ui/surface)
- [Android WebView security](https://developer.android.com/privacy-and-security/risks/insecure-webview-native-bridges)
- [Axum documentation](https://docs.rs/axum/)
