# verification — P0 and production qualification

**Historical record; implementation accepted as complete by the owner.** Individual remaining device lifecycle and soak checks are qualification follow-ups, not release blockers. Baseline plan revision `5225965fb50c6ceecd96c8e178b61c0c06bb9379` (server/TV v0.1.6). See [implementation plan](REMOTE-CONTROL-DESIGN.md#a56-1--background-service-feasibility-first-gate).

The debug-only spike uses the existing OkHttp dependency, a dedicated `:remote` Kotlin foreground service, private Messenger IPC, and the existing generated `media/sample.mp4` test asset in a minimal main-process Media3 activity. It is not the production MCP server, broker, UI, or player integration. The release source set and normal server are unchanged. It uses no real accounts or media.

## P0 design and limitations

- Explicit opt-in via the separate debug launcher activity. The service uses a WSS bearer token issued by a disposable local fixture and a manually checked SHA-256 fingerprint of its leaf certificate, plus normal hostname verification. Credentials are held only in memory; no persistent grants or secrets. Stop the listener when finished.
- Test `specialUse` foreground-service type on API 34+ for this debug-only use case: user-enabled, persistent reception of authenticated local TV playback commands when the UI is closed. The subtype is declared in the debug manifest. We do not add an unused network-changing permission merely to meet the `connectedDevice` prerequisite. This is a proposed platform classification, not Play approval or proof that a production service type is acceptable. Review the actual hardware and production distribution requirements at P0. See [Android service types](https://developer.android.com/develop/background-work/services/fgs/service-types).
- API 29+ requires the user-granted overlay permission for this spike's attempted automatic activity launch; no overlay is drawn. If unavailable, stop and record the limitation. Android's actual [background activity launch policy](https://developer.android.com/guide/components/activities/secure-bal) and OEM behavior still apply. A successful startActivity call is not a successful play.
- ACK alone cannot launch anything. The fixture authorizes execution separately; the TV uses monotonic expiry, deduplication and one-time same-UID IPC claim. The private clip activity reports success only when the actual player is playing and progression reaches one second. No arbitrary commands or URLs. Close the clip activity before another play test.
- This isolated prototype is single-TV, manual start only; service process death, force-stop and reboot require fresh opt-in. Boot restore and persistent secure provisioning are not implemented here. If the owner requires reboot reachability, verify a compliant boot path before passing P0. No production agent/authentication mode or protocol revision is qualified yet; record the intended real agent and its supported transport/authentication in the gate record.

## Local fixture tests

Install [uv](https://docs.astral.sh/uv/getting-started/installation/) and OpenSSL. Both P0 scripts declare Python 3.12+ and the pinned `websockets==16.0` dependency inline; `uv run --script` creates isolated environments automatically, without modifying the reference client's lockfile.

```sh
make test-p0
# Or directly:
uv run --script scripts/test-a56-p0-fixture.py -v
```

December 15, 2026: five tests passed on Python 3.13 / websockets 16.0, using exact Git blob copies (fixture `e8de6039bc3accd85be37d69968581528bf161b2`, tests `0311c76b9fda59824feb9399b39c228de0c87f0c`). Covers WSS authorization/path refusal, registration requirement, ACK before execution, ACK-only and missing-ACK rejection. This verifies the Python fixture, not Android behavior or production MCP.

## Build and install the debug APK

Use the existing [Android prerequisites](../ANDROID-TV.md#build-and-install). Use a debug-signed installation on a test TV; do not uninstall an existing production app without backing up its data and accepting the consequences.

```sh
git switch a5.6
git pull --ff-only
git rev-parse HEAD
make apk-dev
apps/android-tv/gradlew -p apps/android-tv :app:testDebugUnitTest :app:lintDebug
make apk-install DEVICE_ID=TV_IP:DEBUG_PORT
```

The owner built and installed the debug APK for physical testing. Separate lint and full repository regression output have not been supplied; rerun these before release qualification.

## Start the disposable WSS fixture

Use a trusted private LAN only. If running WSL, ensure the TV can reach the host IP and port; do not publish the port on the Internet. The certificate SAN must match the actual endpoint IP or DNS name used on the TV. Keep the key outside the repository and restrict its permissions.

```sh
umask 077
P0_DIR=$(mktemp -d)
LAN_IP=192.168.1.10   # replace with the reachable host IPv4
openssl req -x509 -newkey rsa:2048 -nodes -days 2 \
  -subj "/CN=$LAN_IP" -addext "subjectAltName=IP:$LAN_IP" \
  -keyout "$P0_DIR/key.pem" -out "$P0_DIR/cert.pem"
uv run --script scripts/a56-p0-fixture.py --bind "$LAN_IP" \
  --cert "$P0_DIR/cert.pem" --key "$P0_DIR/key.pem"
```

For optional P0 retesting only, launch the debug setup activity explicitly using `adb -s TV_IP:DEBUG_PORT shell am start -n top.aalay.mediahub/.P0RemoteSetup`. The P0 fixture no longer has a TV launcher entry; the normal Media Hub UI is the only launcher activity. Enter the WSS endpoint, the displayed one-time fixture bearer token and certificate fingerprint directly on the TV. Do not pass the token as an ADB command argument or save it in logs. Select **Open background launch permission settings** and grant the app permission if the TV offers it. Return to setup and select **Start fixture listener**. Wait for "TV registered" on the fixture console. Only then select **Exit setup**.

## Physical gate checklist

Use `adb -s TV_IP:DEBUG_PORT` in place of `adb` when multiple devices are connected.

```sh
adb shell getprop ro.product.model
adb shell getprop ro.build.version.sdk
adb shell getprop ro.build.fingerprint
adb shell pidof top.aalay.mediahub
adb shell pidof top.aalay.mediahub:remote
adb shell dumpsys meminfo top.aalay.mediahub:remote
adb shell dumpsys meminfo top.aalay.mediahub
adb shell dumpsys procstats --hours 24
adb shell dumpsys power
adb shell dumpsys audio
adb shell top -b -n 1
adb logcat -s MediaHubP0
```

1. Before enabling, record baseline memory and CPU. After enabling, verify the remote PID exists and the foreground service is visible in system service/task-manager diagnostics. It must not start a player or WebView.
2. Exit setup with Back and use another app. Enter `ack-only` at the fixture console. Verify no activity opens, no decoder/audio focus is acquired, and no playback occurs. Wait at least 45 seconds before another command.
3. Reclaim the main process while preserving the remote service. With UI closed, try `adb shell am kill top.aalay.mediahub` (this may not reclaim a cached process on every device). Verify the main PID is absent and the same remote PID remains. **Do not use force-stop for this check.** If the main process remains, for the debug APK only use `adb shell run-as top.aalay.mediahub kill -9 MAIN_PID` after confirming the exact main PID and leaving the UI. Verify the main PID is absent and remote PID unchanged. This simulates main-process death, not natural memory-pressure reclamation; do not count a warm start as cold.
4. With another app visible, type `play` at the fixture console. Verify that the synthetic clip actually appears and progresses, the main PID is new, the remote PID is unchanged, and the console says `Result: succeeded observed_progression`. Measure elapsed launch time separately from time to playing.
5. Close the clip with Back. Repeat with the main process cached and with the UI already visible. Revoke the overlay permission where possible; ensure the fixture reports a failure or unknown outcome, never success, and no unexpected launch.
6. Disconnect and restore TV networking. Verify registration returns without replay. Stop the service in setup (or the foreground notification) and verify WSS disconnects. Test force-stop/reboot: the spike deliberately remains disabled until explicit restart; record the limitations.
7. While idle, use Netflix/SmartTube or another normal app; record PSS (service and total), average CPU, no decoder/audio focus and no continuous wake locks. Measure over a representative interval and run a 24-hour soak where practical. Compare with the disabled baseline and [proposed targets](REMOTE-CONTROL-DESIGN.md#a56-8--verification).

Stop the listener and type `quit` in the fixture console. Remove the disposable TLS directory and revoke the debug app's overlay permission when finished.

## Owner acceptance (2026-12-15)

- Local Python reference tests: 31/31 passed in 5.137 s. P0 fixture tests via uv: 5/5 passed in 2.919 s.
- WSL mirrored networking: the owner established authenticated WSS registration after configuring inbound connectivity; Windows NAT port forwarding is not needed in mirrored mode. Use the reachable LAN IP in the certificate SAN and endpoint.
- Owner confirmed background playback and Wi-Fi disconnect/reconnect followed by successful play. Main-process death was simulated using debug `run-as`; ADB confirmed the main PID absent and the remote process still present (PID 28958). The owner subsequently confirmed all physical checks verified.
- Remote process PSS while fixture played: 39,777 KiB (38.85 MiB); after player exit: 39,746 KiB (38.81 MiB). Both snapshots reported zero activities, views, WebViews and graphics memory. The owner explicitly approved raising the idle service target from 30 MB to **50 MiB** (51,200 KiB); both measurements are below that threshold. These two snapshots alone do not establish long-term stability.
- Remaining raw evidence (device model/API/firmware, CPU, soak duration, permission-denial logs and exact timings) was not supplied separately. Treat the physical gate as owner-verified, not independently measured by the implementation environment. Repeat quantitative qualification at P6.
- Production foreground-service classification, boot restoration and real MCP agent/transport/authentication compatibility remain implementation decisions. The debug spike is not a production service. Confirm the real agent and authentication mode before designing P1 credentials.

## Gate record

| Check | Result |
| --- | --- |
| Fixture WSS tests | PASS (5/5 via uv, owner output) |
| Android debug build / lint | Build/install owner-verified; separate lint output not supplied |
| Device model, API, firmware, actual FGS eligibility | Debug service working on owner's TV; exact model/API/firmware not supplied |
| Authenticated registration and ACK-only negative test | Owner-verified |
| Cold process death and actual clip playback | Owner-verified; simulated process death with remote PID preserved |
| Warm launch, denied permission, network loss and disable | Owner-verified; reconnect and play explicitly confirmed |
| Memory / CPU / audio focus / wake locks / other-app usability | Owner-verified; idle PSS 38.81 MiB, accepted target 50 MiB; other raw metrics not supplied |
| Boot behavior and production permission/distribution decision | Debug manual-restart limitation remains; production decision pending |
| Real agent, version, MCP revision and authentication compatibility | Pending |
| P0 physical gate | PASS — owner accepted |
| P1–P6 | Production code on a5.6; qualification pending |

P0 physical acceptance does not constitute A5.6 production acceptance. Proceed to P1 after confirming the agent/authentication choice; retain the production security, permissions, and P6 regression/soak gates.

## P1 implementation progress

Added the additive v22 credential storage migration and library-level isolation, rotation and revocation tests. Remote routes are not yet implemented or enabled. Automated tests are pending execution; no new manual or production acceptance is claimed. P1 remains incomplete.

## P2 broker foundation

Added a bounded in-memory command ledger, scope replacement, separate ACK/execute transitions, monotonic timeouts, immutable outcomes, agent-owned status and queue backpressure. Added unit tests for lost ACK, unknown outcomes, duplicate keys, socket replacement and revocation. The transport authorization and asynchronous intent reservation remain to be integrated; neither remote route nor playback dispatch is enabled. Tests deferred by owner until end of implementation.

## P4 cache resolver progress

Added the title-only SQLite trigram candidate index, bounded ranked title search with current profile/locked visibility, and canonical next-episode selection independent of Watch Next membership. Unit tests cover documented speech/typo examples, ambiguity before result limits, exclusions and catalog index updates. Scope-bound opaque IDs, episode pagination, search freshness and integration remain pending. Accent folding currently covers common Latin characters; phonetic matching is English-oriented. Benchmark and automated qualification deferred.

## P1 transport progress

Added disabled-by-default configuration, exact Host/origin checks, native bearer enrollment/rotation/revocation, persistent device presence, local operator administration and authenticated WSS registration with scoped ownership and heartbeat. Profile and portal changes invalidate existing scopes; portal revisions prevent switching back from reviving stale scopes. The WSS command dispatch and MCP adapter still require integration. No tests executed at this stage by request.

## P2/P4 server integration progress

WSS dispatch now separates receipt and execution approval, revalidates current device, agent, profile, portal revision and selected media, and checks observed player outcomes. Remote playback starts use the existing lease endpoint with a reserved request key and repeated authorization under the provider lock; no raw URLs are sent by the remote protocol. Added scope-bound encrypted selection IDs, cache-only episode pagination, freshness and revalidation of next-episode selection. Native delivery and MCP request handling remain pending. Tests deferred.

## P5 MCP adapter progress

Added authenticated, stateless Streamable HTTP at /mcp with the 2025-11-25 initialization contract, bounded bodies and request rate, strict tool arguments, seven tool schemas and scoped dispatch/status. The implementation is a narrow Axum adapter using existing dependencies rather than a newly pinned Rust MCP SDK; SDK/client interoperability still needs qualification. OAuth is intentionally not claimed. No tests have been executed. Native service delivery remains to be integrated before the milestone can be accepted.

## P3 native service progress

Added production non-exported :remote foreground listener, Keystore/AtomicFile credential persistence, explicit specialUse subtype, normal TLS trust, jittered reconnect, boot opt-in, bounded protocol validation and same-UID Messenger delivery. No WebView or player is referenced by the service. Host/UI integration and device qualification are still pending; physical foreground-service classification and platform/OEM behavior require acceptance.

Integrated the production listener with the existing TV activity and native server bridge. Native enrollment sends credentials directly to the private service over Messenger, generic UI HTTP cannot retrieve remote device secrets, and remote playback lease keys require an active private approval. Lifecycle and renderer resets clear host readiness; remote launches carry only an opaque request reference. Shared React command delivery and settings remain to be completed.

## Production qualification handoff — P1–P6

The native listener, private IPC, scoped broker, cache-only search, seven MCP tools, shared player adapter, TV settings and mockup are connected. Both server flags and the per-TV setting default to disabled. Local regression and targeted interoperability now pass; remaining acceptance gates are listed below. No release or merge is part of this milestone.

### Automated checks

| Check | Result |
| --- | --- |
| P0 reference evidence | Owner accepted; retained above |
| Rust backend, credential migrations, broker, title and next-episode tests | PASS in `make regression` |
| Production two-TV MCP/socket integration | PASS in `make regression` and `make test-remote` |
| Kotlin protocol tests, Android build and lint | PASS in `make regression` |
| Shared UI and production browser regression | PASS: 88 shared UI, 20 Chromium and 18 Firefox tests |
| Mockup UI suite | PASS earlier: build and 23 Playwright tests, including TV name settings at both TV resolutions |
| Native dotenv, Podman and Python regression | PASS: dotenv in `make regression`; Podman smoke and 31 Python tests |
| Docker smoke | Not run; Docker is not installed |
| Real Codex MCP interoperability | PASS: discovery, cached search, one physical play with observed progression, pause and resume; broader user workflows remain untested |
| Physical startup and command latency | Partial: one cold UI launch took 3,023 ms; sanitized logs measured about 7.1 seconds from approved play execution to observed playback progression. Single samples do not establish p95 latency. |
| Physical production lifecycle and 50 MiB PSS target | Partial: prior 81-minute idle run is below 24-hour target; regular logout and revocation cleanup on the existing physical enrollment remain unverified. Synthetic password-session logout now verifies server-side enrollment revocation. |

The production integration harness uses synthetic loopback credentials, mocked portal and simulated devices; it is not a physical playback test. GitHub Actions remains unrun because pushing to the branch was rejected by automatic approval review.

```sh
git switch a5.6
git pull --ff-only
make regression
make test-python
make test-remote
npm --prefix mockup ci
npm --prefix mockup run build
CI=1 npm --prefix mockup test
bash scripts/container-smoke.sh docker
bash scripts/container-smoke.sh podman
```

### Deployment and operator administration

For day-to-day setup and client configuration, see the [MCP bearer authentication quick start](../MCP-USAGE.md).

Use an existing authenticated TV connection over trusted HTTPS. Keep the server bound to loopback or a private container network behind a trusted TLS reverse proxy. Preserve the public Host authority (including non-default port), pass Authorization without logging it, and forward WebSocket upgrades to `/api/v1/remote/ws`. Forward `/mcp` with its original request headers; do not enable CORS or inject Origin. Never expose the cleartext server port directly. Do not disable TLS certificate validation. The simulated test alone uses cleartext loopback.

Set the following in the native/Compose environment; leave both false until wanted.

```dotenv
MEDIA_HUB_REMOTE_ENABLED=true
MEDIA_HUB_MCP_ENABLED=false
MEDIA_HUB_REMOTE_HOST=iptv.aalay.top
```

The exact host must match the public HTTPS authority. Create an agent before enabling MCP. Run operator administration with the same private config and persistent database as the server:

```sh
umask 077
CONFIG="$HOME/.config/media-hub/server.json"
printf '%s\n' '{"action":"create_agent","label":"Home agent"}' |
  cargo run --locked -p media-hub-server -- --remote-admin "$CONFIG" > agent.json
printf '%s\n' '{"action":"list"}' |
  cargo run --locked -p media-hub-server -- --remote-admin "$CONFIG"
```

Use `docker compose exec -T media-hub media-hub-server --remote-admin /var/lib/media-hub/server.json` or `podman compose exec -T media-hub media-hub-server --remote-admin /var/lib/media-hub/server.json` instead of Cargo for a running container. The same JSON operations are accepted on stdin. Use the normal persistent state volume; no privileged container, host networking or extra service is required. Never put tokens in command-line arguments, logs, screenshots, commits or shell history. Store the returned agent token in the MCP client's secret store; protect/remove the temporary private JSON file.

On Android TV, open Settings → Remote control. Set a name and enable. Grant background launch permission using the system settings if needed. Reboot startup is a separate opt-in. List device IDs and profile IDs using the operator command, then send JSON using the same stdin procedure:

```json
{"action":"grant","agent":"AGENT_ID","device":"DEVICE_ID","profile":1,"play":true,"control":true}
```

Set `MEDIA_HUB_MCP_ENABLED=true` and restart. Agent endpoint is `https://iptv.aalay.top/mcp`. Configure HTTP bearer authorization with the agent secret. The narrow stateless Streamable HTTP adapter uses MCP revision 2025-11-25, JSON responses, `Accept: application/json, text/event-stream`, `Content-Type: application/json` and `MCP-Protocol-Version: 2025-11-25` after initialization. It deliberately has no OAuth or maintained MCP SDK dependency. Public Codex CLI compatibility for discovery, search, play, pause and resume passed; other assistant clients remain untested.

Use `rotate_agent`, `revoke_agent`, `revoke_device` or `remove_grant` with the corresponding IDs and profile on stdin. Device credential rotation and revocation are available in TV settings. A local disable while disconnected may require server-side revocation; use the listed device ID. Scope changes and reconnects invalidate old selection IDs. Inspect status through `list_clients`, `get_playback_status`, `get_command_status`, operator list, foreground notification and Android system diagnostics; do not enable credential/body logging.

### Manual acceptance — all seven tools

1. With flags disabled, verify remote routes are unavailable and the ordinary browser/TV continue to work. Enable as above. With two TVs and distinct agent grants, verify `list_clients` shows only authorized devices, correct online status and scope; reject missing/invalid/device/client tokens at MCP and agent tokens at WSS, wrong Host/Origin, revoked credentials and cross-profile access.
2. Populate normal catalog caches. Use `search_media` with client_id, scope_id and query; try exact, speech-like typo, ambiguous titles, year/kind filter, hidden/adult titles and empty cache. Verify no provider calls during search. For a series, search its series_id and page episodes via cursor. Confirm opaque IDs and no stream URLs.
3. Use `play_media` with client_id, scope_id, media_id, media_type (movie/episode), start and a new idempotency_key. Poll `get_command_status` using the returned request_id. Success requires actual progression. Retry the same key and verify one execution; changed arguments must conflict. Verify normal progress/checkpoints, stream-limit enforcement and cleanup.
4. Use `play_next_episode` with series_id, target and idempotency_key. Test resume, next unwatched, caught-up, incomplete cache and profile change before approval.
5. Use `get_playback_status` to obtain fresh playback_generation, then `control_playback` for pause, resume, mute, unmute, seek (position_ms), and stop with distinct keys. Verify actual state and released lease after stop. Reject stale generation, invalid positions and attempts to control another app. No control or read may launch the UI.
6. Verify `get_command_status` from another agent fails; ACK without execute never plays. Disconnect/reconnect before ACK, after ACK and while executing; no replay or false success. Unknown outcomes require inspecting actual playback rather than automatic retry. Verify server restart, device rotation, agent revoke, portal switch and profile switch reject stale scopes.
7. Repeat play with main activity visible, cached, and genuinely absent while :remote remains. Revoke background launch permission, confirm failure rather than false success; grant and try again. Test notification disable, explicit disable, optional reboot startup, force-stop (no promised resurrection), network loss, normal logout and credential rotation. Check operation while another TV and ordinary browser use the same portal.
8. Run the production listener idle while using another app. Record main/remote PID, PSS, CPU, audio focus, wake locks, decoder usage, cold launch and command latencies, and 24-hour soak. Compare with P0 and disabled baseline. Target idle remote PSS **≤50 MiB**. Commands:

```sh
adb shell pidof top.aalay.mediahub
adb shell pidof top.aalay.mediahub:remote
adb shell dumpsys meminfo top.aalay.mediahub:remote
adb shell dumpsys procstats --hours 24
adb shell dumpsys power
adb shell dumpsys audio
adb shell top -b -n 1
```

Keep the debug-only P0 fixture until equivalent production tests pass and the production listener is physically accepted. Preserve its recorded evidence when removing the fixture. Current limitations include English-oriented phonetic matching and common Latin accent folding, unverified cache benchmark, platform/OEM background launch and specialUse foreground-service eligibility, and real-agent MCP compatibility. Production verification and approval remain pending.


## Production manual verification — December 15, 2026

Owner-reported results, before the accumulated follow-up fixes (baseline branch HEAD `46e1af89`):

| Area | Result |
| --- | --- |
| Android TV build, install and normal UI | PASS |
| Enrollment, agent provisioning, profile-specific authorization, MCP bearer auth via loopback, all seven tools, TV discovery | PASS |
| Movie search (12B), play, status, pause, resume, mute, unmute, seek and stop | PASS |
| Background playback and cold main-process launch with listener retained | PASS |
| Series search (Ayyanar Thunai), play next episode | PASS |
| Wi-Fi disconnect/reconnect, missing/invalid bearer rejection, profile isolation, stale scope rejection, reboot startup | PASS |
| Production remote process memory snapshot | PASS: 31,790 KiB PSS (31.04 MiB), 16 MiB swap PSS; no activities, views, WebViews or graphics memory. 50 MiB idle limit met. |
| Disable and re-enable | FAIL on baseline: stale enabled/connected status and encrypted credentials remained with no remote PID and a retained service binding. Fix committed; physical retest pending. |
| Settings appearance and D-pad focus | FAIL on baseline; fixes committed; physical retest pending. |
| Public HTTPS MCP | FAIL on baseline: HTTP/2 PROTOCOL_ERROR and HTTP/1.1 reset; direct loopback MCP with the public Host succeeds. Proxy investigation pending; see MCP usage documentation. |

Long-term memory soak, remaining security/credential lifecycle, command status/idempotency, search edge cases, real assistant interoperability and full automated regression/CI remain unverified. No owner approval for release or merge.

### Follow-up fixes (partially qualified)

The TV now requests local disable through a private explicit service start, independent of a live Binder. The service closes command delivery, erases its encrypted credential, then attempts server revocation. Unconfirmed revocation device IDs are retained in the secret-free status and remain visible after re-enrollment; a 401 is not confirmation because rotation may have replaced the token. An administrator must confirm or revoke those old IDs; the local notice does not automatically clear after manual revocation. Re-enrollment uses a new device ID and requires new agent grants. The settings and mockup use consistent compact settings rows and focusable, guarded buttons during asynchronous actions. Removed redundant Rust imports/field and test-only broker helpers: production authorization is rechecked before dispatch and ACK; already-approved effects cannot always be undone. Added native status reconciliation, asynchronous focus, revocation-before-ACK and self-revocation/re-enrollment regression cases. These tests are committed but not executed in the GitHub editing environment.

### Retest disable/re-enable

Build and install in place from a5.6, without uninstalling or clearing data:

```sh
git switch a5.6
git pull --ff-only
make apk-dev
make apk-install
```

Open Settings → Remote control, focus Disable and press Center. After completion, the same button should become Enable remote control and retain focus. Check:

```sh
adb shell run-as top.aalay.mediahub cat files/remote-control-status-v1.json
adb shell run-as top.aalay.mediahub ls -l files/remote-control-v1.enc
adb shell pidof top.aalay.mediahub:remote
adb shell dumpsys activity services top.aalay.mediahub
```

Expect enabled/connected false, no encrypted credential file, no retained host binding to RemoteService, and no connected listener. A process can remain cached after its service stops. Confirm the old device disappears from authorized server discovery after successful revocation; if offline, record its pending revocation ID and use operator revocation after restoring connectivity. Never log credential contents. Repeat with the listener unavailable, then re-enroll, grant the new device and verify fresh discovery/commands. No data reset is needed. Record each result independently before progressing.


### Owner retest after follow-up fixes — December 15, 2026

Owner installed the follow-up build and reported the following results. This record supplements the baseline results above; it does not imply full milestone acceptance.

| Check | Result |
| --- | --- |
| Disable, re-enable and re-enrollment | PASS for the normal UI workflow. A fresh device ID was issued, discovery was empty until a new grant was applied, and the existing agent could discover the TV after authorization. Raw post-disable service/credential diagnostics were not captured. |
| Manual revocation of a previous device | PASS: operator revocation verified, followed by a fresh grant and discovery of the current registration. |
| Automatic server-side revocation | Historical physical retest required manual removal and left a stale local pending notice. The current synthetic integration verifies owner-session logout closes the active socket, removes the enrollment from the active server list and rejects its old credential. Physical status cleanup on the existing enrollment remains unverified. |
| Disable with Wi-Fi disconnected | Deferred by owner as non-blocking: Settings was unavailable without Wi-Fi, so the actual offline disable operation was not exercised. |
| Device credential rotation | PASS: same device ID, online Tamil profile, existing agent grant retained in discovery. Old credential rejection and focus retention not separately confirmed. |
| Backend restart | PASS: owner confirmed automatic reconnection. |
| Remote control settings layout | Historical failure: owner reported the first redesign remained poor. The later labeled-field redesign passed shared UI and mockup checks, async D-pad focus retention and the physical 1920×1080 retest below. |
| HTTPS via Nginx | PASS for TLS, authentication and authenticated discovery in the later retest below. The earlier resets were caused by Maestro Ban Shield blocking curl user agents; they were not attributed to Media Hub. |

Remaining acceptance at that retest: search typos/ambiguity/filters/visibility and episode edge cases; command status, idempotency and observed outcomes; remaining physical security/lifecycle cases; background permission denial; quantitative idle CPU/memory soak (50 MiB target); real MCP assistant interoperability; full automated regression, container smoke tests and CI. Later local evidence is recorded below. The previously recorded production memory snapshot meets the target but is not a soak. No merge or release approval.

## HTTPS MCP retest — December 15, 2026

The earlier reset diagnosis is superseded. Through Nginx, the public endpoint presented a valid TLS certificate; unauthenticated MCP requests returned HTTP 401; and an authenticated client completed discovery. The resets came from Maestro Ban Shield blocking curl user agents, not from Media Hub. When using curl for further checks, set `User-Agent: MediaHub-Test/1.0` and send `MCP-Protocol-Version: 2025-11-25`. The permanent Maestro policy change is outside A5.6. The owner identified `https://iptv.aalay.top/mcp` as the public endpoint. The first Codex CLI Streamable HTTP playback attempt returned `unknown` and was not retried; the subsequent instrumented retest and successful play/controls are recorded below. Temporary test agents were revoked after each check. No token values were logged.

## Local automated follow-up — December 15, 2026

After the settings revision and synthetic fixture correction, local checks produced these results:

| Check | Result |
| --- | --- |
| `make regression` | PASS on the latest rerun after the credential-type and agent-rotation test changes: all 12 stages, including Rust backend, FFmpeg integration, server build, native dotenv, A5.6 remote integration, P0 fixture, 88 shared UI tests, 20 production Chromium tests, 18 production Firefox tests, Android debug APK, unit tests and lint. |
| `make test-python` | PASS: 31 tests. |
| `make test-remote` | PASS: default-config server returns 404 for MCP and remote WebSocket routes; enabled two-TV integration covers agent credential rotation (old token rejected, rotated token initializes), agent revocation, missing/invalid credentials, wrong Host and Origin (401/403), rejection of a TV credential at MCP and an agent credential at WSS, grant removal and cross-agent isolation, wrong-scope rejection, no live-channel search, three-page episode lookup, cache-only MCP search, actual normal playback lease creation after approval, progress checkpoint persistence, stop cleanup, idempotent retry and changed-intent conflict, stale generation, observed outcomes, disconnect during execution with `unknown` status and no reconnect replay, old-device-token rejection after rotation, agent revocation, and device self-revocation/re-enrollment. The test MCP clients close their asyncio event loops cleanly. Operator revocation of a connected device closes its active socket within seven seconds and rejects its old credential on reconnect. A simulated TV without `background_launch` reports `launch_blocked`; command status remains failed and playback remains idle. Successful playback fixtures advertise the capability. |
| Official Python MCP SDK interoperability | PASS locally with `mcp==2.3.0`: bearer-authenticated Streamable HTTP initialization negotiated `2025-11-25`, tool discovery and tool calls for search, playback, controls and status succeeded against the isolated integration server. This uses simulated TVs and does not verify the public Nginx endpoint or an assistant deployment. |
| MCP-to-simulated-TV command dispatch latency | PASS locally over loopback: the latest remote integration run measured 8 commands, median 9.4 ms and maximum 18.4 ms from the first SDK tool request to simulated TV WebSocket receipt, excluding the idempotent retry. This excludes public-network and physical-device delay; one physical approval-to-progress measurement is recorded below, but there is no physical p95. |
| Remote search and next-episode policy | PASS: library tests assert normalized exact, typo, phonetic and accent-folded matching; ambiguous matches; year/kind filters; profile and hidden-category visibility; no live/adult channel results from the remote catalog; cached title-index updates; and next episode across seasons, resume, caught-up, newly incomplete catalog, and inaccessible series. |
| Mockup `npm ci`, build and full Playwright suite | PASS: 23 tests, including the labeled TV name field, visible focus ring and save-button alignment at 1280×720 and 1920×1080. |
| Targeted shared UI and mockup remote settings tests | PASS, including async D-pad focus retention, field focus ring and aligned name controls at 1280×720 and 1920×1080 browser viewports. |
| Physical TV name field retest | PASS: the input and Save name action are grouped, aligned and dark themed on the 1920×1080 Chromecast screen; no TV name or remote setting was changed. Debug APK rebuilt and installed with the designated `DEVICE_ID` make targets. |
| `bash scripts/container-smoke.sh podman` | PASS: Podman Compose deployment smoke. Podman emitted its expected warning that OCI image format ignores the Containerfile healthcheck. |
| `bash scripts/container-smoke.sh docker` | Not run: Docker is not installed in this environment. |

The earlier fixture failure was test data missing required redacted Stalker identity fields; the integration fixture now includes them and passes. The connected-device operator-revocation scenario was added later and `make test-remote` passed again. GitHub Actions has not been run for these local commits. The push to the existing `a5.6` branch required to trigger it was rejected by automatic approval review because the destination and source export were not established. A long idle soak, remaining physical lifecycle/security cases and an assistant workflow through public HTTPS remain unverified.

The later read-only Chromecast sample reported 33,569 KiB PSS and 0.0% CPU for `top.aalay.mediahub:remote`; notification permission was granted. The main Media Hub process still held audio focus and the system reported an `AudioMix` wake lock, so this was not an idle-device sample and does not count as a soak. No playback was stopped for this measurement.

A separate launcher-idle sample after the settings review took three measurements one minute apart. Remote service PSS was 41,138, 41,136, then 41,102 KiB; `top` reported 0.0% CPU each time. The final main-process PSS was 97,968 KiB (swap PSS 44,493 KiB). The audio focus stack was empty and `dumpsys power` showed no Media Hub wake lock; the only listed wake lock was the Google TV ambient display’s system screen-bright lock. This short sample is below the 50 MiB remote-process threshold, but it is not the requested 24-hour soak or cold-launch/command latency measurement.

A follow-up read-only launcher-idle sample on the same Chromecast reported remote-service PSS of 34,974, 34,982, and 33,206 KiB one minute apart; `top` showed 0.0% CPU at all three samples. The audio-focus stack was empty and `dumpsys power` reported zero wake locks. The secret-free status file reported the listener enabled and connected, with background launch and boot enabled. The encrypted credential file was present. One older device revocation remained pending; no credential or setting was changed. This is another short stability sample, not a 24-hour soak.

## Idle soak — 81-minute clean logged run; 24-hour soak deferred

The first read-only monitor started at 2026-12-15 21:02 UTC and was interrupted when the updated TV name field APK was installed. It reached sample 31, but does not count as the required 24-hour run. It reported remote PSS between 35,706 and 38,835 KiB through sample 28 and average `top` CPU of 0.58% main / 0.30% remote over 27 minutes. Audio focus was empty at each five-minute check. Most wake-lock samples were zero; the two nonzero samples were attributed to Google TV DreamX ambient display at sample 11 and were not fully attributed at sample 16. `media.resource_manager` reported no active codec client at the sample check. The Android image has no `dumpsys media.codec` service, so decoder use is checked through resource-manager state.

The 1,440-sample monitor started at 2026-12-15 21:55:40 UTC on the updated APK and designated Chromecast. It continued beyond sample 37 (sample 47 was recorded at 22:41:41 UTC), but a second monitor later truncated the shared log. Because samples were lost, this run does not count as the required soak. Through sample 37, remote PSS ranged from 34,378 to 35,352 KiB; the latest per-minute average CPU was 0.57% main and 0.27% remote. Audio focus was empty at each recorded five-minute check, active media-resource clients were zero at the checks, and wake-lock observations were zero except for two samples attributed to the Google TV DreamX system display.

A short read-only monitor started at 2026-12-15 22:32:49 UTC but was stopped after six samples because its output was not being saved to the evidence log; it does not count. The clean logged run started at 22:43:03 UTC and reached at least sample 17 (22:59:05 UTC) before it was stopped for the public playback test; it does not count as a 24-hour soak. Its log is `/tmp/mediahub-a56-idle-soak-final-20261215.log`.

After returning the TV to its launcher and confirming empty audio focus and zero active media clients, the read-only monitor started at 2026-12-15 23:07:11 UTC, capturing output to `/tmp/mediahub-a56-idle-soak-final-20261215-run2.log`. Every ADB call is pinned to the designated serial. It sampled both app processes' PSS and `top` CPU once per minute, current audio focus, wake-lock count and redacted listener status every five minutes, and active media-resource clients every 15 minutes. It recorded cumulative process CPU time to calculate per-minute average utilization as well as instantaneous `top` readings. Sample 1 completed at 23:07:13 UTC: main PSS 97,248 KiB, remote PSS 34,951 KiB, audio focus empty, one wake-lock observation, listener enabled and connected, background launch and boot enabled, and zero active media-resource clients.

At sample 16 (23:22:13 UTC), the remote process PSS was 34,885 KiB, average CPU since the prior minute was 0.25%, audio focus was empty, and there were no active media-resource clients. A read-only power dump attributed the single wake lock to `com.google.android.apps.mediashell` (`chromecast:kernelAwakeFromRecentMdns`, UID 10044), not Media Hub. The listener remained enabled and connected.

The first hour completed at sample 61 (2026-12-16 00:07:13 UTC) with one record per minute and no monitor errors or process restarts. Across the 60 samples with CPU deltas, main-process PSS ranged from 91.9 to 95.3 MiB (mean 94.4 MiB), remote-service PSS ranged from 33.3 to 34.1 MiB (mean 33.9 MiB), and mean CPU was 0.62% main / 0.26% remote. The periodic check at sample 61 reported empty audio focus, zero wake locks and media clients, and an enabled, connected listener.

At the owner's request to finish without waiting a day, the monitor was stopped after sample 82 (2026-12-16 00:28:14 UTC), 81 minutes after start. The log contains 82 consecutive samples with no monitor errors or process restarts. This short soak is interim evidence only and does not satisfy the 24-hour soak requirement; the longer run is deferred to avoid holding up completion.

## Physical settings retest — December 15, 2026

Installed the debug APK with `DEVICE_ID=adb-0C101HFDD19R4V-f9ckMC._adb-tls-connect._tcp make apk-dev` and `DEVICE_ID=adb-0C101HFDD19R4V-f9ckMC._adb-tls-connect._tcp make apk-install`, preserving the existing app data. On the Chromecast (Android 14 / API 34, 1920×1080 display override), the Remote control screen showed the name input and Save name action together in one aligned control group, consistent with the other row actions. The field has a dark surface, rounded outline and visible text. The collapsed “Show device IDs” disclosure remained below the visible rows; no identifier was exposed in the collapsed view. No name, credential, profile, permission, or remote-control setting was changed during this review.

The labeled field with a darker inset surface and focus ring passed shared UI and mockup checks at 1280×720 and 1920×1080. It was rebuilt and installed with the designated `DEVICE_ID` make targets, then visually checked on the 1920×1080 Chromecast. The editor label, saved name, and Save name action aligned as intended. D-pad focus retention through asynchronous settings operations remains covered by the shared UI test.

During screen navigation, a home media card was opened unintentionally. The player showed “Opening stream” and `0:00 / 0:00`; Back returned to Home, then `KEYCODE_MEDIA_STOP` was sent. A subsequent audio dump showed an empty focus stack, and the resource-manager log showed the playback resources removed. No TV name, profile, credential, grant or remote setting was changed. No playback progress or completion was observed; the open may have added a recent-history event.

This closes the reported settings layout and focus issue. Normal logout and credential-revocation lifecycle cases remain separate checks.

## Physical force-stop and cold-launch retest — December 15, 2026

On the same Chromecast, with remote control already enabled, connected and idle, `adb -s adb-0C101HFDD19R4V-f9ckMC._adb-tls-connect._tcp shell am force-stop top.aalay.mediahub` left no `:remote` process after five seconds. Explicitly starting `TvActivity` with `adb -s adb-0C101HFDD19R4V-f9ckMC._adb-tls-connect._tcp shell am start -W -n top.aalay.mediahub/.TvActivity` reported `LaunchState: COLD` and `TotalTime: 3910` ms. The opted-in listener returned connected with the encrypted credential intact. After `adb -s adb-0C101HFDD19R4V-f9ckMC._adb-tls-connect._tcp shell input keyevent KEYCODE_HOME`, the remote process remained present and connected. Audio focus was empty and `dumpsys power` reported zero wake locks. No name, profile, grant, permission or remote setting was changed. This verifies force-stop does not silently resurrect the listener and a user-driven cold launch restores it below the proposed 5-second target; it does not measure remote command latency or buffering time.

The device status still reports one older device revocation pending. Automatic server-side revocation and normal logout remain unverified on physical hardware. Physical capability detection under background-launch permission denial is recorded below; actual command rejection is covered by the simulated-device integration test.

## Physical background-launch permission denial — December 16, 2026

On the designated Chromecast, a read-only check first confirmed `SYSTEM_ALERT_WINDOW: allow`. Temporarily setting this app-op to `ignore` and foregrounding the already-installed app caused the secret-free listener status to report `backgroundLaunch: false` while remaining enabled and connected. No play command was sent. Restoring the app-op to `allow`, force-stopping and explicitly cold-launching the app refreshed status to `backgroundLaunch: true`, enabled and connected; the encrypted credential remained available. The setting is restored and the original app data is intact. The automated remote integration test independently verifies that a simulated TV without this capability returns `launch_blocked` and remains idle.

## Public MCP playback trace review — December 15, 2026

At the time of the first public Codex playback failure, the designated device reported `SYSTEM_ALERT_WINDOW: allow`; the background-launch permission gate was therefore not the cause. A read-only code trace confirmed that the native host posts the approved command to the bundled UI, the remote approval is passed into the playback source, and the controller reports success only after observing at least 500 ms of playback-position progress. The server broker changes an executing request to `unknown` when its 45-second deadline expires without a result, and then prevents another command until a fresh device snapshot and cleanup. The device-side sample after that attempt had no Media Hub audio focus, media session or active codec resource. The original temporary agent was revoked after the test, so its old receipt cannot be queried; no command was replayed. Instrumented testing later identified and fixed the activity wake/resume race, as recorded in the playback retest below.

## Physical notification-permission retest — December 15, 2026

The app initially had `POST_NOTIFICATIONS` granted and its ongoing `remote_control` foreground notification present. Temporarily revoking that permission with `adb -s adb-0C101HFDD19R4V-f9ckMC._adb-tls-connect._tcp shell pm revoke top.aalay.mediahub android.permission.POST_NOTIFICATIONS` removed the notification record from `dumpsys notification`, while the remote process stayed alive and the secret-free status remained enabled and connected. Restoring the permission and bringing `TvActivity` to the foreground reposted the notification; `am start -W` reported a cold activity launch of 3,381 ms. The listener remained connected. The permission is confirmed granted, the foreground notification is present, audio focus is empty, and there are zero wake locks. Visibility in Android's separate Task Manager surface was not checked. No enrollment, grant, name, profile or boot setting changed.

## Public Codex MCP playback retest — December 15, 2026

The first test exposed two lifecycle races on the sleeping Chromecast: the display remained off, and an explicit play launch briefly paused `TvActivity` while the activity resumed. The first screen-wake adjustment woke the display but did not address the transient pause. During that pause, the service prematurely finalized an already-claimed play as `unknown`, while the host rejected delivery because `resumed` was briefly false. The fix wakes the screen only for an explicit approved remote play, permits delivery during the transient pause only when the matching one-time launch hint is present and all other readiness checks pass, and lets the claimed request await its result or normal deadline instead of converting a pause into an immediate unknown. The claim is not released or replayed.

The debug APK was rebuilt with `DEVICE_ID=adb-0C101HFDD19R4V-f9ckMC._adb-tls-connect._tcp make apk-dev` and installed with `make apk-install` for that same device. A real Codex CLI Streamable HTTP client initialized and discovered tools at the public MCP endpoint using a temporary, scoped diagnostic agent. It listed the authorized Living Room TV, searched cached movie results, and sent exactly one `play_media` call for the exact `Interstellar` (2014) result from the beginning. The command reached `succeeded`; fresh playback status moved from loading at 0 ms to playing and advanced to 3,417 ms. Sanitized Android logs confirmed delivery to the WebView, playback progression, and observed success. The interval from `Approved remote play execution received` to the `playback_progress` trace was about 7.1 seconds in this single physical sample. The same client then sent one pause and one resume: each command status was `succeeded`, playback status reported paused after pause, then playing with position advancing after resume. The activity returned to the launcher, but playback continued in the background; the subsequent cleanup is recorded below. The temporary diagnostic agent was revoked; the existing agent, TV, profile, portal, settings and media data were retained. No token was logged. This resolves former issue A5.6-K01.

## Post-interoperability playback cleanup — December 15, 2026

A read-only check found the test movie still held Media3 audio focus while the TV was on its launcher. `KEYCODE_MEDIA_STOP` did not release it. Force-stopping the app, then explicitly cold-launching `TvActivity`, stopped playback without clearing app data. The cold launch took 3,023 ms; the opted-in listener reconnected with the same device ID and remained enabled. The subsequent audio-focus stack was empty, `dumpsys power` reported zero wake locks, and Media Hub codec resources had been removed. After returning to the launcher, the listener remained connected, audio focus stayed empty and the sleeping TV reported zero wake locks. This cleanup preserves the existing device enrollment and pending revocation notice.

After the playback launch fix, the permission-enabled `make regression` passed all 12 stages: Rust backend, FFmpeg transfer integration, server build, dotenv deployment, A5.6 remote integration, P0 fixture, browser build, 88 shared UI tests, 20 Chromium tests, 18 Firefox tests, Android unit tests, APK build and lint. `make test-python` passed all 31 tests and `make test-remote` passed. A second full `make regression` passed all 12 stages after adding owner-session logout revocation. The first sandboxed attempt failed during npm/uv executable checks with `EPERM`; the permission-enabled runs are the valid results. The 81-minute idle run remains short of the requested 24 hours. `bash scripts/container-smoke.sh podman` passed again against the latest server; Docker is not installed. GitHub CI has not run because the branch push was blocked by automatic approval review. Physical logout and local cleanup for server-side revocation on the existing Chromecast enrollment remain unverified.

## Owner-session logout revocation — December 15, 2026

Code review found that server revalidation closed an active device socket after its enrollment owner's password session was revoked, but left the device enrollment active in storage. The server now persists device revocation when the owner session or credential binding is no longer current, both for an active socket and when that device next authenticates. Loss of only a selected playback profile still closes the scope without revoking the whole enrollment.

The focused synthetic integration creates a password-backed owner session, enrolls a test device under it, opens a device socket, logs out the owner, verifies the socket closes, confirms the device is absent from the active server list, and confirms its old credential is rejected with HTTP 401. `make test-remote` passed after this change. The physical Chromecast enrollment is not a password-backed session and was not changed; physical logout cleanup remains unverified. Existing test/portal data is isolated in a temporary database and is not deleted or altered.

## Pending-revocation status reconciliation — December 15, 2026

A read-only comparison of the Chromecast's secret-free status file with `remote-admin list` found one local pending-revocation notice and one active server device. The pending ID was absent from the server's active-device list, confirming that this older device enrollment is already revoked server-side. The listener's local historical notice remains visible; no credential, enrollment, profile or setting was changed. The current physical device remains enabled and connected.

## Current physical idle snapshot — December 15, 2026

A fresh read-only check on the designated Chromecast found the listener enabled and connected, with the encrypted credential present and one historical pending-revocation notice. The remote process PSS was 38,703 KiB (37.8 MiB); the audio-focus stack was empty and `dumpsys power` reported zero wake locks. This single snapshot is below the approved 50 MiB limit and does not extend or replace the previously recorded 81-minute soak. No user setting or playback state was changed.

## Physical notification permission disable and restore — December 15, 2026

The designated Chromecast initially had `POST_NOTIFICATIONS` granted and the remote foreground notification posted. Temporarily revoking that permission removed the notification record while the `:remote` process remained foregrounded and the listener stayed enabled and connected. Granting the permission restored it; bringing the existing `TvActivity` to the foreground caused the notification record to reappear. The final permission is granted, the listener remains enabled and connected, and the encrypted credential and app data were preserved. No playback command or remote setting was changed.

## GitHub CI — December 16, 2026

After owner approval, branch `a5.6` was pushed at `63a5f237654124de37de52812922fc39fd879b8d`. All five GitHub Actions workflows completed successfully on that exact commit: [Android TV](https://github.com/vm75/media-hub/actions/runs/49700645189), [A2 server](https://github.com/vm75/media-hub/actions/runs/49700645173), [browser client](https://github.com/vm75/media-hub/actions/runs/49700645376), [container deployment](https://github.com/vm75/media-hub/actions/runs/49700645268), and [version consistency](https://github.com/vm75/media-hub/actions/runs/49700645127). This includes hosted Docker and Podman deployment smoke jobs; the local environment still does not have Docker installed.

## Physical logout disposition — December 16, 2026

The owner declined the physical logout check to preserve the current Chromecast enrollment. The app's local disable/logout clears its saved remote device credential and requires re-enrollment, so physical logout and cleanup remain unverified. The synthetic password-session logout integration passes and verifies server-side enrollment revocation; it does not establish physical TV cleanup. No credential, app data, profile, grant or setting was changed for this check.
