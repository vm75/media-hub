# Implementation and verification

**Ready for pull-request review and CI.** All reported blockers resolved; all nine local automated regression stages passed; merge pending. Branch: `a5.2` from accepted A5.1 on main. Implementation and historical validation are recorded separately below.

## Implemented in the branch

- Profile-specific Google device authorization, encrypted refresh tokens, pending connections, API caches and subscription feeds. The existing profile watched/favorite/queue data remains scoped to the profile.
- Episode, season and series watched/unwatched actions. Bulk actions require a complete series snapshot. Movies can be marked watched from Continue Watching.
- Profile collections: create, rename, delete, add/remove, reorder and open catalog items. Located within Favorites; add items from movie/series details or the Live TV preview.
- Password-based server login in Android TV and browser, retaining legacy grants for migration and automation.
- Provider-validated Stalker catch-up: archive-capable channel detection, day-by-day programme guide and authenticated archive playback.
- Persistent server downloads (movie, episode, season, series) and immediate live recording. Queue, cancel, stop, retry, delete and play saved files on Android TV and browser. Transfer state and files are account-scoped.
- Unit and server API regression cases for profile credential isolation, watch state, collection access, session revocation, archive authorization, transfer recovery/isolation and saved-file HTTP ranges.

## YouTube migration

Carry forward the existing OAuth client ID, client secret and encryption key using the [current server environment variables](YOUTUBE.md#setup). Access is controlled by the authenticated profile scope. Each profile must explicitly authorize its own account. The old server-wide credential file is left untouched and is not imported into any profile. New files are named `<database-stem>.youtube-device.profile-<id>.enc`; maintain owner-only permissions. Back up the original database and credentials before upgrading. Disconnect removes only the selected profile's local token; global Google revocation is intentionally not performed, since another profile may use the same Google grant.

The server reads per-profile credentials saved before or after the Media Hub rename. If Settings → YouTube shows **Reconnect required**, the server could not decrypt the saved authorization or Google rejected it. If you changed the encryption key or OAuth client, you can restore the original configuration and restart the server to try the existing authorization again. To authorize with the current configuration, select **Connect Google** and finish the Google device sign-in. The old credential is retained until successful authorization replaces it.

Verify two profiles using different Google accounts and an unconnected profile. Switch on both clients, restart, disconnect one profile, confirm subscription and Watch Next isolation and verify external playback. Check same-profile synchronization across clients and Google API quota behavior across multiple accounts.

## Password setup and recovery (replaces password-file configuration)

1. Back up the SQLite database and upgrade/restart the server. Schema migration 13 creates the client password table.
2. On the connection screen, select **Use legacy client token** and connect with the original administrator-provisioned token.
3. Open Settings → Portal Management → Client password → Set password. Enter and confirm a password of 12–256 UTF-8 bytes.
4. For subsequent connections, use the client ID from server.json and the new password. No password file or restart is needed to set or reset a password.
5. If the password is forgotten, connect with the original token and select Reset password. A successful reset immediately revokes all password-derived sessions for that client; other client identities and the provisioned token are unaffected.

Passwords are per configured client identity, not per IPTV profile. Only the original token authorizes setup/reset; password-derived sessions cannot do so. Salted PBKDF2-SHA256 hashes (600,000 iterations) are stored in SQLite, bound to the provisioned token, portal identity and base profile. Rotating the original token or reassigning the grant requires setting a new password. Keep the database and backups private. No plaintext password is persisted. Require trusted HTTPS except browser loopback HTTP for local development. The original server.json client grant remains unchanged.

The API exposes GET /api/v1/password (configured and can_reset) and PUT /api/v1/password (JSON object containing `password` and the original `token`). POST /api/v1/login exchanges a password for a random session and accepts an optional client ID. Password sessions have no server-side expiration and survive server restarts. Removing a saved password connection while online revokes its session. A password reset revokes every password session for that client. Sessions created by builds that kept sessions only in memory require one new sign-in after upgrade. See [browser credential storage](BROWSER.md#build-serve-and-test).

The former IPTV_SERVER_PASSWORD_FILE setting is no longer read. No automatic import is performed: set the password once using the original token. The hash CLI is retained as a standalone utility, not required for configuration.

## Catch-up, downloads and recordings

Catch-up uses Stalker channel archive flags and the provider's `epg/get_simple_data_table` archive-marked completed programmes. The server validates playback and download selections against a fresh guide for the selected channel and date. It refreshes cold or stale guides page by page. Playback requests a new `tv_archive/create_link` after validation, and the download worker revalidates the programme when the job runs. The server builds the provider command from the validated programme ID. The owner verified this Stalker path with the configured provider on Chromecast; portals that expose a different archive API may require an adapter.

Install FFmpeg on the server and mount an owner-controlled writable persistent media volume. Enable transfers with:

```bash
export MEDIA_HUB_DOWNLOAD_DIR=/absolute/path/to/downloads
```

Keep the SQLite database and download directory backed up together. The server locks this directory to prevent concurrent reference-client/server workers. Downloads and recordings are shared by profiles on the same portal, isolated between portals, and saved as MKV without transcoding. Movie/episode/season/series downloads are available from details; Live TV offers Catch-up and Record channel where applicable. In the catch-up guide, the play icon opens the programme and the download icon queues the whole archived programme. Downloads shows its channel and original airtime in the client’s local time. Opening Downloads shows transfer progress, stop/cancel, retry, delete confirmation and playback. Live recording is immediate, not scheduled. A queued capture waits for the existing portal playback lease to be released; recording from the live preview navigates away to release it. The original single-stream restriction is intentionally preserved. Interrupted VOD downloads restart from the beginning; interrupted live recordings are not silently resumed.

Saved files use account-authorized, expiring playback leases and HTTP byte ranges. Redact `/api/v1/saved/stream/` ticket URLs from reverse-proxy logs. Source codec/container compatibility still depends on the client; broad compatibility investigation is deferred to hardening. Verify real catch-up, movies, individual and batch episodes, start/stop of live recording, queue recovery, account isolation, deletion and seek on both production clients.

## Owner validation — December 9, 2026 (HEAD 74d08ef)

The owner reported the following results from the running server and physical Android 14 Chromecast. This is historical evidence for that build, not verification of the subsequent fixes.

| Workflow | Reported result |
| --- | --- |
| Provider catch-up | Passed on & Pictures HD: real archive guide, video playback and Back. |
| Downloads | Passed: Seinfeld season episodes progressed to completion; saved Avengers Assemble episode played, sought and updated resume. Shared visibility across Default and p2 confirmed. |
| Live recording | Passed: start, progress, stop, saved playback and confirmed deletion on & Pictures HD. |
| Series/watch actions and profile switching | Controls present; separate Home shelves confirmed. Full mutation acceptance remains open. |
| Per-profile YouTube | Both profiles disconnected as expected after migration; OAuth, different accounts, feed and disconnect isolation not yet exercised. |
| Password login | Hash CLI and unit tests passed; live server password file was not configured, so end-to-end login/logout remain open. |
| Collections | Blocked: opening ValCols caused the sqlite-browse reader to consume CPU for over five minutes and block Home/catalog/health. |
| D-pad | Blocked: Settings tab-to-panel navigation, initial profile-menu focus, and dialog Close-to-name navigation. |

Automated results for that HEAD: library 22/22; providers 5 unit + 8 integration passed; server 19/19 only with YouTube environment unset; core 21 passed, 1 failed, 1 ignored; separate FFmpeg capture fixture 1/1 passed; browser build and Android lint passed; shared UI Playwright 32/33; Chromium and Firefox production Playwright 0/5 each (ambiguous Client token locator).

### Follow-up fixes on a5.2 (revalidated below)

- Replace the collection full-catalog/hierarchy expansion with a membership-driven query, indexed catalog and episode identity lookups, rank ordering, visibility and profile checks. Preserve existing legacy episode collection items. Add an empty/small collection regression against 5,000 unrelated series and 50,000 episodes.
- Fix scoped transfer fixture by caching the selected season and episode nodes before enqueueing.
- Isolate Rust server fixtures from operator OAuth/password/download environment; isolate the production browser fixture process likewise. Use exact token field selectors.
- Explicit D-pad transitions from Settings tabs to the first enabled control and back; focus the active profile when opening the menu; navigate dialog Close to its first body control. Make wrapped series actions and episode rows traversable in declared order; update the tests for the added controls.
- A standalone synthetic SQLite reproduction of the replacement query returned the correct empty, populated, ownership-filtered and exclusion-filtered results in about 2 ms across the reads. This is not a compiled Rust or live-provider test.

The owner subsequently restarted the server, rebuilt/reinstalled the APK, verified the collection and deleted it as recorded below.

## Owner revalidation — December 9, 2026 (HEAD 0bc8c36)

**All previously reported blockers verified fixed.** Results reported by the owner against the running server and an Android 14 Chromecast with matching installed debug APK (SHA-256 `5cb79d6ff626d3ea58b4947faa92fe0ea9228715077cd0100b46136067807b9d`).

| Automated check | Reported result |
| --- | --- |
| Rust core | 22 passed, 1 ignored; scoped worker regression passes |
| FFmpeg/FFprobe capture fixture (run separately) | 1/1 passed |
| Rust library | 23/23 passed, including collection scale regression |
| Rust providers | 5 unit + 8 integration passed |
| Rust server | 19/19 passed with YouTube environment exported |
| Browser build | Passed |
| Shared UI Playwright | 36/36 passed |
| Production Playwright, Chromium | 5/5 passed |
| Production Playwright, Firefox (WebM) | 5/5 passed |
| Android lintDebug | Passed |

Live verification:
- Collections: ValCols opened immediately on p2; health remained HTTP 200 in 2.1–2.6 ms. Added two movies, reordered, opened details, removed one, renamed and deleted the collection. Default could not see p2's collection.
- D-pad: verified initial profile menu focus and traversal, Settings panel entry/return, and Close-to-body navigation in collection dialogs.
- Episode watch state: marked Animal Control episode 2 watched and restored it to unwatched.
- YouTube: initiated actual Google device authorization on p2 while Default remained disconnected. A real code and authorization URL appeared. QR code appeared small. Phone authorization was not completed on either profile.
- Password login: Chromecast password form rendered. On a separately configured ephemeral server, Chromium rejected a wrong password with 401, issued a random bearer session on successful login, did not store the password in sessionStorage, retained the session after reload, authenticated portal access and revoked the session on Remove (subsequent request 401). The deployed server did not have a password file configured.

The earlier successful live catch-up, download and recording evidence remains valid for the tested build. No remaining blocker was reported by the owner; this is not yet explicit milestone acceptance.

### Subsequent password-storage redesign and UI polish

The owner requested token-authorized password setup/reset with SQLite persistence instead of a password file. Implemented the migration, authenticated API, reset/session invalidation, and shared Settings UI. Added server integration coverage for unauthorized access, grant isolation, reset, restart persistence and token rotation, plus shared UI and real-browser regression specs. The owner subsequently confirmed password management and UI changes are verified following the JSX syntax fixes at HEAD 0241a87. This closes the reported password-management and UI polish items, including the enlarged YouTube authorization QR and redesigned password dialog. Detailed results for the new automated regressions and individual security edge cases were not supplied.

The owner subsequently confirmed YouTube multi-account support and bulk season/series watch actions are verified. Detailed sub-case results were not supplied.

## Full regression run — HEAD 1e6edcb

The owner supplied the complete output of `make regression`: 9 stages passed, 0 failed, 0 skipped.

| Check | Result |
| --- | --- |
| Rust core | 22 passed; the one opt-in integration test ran separately |
| Rust library | 23/23 passed |
| Rust providers | 5 unit + 8 integration passed |
| Rust server | 20/20 passed, including persistent password setup/reset, grant isolation, revocation and token rotation |
| FFmpeg transfer integration | 1/1 passed |
| Server debug build | Passed |
| Web UI dependencies | Passed; npm audit reported 0 vulnerabilities |
| Browser production build | Passed |
| Shared UI Playwright | 38/38 passed |
| Production Chromium | 6/6 passed |
| Production Firefox (WebM) | 6/6 passed |
| Android debug APK and lint | Build successful |

Total: 129 passing tests, including the separately executed FFmpeg test. The new QR, password dialog and browser password regressions passed. Non-blocking warnings: Vite HLS chunk exceeds 500 kB after minification; deprecated Gradle features will require attention before Gradle 9.

## Pending verification and follow-up

- YouTube multi-account support is owner-verified; individual restart/disconnect and quota sub-case results were not supplied.
- Password management is owner-verified, and the new automated security and browser regression cases passed. Detailed physical-device security sub-case results were not supplied.
- Bulk season and series watch actions are owner-verified. Browser catch-up/saved-media playback and any outstanding personalization/settings coverage remain unreported. Collection CRUD and navigation are verified; collection pagination remains a follow-up (current API limit: 500).
- Playback compatibility, missing artwork and concurrent playback investigation are **out of A5.2 scope** and deferred to A5.5a hardening. Existing provider concurrency restriction remains in place until authorized provider capabilities are verified.
- Obtain explicit owner acceptance before marking A5.2 accepted.

## Verification commands

From the repository root, run the complete supported-client automated regression suite:

```bash
make regression
```

Prerequisites: Rust/Cargo, Bash, Node.js 22.12+ and npm, uv and OpenSSL (for Python fixture checks), FFmpeg/FFprobe with the fixture encoders (libx264, libx265 and libvpx), JDK 17 and Android SDK Platform 36 (`ANDROID_HOME`). Install Playwright's browsers and their OS dependencies once:

```bash
npm --prefix apps/web-ui ci
npm --prefix apps/web-ui exec playwright -- install chromium firefox
```

Keep loopback ports 4180 and 4184 free. The runner builds fresh browser and server artifacts, uses the existing isolated synthetic portal fixture, and does not deploy the APK or require a physical TV. Chromium uses the MP4 fixture; Firefox uses WebM and ignores any Chromium-specific executable override. Independent stages continue after a failure, dependent suites are skipped if their build fails, and the final stage summary returns nonzero on any failure or skip. Playwright artifacts are kept separately under `apps/web-ui/test-results/regression/`.

The A5.6 standalone WSS fixture tests also run through uv; the historical GTK and Python reference clients are outside this target; `make test` remains the full Rust workspace command. Physical-device and authorized-provider acceptance remain manual.

For individual checks, run:

```bash
cargo test --locked -p iptv-server -p iptv-library -p iptv-core -p iptv-providers
cargo test --locked -p iptv-core captures_http_movie_hls_episode_and_live_recording -- --ignored
npm --prefix apps/web-ui ci
npm --prefix apps/web-ui run build:browser
npm --prefix apps/web-ui test
cargo build --locked -p iptv-server
npm --prefix apps/web-ui run test:browser
IPTV_BROWSER_TEST_FORMAT=webm npm --prefix apps/web-ui run test:browser -- --browser=firefox
apps/android-tv/gradlew -p apps/android-tv :app:assembleDebug :app:lintDebug
```

The owner requested a pull request and CI after successful local regression testing. Use the existing Browser client, Android TV and A2 server workflows for PR verification; no new workflows are required. A5.2 remains open in the roadmap until acceptance and merge.
