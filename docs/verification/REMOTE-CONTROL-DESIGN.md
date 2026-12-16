# Authenticated MCP for Android TV playback control

**P0 physical feasibility accepted by owner (2026-12-15).** P1–P6 production implementation is committed; qualification is in progress. See [verification evidence and outstanding gates](REMOTE-CONTROL.md). The baseline is server and Android TV v0.1.6 on `a5.6` after [A5.7 hardening](HARDENING.md). Record the exact revision at P0.

## Objective and scope

Allow an authenticated agent to discover Android TV clients, resolve movie or series titles (including speech-recognition mistakes), and start or control playback on a particular TV, including when the Media Hub UI is closed. Example commands include

- Play movie "xyz" on "client c1".
- Play the next episode of "show abc" on "client c2".
- Pause, resume, or mute "client c1".

The [roadmap](https://github.com/vm75/media-hub/blob/4a008e8d4011902f3b7a9f8ce8109cf1203ff6c5/docs/ROADMAP.md) scopes A5.6 to Android TV playback. The seven tools below cover discovery, cached media lookup, playback and status. Favorites, history browsing and explicit watched or Watch Next edits from the earlier milestone outline are outside this plan. Playback still updates normal history and progress.

Use the existing Rust server, library, shared React UI and Android player. Keep the browser unchanged. No additional server, container, cloud push service or AI model is required.

## Architecture

Agent → authenticated MCP Streamable HTTP endpoint → Rust server (search, device registry, command router) → authenticated outbound WebSocket maintained by each TV → lightweight native Kotlin service → existing Android host and Media3 player via IPC.

The TV reports registration, command acknowledgements/results and playback state back along the same connection. Use stable device and media IDs rather than names for routing after search. The server resolves the active profile's next episode and the player retains existing progress tracking.

## A5.6.1 — Background service feasibility (first gate)

Before P1, use a disposable authenticated WSS fixture and a fixed synthetic clip to test the service on a physical TV. Prove the clip actually plays after the main process is reclaimed. This isolates the Android feasibility test from the production broker and provider work in P1–P4. A foreground service is an Android lifecycle mechanism, not a visible foreground activity. It must not open UI, request audio focus, reserve video decoders, interfere with other applications, or hold continuous wake locks while idle. Netflix, SmartTube and other apps should operate normally. Only an explicit play request should attempt to bring Media Hub to the foreground.

- Optional remote control, disabled by default. Start from visible settings after user consent; stop/disconnect immediately when disabled. Show the required ongoing foreground-service notification, with a stop action where practical.
- Run native Kotlin in a dedicated :remote process. Do not load WebView, React UI, catalog, artwork, player, or application-wide heavy initializers there. Audit Application startup and shared configuration access across processes; use IPC or safe persistent storage.
- Reuse OkHttp from `app/build.gradle` for the outbound socket. Connect only while enabled. Reconnect with exponential backoff and jitter. Measure cached main-process memory separately after Home and after exit.
- The app targets SDK 36 with minimum API 26. For `connectedDevice`, document the external device interaction, required foreground service permissions and which documented prerequisite the app legitimately meets. The current `INTERNET` permission alone is insufficient. Check boot eligibility separately. Do not misdeclare a service type or bypass platform restrictions.
- A foreground service does NOT by itself allow background activity launches. Test the explicitly user-granted SYSTEM_ALERT_WINDOW permission on actual supported TVs, including cold launch after the UI process is reclaimed. If unavailable, provide an actionable user-driven launch fallback where supported and report that automatic playback was blocked; do not report success.
- Test automatic start after BOOT_COMPLETED where supported and enabled. Do not keep the TV awake. Force-stop requires user restart; deep sleep, OEM process termination and power-off may make the device unreachable.
- **P0 passes** when the physical TV receives an authenticated command and plays the fixture directly with the UI closed. Record OS, firmware, permissions, idle service PSS, total app memory, CPU and impact on other apps. Stop and revisit the design if the service type or automatic launch cannot be supported. A notification tap alone cannot pass this gate.

Check Android’s [foreground service types and prerequisites](https://developer.android.com/develop/background-work/services/fgs/service-types), [background activity launch exceptions](https://developer.android.com/guide/components/activities/secure-bal) and [restrictions on starting services](https://developer.android.com/develop/background-work/services/fgs/restrictions-bg-start) for the tested OS and target SDK.

## A5.6.2 — Client identity and discovery

- Persistent installation UUID, editable human-readable device name, platform android-tv, application/protocol version, active profile ID, capabilities (including background launch), playback summary, last seen and online state.
- Persist authorized device identities and revocable device credentials using existing server storage; maintain live sessions in memory. Reuse existing authentication/pairing where suitable; avoid exposing tokens.
- Client initiates the outbound connection; no TV listening port. Authenticate before registering, reject unauthorized sessions and replace an older authenticated socket atomically.
- Handle duplicate display names by returning distinct device IDs and asking the agent to disambiguate. Never guess a target. Profile changes must refresh authorization and state; validate again at execution.
- Provide status for known offline devices without permitting queued offline playback.

## A5.6.3 — Remote command protocol

Each TV opens an authenticated connection to `/api/v1/remote/ws`. The server accepts work only for a registered, authorized TV. Receipt, permission to execute and observed player outcome are separate steps. The [v1 contract](#93-remote-transport-contract-v1) defines the messages, deadlines and handling of lost responses.

## A5.6.4 — Android playback integration

Use a small IPC contract between the service and existing host/player (e.g. a bound service with typed messages). Preserve a single existing playback controller and normal navigation/history semantics. Start the UI/player on demand from a play request, passing a validated media ID rather than raw provider URL; do not initialize browsing unnecessarily.

| Action | Behavior |
| --- | --- |
| Play movie | Start or resume existing movie |
| Play episode | Start the selected episode |
| Play next episode | Resolve against the active profile using the [episode policy](#95-search-and-next-episode-semantics) |
| Pause/resume | Control current Media Hub playback |
| Stop | Stop and release player resources |
| Mute/unmute | Change Media Hub player audio only, not system volume |
| Seek | Validate and apply position |
| Status | Report actual player state |

Respect active profile, excluded categories, parental PIN/session rules, source permissions and existing watched/progress behavior; remote access must never unlock adult content implicitly. Check authorization when resolving and again when executing. Report a stale profile or no eligible next episode rather than selecting unrelated content. Control of SmartTube or other external players is not guaranteed and is out of scope.

## A5.6.5 — Fuzzy and phonetic search

Search the eligible cached movies and series for the chosen TV. Return ranked candidates and require clarification for ambiguous or weak matches. Evaluate phonetic matching against representative languages and names. Include “Intersteller” → *Interstellar*, “Oppen hymer” → *Oppenheimer*, “Game of thrown” → *Game of Thrones* and “Breaking bed” → *Breaking Bad* in the [search tests](#95-search-and-next-episode-semantics).

## A5.6.6 — Authenticated MCP

Expose Streamable HTTP at `/mcp` in the existing Axum server. Authenticate every request, including discovery. Keep separate device and agent credentials. The [tool contracts](#96-mcp-integration-and-typed-tool-contracts) define the supported operations, arguments and outcomes.

## A5.6.7 — Settings and diagnostics

Both features default to off. Require explicit opt-in on the TV and operator authorization for each agent and device. Follow the [configuration and settings plan](#97-configuration-settings-and-operations) and mirror changed settings in the approved mockup.

## A5.6.8 — Verification

Use these proposed performance targets for P0 baseline measurements and P6 qualification. Record deviations and their impact.

| Metric | Target |
| --- | --- |
| Idle service PSS | ≤ 50 MiB (owner-approved after P0 measurement) |
| Idle CPU | < 1% average (document measurement basis) |
| Continuous wake locks | None |
| Heartbeat | 30 seconds initially, tune for network liveness |
| Reconnect | 1–60 seconds with jitter |
| ACK on LAN | ≤ 1 second |
| Warm playback control on LAN | ≤ 500 ms |
| Cold UI launch | ≤ 5 seconds, excluding buffering |
| Idle stability | 24 hours without sustained memory growth |

Measure service and total app PSS including cached UI; compare against baseline and record real TV model/OS. Example ADB diagnostics:

```sh
adb shell dumpsys meminfo top.aalay.mediahub
adb shell dumpsys meminfo top.aalay.mediahub:remote
adb shell dumpsys procstats --hours 24
adb shell dumpsys power
adb shell top -b -n 1
```

Report socket availability separately from background launch capability. A registered service can stay online after the main process exits. Mark the TV offline on disconnect or liveness timeout and require a fresh registration after network loss.

Use the [test matrix](#98-test-matrix-and-release-evidence) to collect evidence for the [definition of done](#10-definition-of-done).

Create docs/verification/REMOTE-CONTROL.md when implementation starts, recording commands, device results and explicit exceptions. Do not mark A5.6 accepted until real-TV background launch and resource measurements are verified.

## Out of scope

Browser remote control, remote power-on/Wake-on-LAN, system-wide audio or other-app control, guaranteed external YouTube/SmartTube controls, downloads/favorites/library administration via MCP, voice recognition, embedded models, cloud push, new infrastructure and unrelated UI redesign. A5.7 and later milestones remain unchanged.

## 9. Implementation work packages and dependency order

The existing sections define the product scope; this section is the execution contract for implementation on a5.6. Proposed names are not existing APIs. Keep changes incremental and independently testable. Do not mix A5.8 Local Library or unrelated hardening into this branch.

| Package | Deliverables | Exit criterion |
| --- | --- | --- |
| P0 baseline and spike | Record HEAD, versions, regression baseline, TV firmware and SDK. Run the physical spike. Identify a real agent, transport revision and authentication mode. | A5.6.1 passes with measurements and documented permissions. Confirm the agent supports the proposed authentication before designing credentials. |
| P1 identity/auth | Config flags, device credential lifecycle, schema migration, registry, authenticated device WS and capability discovery | Two simulated TVs; unauthorized, revoked and stale connections rejected |
| P2 command broker | Typed envelopes, target/profile binding, request ledger, deadlines, cleanup and fake TV harness | Deterministic duplicate, disconnect, timeout, backpressure and concurrency tests |
| P3 native delivery | Service settings, secure IPC, host readiness handshake, activity lifecycle and player command adapter | Foreground and cold-start play, pause/resume, mute/unmute, seek, stop and status. Manual navigation remains unchanged. |
| P4 media resolution | Cache-only search, normalization/ranking, profile-scoped episode selection and resume | Fixture coverage, profile isolation, ambiguity and incomplete-hierarchy tests |
| P5 MCP adapter | Supported SDK/transport, credentials, seven tools, integration harness and client setup guide | Real compatible MCP client completes the workflow; all negative security tests pass |
| P6 qualification | Deployment, mockup/settings, operational runbook, regression, CI and physical-TV soak | All required gates recorded in A5.6-VERIFICATION.md |

Start P1 only after P0 passes. Use simulated clients for P1–P2 and fixed, authorized selections for P3. P5 uses the P2 broker and P4 resolver. Keep packages independently testable and commit them separately. Record any proposed scope change for owner approval before changing the acceptance gates.

### 9.1 Repository integration map

| Existing location | Planned change |
| --- | --- |
| crates/media-hub-server/src/main.rs | Compose remote registry and MCP router only when enabled; supervise reaper and shutdown |
| crates/media-hub-server/src/config.rs | Optional remote/MCP configuration, defaults off; validate limits and public endpoint policy |
| crates/media-hub-server/src/state.rs | Add remote service to App/Shared; reuse authorized Grant account/profile resolution, never synthesize an unrestricted Grant |
| crates/media-hub-server/src/api.rs | Capability advertisement and device provisioning/WS routes with dedicated auth; preserve existing event routes |
| crates/media-hub-server/src/media.rs | Extract reusable visibility-aware cached search/selection functions where needed |
| crates/media-hub-server/src/sessions.rs | Reuse existing client-owned playback lease and error/checkpoint paths; do not create a parallel playback API |
| crates/media-hub-server/src/parental.rs and login.rs | Reuse scope/revocation checks; agent tokens cannot act as browser login or parental unlock tokens |
| crates/media-hub-server/src/remote/ (new) | Identity, registry, protocol, broker, lookup, tests |
| crates/media-hub-server/src/mcp.rs (new) | Thin MCP transport/tool adapter over remote services |
| crates/media-hub-library | Migrate the existing SQLite library transactionally for device and agent records. Reuse Store and episode queries. |
| apps/android-tv/app/src/main/java/top/aalay/mediahub/ | Add RemoteService and typed IPC; integrate TvActivity, TvServer and TvPlayer; audit actual transport and secure storage before selecting dependencies |
| apps/android-tv/app/src/main/AndroidManifest.xml | Minimum justified permissions, non-exported service, optional boot receiver after P0 |
| apps/web-ui/src/server-bridge.ts and server-app.tsx | Native-only settings, active grant/profile handoff and remote command entry into existing playback orchestration |
| mockup/ | Mirror only changed Android TV settings using existing visual conventions |
| docs/, .env.example, Makefile | Configuration, operator instructions, verification, focused test target if useful; existing make regression remains mandatory |

Confirm exact source filenames and existing call sites during P0. Prefer modules inside the existing server crate. Keep provider adapters unchanged unless a demonstrated bug requires a focused fix.

### 9.2 Device provisioning and authorization

Enroll from the opted-in TV through the proposed `POST /api/v1/remote/devices` using its normal authenticated connection. Derive the client, account and base profile from `Grant`. Validate the selected profile through the same `connection_profiles` check as `api::auth`. The server assigns a random `device_id`, exposed as `client_id` in MCP. Two installations using the same configured client must remain distinct. A local saved grant ID, installation UUID or display name alone cannot prove ownership or recover a credential.

- Persist the installation UUID, device ID, display name, last seen, owner binding, credential digest and generation, revocation state and timestamps. For password login bind to the individual persistent session, and for provisioned tokens bind to the configured grant fingerprint. Recheck after restart. Logout, password reset, grant removal or rotation invalidate affected bindings. Removing a local provisioned connection must explicitly revoke enrollment because signing out does not invalidate a static token. If offline, disable locally, erase the device secret and surface pending server revocation.
- Persist the agent ID, label, credential digest or issuer/subject, allowed actions and explicit device/profile grants. New installations start with no agent access. Require proof of the current device credential for rotation that retains permissions. Lost credentials require fresh enrollment and operator approval.
- Generate 256-bit random bearer secrets, compare digests in constant time and deliver secrets once over TLS or via the private operator console. Use a single native writer and Android Keystore-backed storage. Keep secrets out of React, URLs, logs and shared mutable preferences. Store no command payloads or copied viewing history in the database.
- Keep credential audiences separate. Only the normal TV grant can enroll and start a lease. A device credential opens its own remote socket. An agent credential authorizes scoped MCP tools only. Recheck authorization at admission, dispatch, execution approval and status lookup. On revocation close affected sessions, invalidate queued work and require deliberate re-enrollment.

**Active profile while the UI is closed.** `server-app.tsx` saves the active grant and selected profile in WebView local storage. `TvServer.scopedGrant` applies the profile per request. After the UI resolves the actual profile (including the default), send the saved grant reference and resolved profile ID to the service via private IPC. Persist this minimal binding with the remote settings. Suspend delivery before a switch, clear stale state and resume only after validation. A change of saved connection requires a new opt-in. The remote process never reads WebView storage or receives the normal grant token.

Issue an opaque `scope_id` for each validated registration, bound to the device, owner, active profile and active portal identity. Replace it on reconnect, profile or portal change, including a switch back. Return it with authorized discovery and require it on scoped calls. Invalidate old selections and pending work. On cold start compare the restored UI identity with this binding before delivery. A missing or mismatched binding requires user recovery. Never choose another saved connection or silently fall back to the default profile.

Apply the locked parental policy even when the TV has an unlock session. Check current visibility for search, selection, playback and status, including previously returned results. Suppress details and control of inaccessible or out-of-scope playback. Never forward a PIN or unlock token. Return a generic refusal for inaccessible IDs. At the normal playback endpoint, validate the remote request reference against the authenticated TV grant, exact selection and current scope. Recheck active provider identity under the playback lock before link resolution.

### 9.3 Remote transport contract (v1)

Authenticate the WSS upgrade at `/api/v1/remote/ws` with a device bearer header. Derive identity from the credential. Negotiate v1 independently of MCP. Each line below is a separate JSON message in a successful exchange, starting with the TV.

```jsonl
{"v":1,"type":"register","profile_id":7,"app_version":"0.1.6","capabilities":["play","pause","resume","stop","mute","unmute","seek","background_launch"]}
{"v":1,"type":"registered","scope_id":"scope-a","heartbeat_seconds":30}
{"v":1,"type":"command","request_id":"req-123","scope_id":"scope-a","action":"play","payload":{"kind":"movie","id":"movie-456","start":"resume"}}
{"v":1,"type":"command_ack","request_id":"req-123","accepted":true}
{"v":1,"type":"execute","request_id":"req-123","scope_id":"scope-a","remaining_ms":43000}
{"v":1,"type":"playback_state","scope_id":"scope-a","sequence":3,"playback_generation":8,"state":"playing","muted":false,"position_ms":1200,"duration_ms":900000,"media":{"kind":"movie","id":"movie-456"}}
{"v":1,"type":"command_result","request_id":"req-123","status":"succeeded","playback_generation":8}
```

**Socket ownership.** Replace a duplicate authenticated socket atomically. Ignore late disconnects, state and results from the old socket. Accept results only for work sent on the current connection. Re-register to refresh profile or capabilities. Require an initial state snapshot, then increasing sequence numbers, transitions and throttled position updates while playing. Use ping/pong for liveness. Track state freshness separately and clear stale media on host death. Reject unsupported versions, invalid shapes, IDs, actions or lengths. Bound frames and reassembled messages to 64 KiB. Never accept raw URLs, arbitrary Intents, shell commands or key events.

**Admission and deadlines.** Start a monotonic deadline at acceptance, including queue time. Initially allow 45 seconds for play and 5 seconds for controls. Limit the server to 128 devices, 16 queued commands per device and 4,096 ledger entries. Retain terminal records for 15 minutes. Reject excess work with a busy response. Serialize mutations per device and use bounded Tokio channels. Hold no registry locks across waits. Start with a 30-second ping interval and 90-second stale cutoff.

1. The server records `accepted` and dispatches a command. The TV validates scope and capability, rejects with a safe reason or acknowledges receipt within two seconds. It takes no playback or launch action yet.
2. On a timely ACK the server rechecks authorization, scope and deadline and sends `execute` once. Anchor the TV deadline to its monotonic time **when sending the ACK** plus the returned remaining lifetime. This conservatively accounts for network delay without synchronized clocks. Discard late approvals and recheck expiry before launch, IPC delivery and player start. A delayed command or lost ACK cannot trigger playback.
3. Report `succeeded` only after the requested state is observed. Use `failed` for confirmed failures, `cancelled` for confirmed cancellation and `timed_out` for expired work known not to have run. If execution was authorized and the outcome is uncertain, return `unknown`. Never advance queued work against uncertain player state until a fresh snapshot and cleanup confirm readiness. Terminal results are immutable.

**Duplicate handling.** Assign a server request ID distinct from the MCP JSON-RPC ID. Atomically reserve each agent’s idempotency key against the normalized tool and arguments before resolving “next” or enqueueing work. An identical authorized retry returns the original command and selection. Changed arguments conflict. Deduplicate by request ID on the TV through expiry, including repeated execution approvals. Use a stable playback start key for the normal lease and checkpoint recovery. Preserve [existing delivery semantics](../DATABASE.md#schema-v21--playback-delivery).

**Interruptions.** Drop unsent work on disconnect, disable, revocation or scope change. Invalidate pending IPC and cancel local startup where possible. Never replay work after reconnect or process death. Stop admitting requests on shutdown and close sockets. The bounded in-memory ledger does not survive restart. A missing record after restart or retention expiry cannot establish failure. Check actual player state before considering another mutation.

### 9.4 Android lifecycle and IPC details

Keep `TvServer`, `TvPlayer` and WebView in the main process. Limit `:remote` to secure settings, the socket, reconnect logic and bounded IPC. Check the [Android version changes](https://developer.android.com/develop/background-work/services/fgs/changes) at P0. Distinguish starting a service from bringing the activity forward. Do not use idle media playback, permanent data sync, invisible overlays, accessibility services or hidden APIs to bypass restrictions.

Use non-exported explicit bound IPC (Binder/Messenger or AIDL across processes; a local Binder cast cannot cross processes). Check caller UID and validate messages. Keep pending command envelopes private to the app. An explicit launch Intent should contain only an opaque request reference; the exported launcher activity must never accept an externally supplied play command, media ID, token or URL as authorization. On cold launch the host obtains the pending request over trusted IPC, verifies expiry, scope and readiness, then delivers it at most once to the bundled UI. Reuse the existing activity when warm. Test both `onCreate` and `onNewIntent` without creating another task or player. Wait for a resumed activity and an explicit ready message from the current authenticated React controller. Reset readiness on page reload, renderer loss or activity destruction. Never inject arbitrary JavaScript strings; reuse origin-scoped WebMessage interfaces and typed messages. No new unauthenticated WebView bridge.

Use one existing orchestration path for local and remote playback: authorized selection -> normal lease start -> native playback adapter -> state callbacks -> checkpoints/release. If already playing another item, serialize stop/flush/release before starting the replacement; honor the active portal’s configured stream limit and existing recovery. Keep the Live TV libVLC fallback outside the movie and episode path. If requesting the current media, do not start a duplicate lease; honor resume/restart semantics deliberately. Report success for play only on confirmed playing with actual progression or existing equivalent validated first-play event, not when Activity starts, lease resolves or buffering begins. Resume/pause/mute/seek succeed only after observed player state; mute/unmute are explicit idempotent setters on the Media Hub player, not toggles or TV system volume. Stop flushes and releases the lease and leaves remote service idle. If external playback owns the screen, never send controls to it.

Preserve `TvActivity.onPause` and `TvPlayer.background()` behavior on Home. The paused UI may be cached. Back exit and destruction close resources. On a warm remote launch, prevent `foreground()` from resuming an old item before the requested selection is validated. If a late lease arrives after cancellation, release it without starting the player. Keep no player reference in the service. A control such as resume never launches the UI or starts background audio.

Reconnect with jitter only while enabled. On boot restore only the opted-in listener where permitted. A notification may open the app after a blocked launch, but must never replay a failed or expired command. Test API 34–36 where available alongside the actual supported TV.

### 9.5 Search and next episode semantics

Use the same locked, profile-filtered library reads as `media::search`. Apply eligibility before ranking, counting or paginating. Search must make zero provider calls, including on an empty or stale cache. Report freshness and incomplete coverage. Never expose portal URLs or raw provider metadata. Treat returned titles and device names as untrusted display text.

Normalize Unicode case, accents, whitespace and punctuation while preserving display text and year. Rank exact, normalized exact, prefix or token, typo and finally phonetic matches, with a stable ID tie-break. Return a match reason and score or confidence band. Reject blank queries and queries over 128 characters. Return 10 results by default, at most 20. Detect ambiguity before applying the result limit so `limit=1` cannot hide a remake or tie. Require the agent to clarify weak or ambiguous results before playing a selected ID.

Benchmark candidate retrieval and ranking on a representative catalog. A literal substring search alone cannot find misspellings. Use a bounded candidate set that also covers typo and phonetic matches. Record recall, p95 latency and rows examined. If an index is needed, backfill outside the request path and maintain it on catalog updates. Avoid per-request full catalog scans.

**Episode lookup.** Title search returns opaque movie and series IDs bound to the active provider and kind. Allow a second `search_media` call with a chosen `series_id` to page through the complete, visible cached hierarchy in canonical order. Return season, episode label, title and an opaque episode ID. Bind cursors to the series and scope. Resolve the ID on the server to the existing playback selection `{kind: "series", id, season, episode}`, using the visible catalog ID for `id`. Use `media::series_id` for the canonical parent when reading episode data. A series alone is never a playable episode.

**Proposed “next” policy.** For an explicit series request, use the active profile’s canonical episode order regardless of display sorting or shelf membership.

1. Require a visible parent and complete cached hierarchy. Return `catalog_incomplete` if coverage is missing. Never bulk sync during lookup.
2. Resume the last unwatched episode in canonical order with positive progress, matching the series detail view in `server-app.tsx`.
3. Otherwise choose the first episode after the last watched one, or the first episode if none are watched. Reuse the ordering logic in `Library::watch_next_episode` without its shelf membership check. This respects “mark latest watched” even with earlier gaps. `Library::next_episode` alone would reopen those gaps.
4. Return `no_next_episode` for an empty or caught-up series. Return the selected episode and start mode on acceptance. Preserve [Watch Next membership](../DATABASE.md#watch-next-membership) and watched flags during resolution. If the selection changes before execution, fail as stale and require a fresh request.

Only the chosen play request may invoke the existing bounded playback-priority metadata resolution. Preserve the A5.7 scheduler and lease ownership.

### 9.6 MCP integration and typed tool contracts

Record the agent/version, supported protocol revision and authentication mode at P0. At P5 pin a compatible maintained Rust SDK for Axum 0.8 and Tokio. Prove interoperability using the selected revision’s discovery, `tools/list`, `tools/call` and error behavior. Keep requests bounded and return command IDs promptly.

- For [2026-07-28](https://modelcontextprotocol.io/specification/2026-07-28/changelog), implement `server/discover`, per-request metadata and the [Streamable HTTP header checks](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http). This revision has no initialization handshake or protocol session.
- If the selected client uses [2025-11-25](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle), test initialization and capability negotiation. Bind any sessions to the authenticated principal, bound their lifetime and authenticate each request. Only claim tested versions.
- Validate the public Host and reject a disallowed Origin with HTTP 403. Require explicit bearer authentication even when Origin is absent. No cookie authentication, permissive CORS or token forwarding. Rate-limit requests per principal and bound unauthenticated work.
- Operator-issued tokens require a compatible agent. Claim [MCP authorization](https://modelcontextprotocol.io/specification/latest/basic/authorization) support only after qualifying the selected revision’s OAuth discovery, protected-resource metadata, issuer, audience, expiry, scope and client authorization flow against a trusted authorization server.

Use the following seven tools. The **target** in the table means both `client_id` and `scope_id` from discovery. Each mutation also requires a unique `idempotency_key` reused for retries of that intent. Return `request_id`, state and remaining lifetime on acceptance. A key grants no authority.

| Tool | Required input | Optional input | Output |
| --- | --- | --- | --- |
| list_clients | none | none | Authorized device IDs, names, online state, last seen and, when authorized and online, scope, profile label and capabilities |
| search_media | target and exactly one of query or series_id | limit, title filters (media_type movie/series, year) or episode cursor | Ranked titles or episode page, typed IDs, freshness, ambiguity or next cursor |
| play_media | target, media_id, media_type (movie/episode), idempotency_key | start (resume by default or beginning) | Command receipt and selected media |
| play_next_episode | target, series_id, idempotency_key | none | Command receipt, resolved episode and start mode |
| control_playback | target, action, playback_generation, idempotency_key | position_ms required only for seek | Command receipt |
| get_playback_status | client_id | none | Online state, freshness and authorized current scope, media, position, duration, mute and playback generation |
| get_command_status | request_id | none | Caller’s pending or terminal state, safe reason and retry guidance |

`search_media` returns `media_id` for movies and episodes and `series_id` for series. Reject unknown or inapplicable fields. Resolve IDs only within their original scope. For pause, resume, stop, mute, unmute and seek, obtain fresh status and pass its playback generation. Change the generation on player replacement or release, including manual navigation. Compare it at dispatch and on the TV before applying the action. Reject stale state, unsupported actions and out-of-range seeks. Nothing in discovery, search or status may launch the UI.

Annotate reads and mutations accurately. Provide typed structured results and concise text. Use HTTP errors for authentication, protocol errors for invalid RPC and tool errors for application failures. Distinguish `device_offline`, `device_busy`, `profile_changed`, `stale_selection`, `no_active_player`, `launch_blocked`, `portal_busy`, `playback_active`, `playback_error`, `ack_timeout`, `command_timeout` and `outcome_unknown`. Never return raw upstream errors.

For “play Intersteller,” select one TV from `list_clients`, search its scope and confirm the movie. Call `play_media` with that target, the returned ID, `media_type=movie` and a fresh key. Poll `get_command_status` every 1–2 seconds up to the deadline. Report success only after confirmation. For an unknown outcome check actual state and avoid automatic replay.

### 9.7 Configuration, settings and operations

Proposed defaults for `.env.example` are below. Use the existing dotenv loader and [deployment conventions](DEPLOYMENT.md). Preserve owner-only JSON configuration and default any new fields for old configurations.

```dotenv
MEDIA_HUB_REMOTE_ENABLED=false
MEDIA_HUB_MCP_ENABLED=false
```

1. Back up the database and private configuration. Upgrade the server first. Verify existing clients still work with both routes disabled.
2. Enable remote enrollment, then opt in on the TV over HTTPS. Place Remote control in Android connection settings. Show editable name, connection state, launch capability, optional reboot preference, stop, revoke and safe errors. Preserve focus during updates and test D-pad and Back.
3. Provide an operator command to list devices, provision a scoped agent and rotate or revoke credentials without putting secrets in process arguments. Enable MCP only with remote control and valid agent authorization. Reject invalid startup combinations. Revoking the last agent must deny access immediately while leaving ordinary playback available.
4. Use the existing server and volumes. Document TLS termination, WSS upgrade, proxy timeouts, trusted forwarding and protection of the backend listener from direct access. Restrict plaintext fixture traffic to explicit loopback tests. Test restart, restore, rotation and removal in native and container deployments.

Keep diagnostics responsive while the portal worker is stalled. Show authorized labels, last seen, capabilities and safe playback state. Track bounded counts and timings for connections, queues, rejections, reconnects and timeouts. Log only event type, timing, safe reason and correlation ID. Redact credentials, device identifiers, search terms, titles and stream URLs across app and proxy logs.

### 9.8 Test matrix and release evidence

| Layer | Required automated coverage |
| --- | --- |
| Rust storage/auth | Migrate and restore the current schema, old config, disabled routes, credential audience, session logout, password reset, static token rotation, lost credentials, two TVs sharing one grant, parental lock and scoped status |
| Rust registry/broker | Duplicate names, old socket results, delayed or lost ACK and execute messages, expiry, conflicting keys, duplicate “next” after progress changes, backpressure, revocation in flight, shutdown and restart |
| Search/library | Exact, partial, accent, typo, phonetic and false positives, non-Latin titles, repeated words, blank input, remakes at limit 1, category exclusions, cold and warm caches with zero provider calls |
| Episode selection | Explicit episode lookup, differing catalog and canonical IDs, partial episodes across seasons, watched gaps, hidden/untracked series, caught-up and incomplete series, reversed display order and independent profiles |
| MCP transport | Revision-specific discovery and schemas, malformed requests, Host and Origin, authorization on every request, cross-agent lookups, scope changes, rate limits and OAuth failures if supported |
| Android host | Protocol parsing, secure credential rotation, IPC caller and Intent validation, reconnect, expiry, duplicate delivery, renderer loss, warm activity reuse, background pause, disable and revoke |
| Shared React | Native capability gating, cold readiness, grant/profile restore and switch, lease cleanup, progress, settings focus, manual navigation and playback replacement, unchanged browser behavior |
| Integration | Two simulated sockets, mock provider, movie and episode leases, every control, portal switch with colliding IDs, stalled provider, single-stream contention, late starts, offline/reconnect and no leaked leases |

**Physical TV qualification**

- Exercise each play path from a visible UI, Home with another app visible, Back exit and a reclaimed main process. Verify the process IDs before and after cold launch. Test a non-default profile, every control, actual progress after restart and denied launch permission. Only explicit play may take the foreground.
- Test network loss, server restart, sleep/wake, opted-in reboot where supported, force-stop, revocation and disable. Verify no delayed launch or automatic replay. Run the 24-hour idle soak with another app used normally. Compare service and total PSS, CPU, heartbeat traffic, wake locks, audio focus and decoder use against the disabled baseline.
- Use authorized movie and series sources for sustained Media3 playback. Exercise contention under the configured stream limit. Measure p50 and p95 for dispatch to ACK, control to observed state, cold launch to ready UI and play to actual progression. Record firmware, network and sample counts.

**Repository checks**

Run from the repository root after installing the [regression prerequisites](../CI.md) and [mockup test dependencies](../../mockup/README.md#validate). `make regression` covers Rust, native deployment, shared UI, production browsers and Android build, JVM tests and lint. Run the mockup checks separately for the settings changes.

```sh
make regression
npm --prefix mockup ci
npm --prefix mockup run build
CI=1 npm --prefix mockup test
```

Run the Android device tests for cross-process IPC and lifecycle behavior on an emulator or physical TV. Record the chosen runner and command when adding the tests. Verify Docker and rootless Podman with the [deployment checks](DEPLOYMENT.md), including credential persistence and disabled startup. Run applicable CI for implementation changes and preserve documentation-only filtering.

Record commits, commands, results, agent/version/authentication mode, sanitized logs and physical evidence in `docs/verification/REMOTE-CONTROL.md`. List unavailable or failed checks explicitly. Neither counts as a pass.

## 10. Definition of done

- All seven tools work against a real authenticated compatible agent, with correct target and profile on at least two representative TV clients.
- Explicit remote play can cold-launch Media Hub on the actual supported physical TV without keeping the normal UI/player resident; other apps remain usable. No unapproved permission workaround.
- Actual player outcomes, stale/offline state and errors are distinguishable; retries do not start duplicate leases or replay expired commands.
- Remote search and control preserve parental, account, portal and profile isolation, existing playback checkpoints and A5.7 responsiveness.
- Existing browser, TV and server regression suites pass. Documentation describes enablement, credentials, security boundary, resource measurements, troubleshooting, revocation and supported availability limits.
- Feature stays off by default. No unrelated feature work, separate always-on infrastructure or new release until qualified.
