# Android TV core vertical slice

Base: `36a6684` (A0, A1 and A2 accepted). Implementation: [PR #3](https://github.com/vm75/iptv-player/pull/3).

**Status: A3 completed and accepted for A4.** On December 8, 2026, the owner confirmed both Chromecast test passes below and approved merging A3. Carry the unchecked items into Android TV release qualification. They remain open in this record.

## v0.1.6 Downloads verification

On a Chromecast running the isolated debug build, Android D-pad events entered Downloads from the sidebar and moved between Play, Delete, Stop recording and Retry using synthetic transfer rows. Down on the last row and Up on the status tabs kept focus inside Downloads. The sidebar reported v0.1.6. The shared UI suite also checked focus recovery when deleting a row and when focus is lost before the next keypress.

## GitHub update checks for future releases

On a test TV with a release-signed build that includes the [updater](../ANDROID-TV.md#upgrade-from-github), verify the following before accepting an in-place upgrade.

- Check from Settings and from the disconnected connection screen. Confirm that directional focus alone starts no download. Test offline Retry and Back during download.
- Confirm the current version reports up to date. With a newer stable release, deny installation permission, retry, grant permission and cancel in the installer. Confirm the old build still opens.
- Confirm installation, reopen the app, check the new version and verify saved connections and profile preferences. Confirm another check offers no downgrade.

## Watch-state checks for future releases

- Play a movie and an episode for at least 30 seconds each. Pause, background the app and return Home. Compare positions with a browser on the same profile. Repeat during a network interruption and verify recovery on reconnect.
- Replay a previously completed movie. Remove it from Continue Watching and verify its history and position remain available.
- With newest first selected, long-press an episode in a later season. Cancel the reset first, then confirm. Check watched flags across seasons, playback from zero and [shelf transitions](../ANDROID-TV.md#continue-watching-and-watch-next). Verify another profile is unchanged.

## Build and setup

Use the prerequisites and ADB instructions in [Android TV](../ANDROID-TV.md).
From the A3 branch:

```sh
npm --prefix apps/web-ui ci
npm --prefix apps/web-ui test
apps/android-tv/gradlew -p apps/android-tv :app:assembleDebug :app:lintDebug
cargo build --release --locked -p iptv-server
cargo run --release --locked -p iptv-server -- "$HOME/.config/iptv-server/server.json"
```

For Rust/Python regression, differential and synthetic portal checks see
[A2 verification](SERVER.md#verification).
The Android TV Actions workflow produces the `android-tv-debug` artifact
containing the APK and SHA-256 checksum. Use the artifact from the verified
implementation commit, not a cancelled or older run.

For Chromecast acceptance, configure the Rust server to bind to loopback.
Expose it through a trusted HTTPS reverse proxy that forwards Authorization and supports WebSocket Upgrade
on /api/v1/events; use a DNS name and certificate trusted by Android. Do not
expose the plain HTTP API to the LAN or disable certificate validation. The
proxy must not log bearer tokens or signed media URLs. Direct media requests
go from the TV to the authorized provider, not through the API proxy.
Provision a unique client token in the private server configuration per
account/profile; use a disposable profile and authorized media. Never put
credentials or signed URLs in screenshots, logs, or source control.

```sh
adb connect TV_IP:5555
adb devices -l
adb -s TV_IP:5555 install -r apps/android-tv/app/build/outputs/apk/debug/app-debug.apk
adb -s TV_IP:5555 shell am start -n org.stalker.tv/.TvActivity
```

Use the device's actual ADB port; a signing-key mismatch requires a matching
build or uninstall (which clears saved grants).

## Chromecast acceptance

Record source commit, APK SHA-256, device model, Android/WebView version,
display configuration, portal type and observed results. Do not record secrets.
Use the physical remote. Start with the saved grant for browse and playback,
then use a disposable setup for fresh install, empty-database and grant isolation
checks. For each unchecked item, record pass, fail or pending with a short
observation. For a failure, include the screen, focused control and key sequence.

Prior device evidence already covers advancing movie and episode frames,
advancing live frames in the inset and fullscreen, 4K HEVC fixture decoding
and the injected D-pad path from Forward 10 seconds through Mute, Settings and
the seek bar.

- [x] Using the verification APK and current release server, the owner
  reported that opening Live TV, Movies and TV Series from the sidebar moved
  focus into those sections. They confirmed the Sort and Pin favorites test,
  Live TV channel number descending and Back from fullscreen, and Last update
  plus title focus restoration on Back in the on-demand check.
- [x] The owner confirmed movie pause, seek and stop with resume after an app
  restart. A previously unopened series loaded episodes automatically, reopened
  successfully, refreshed episodes on demand, and resumed the same episode from
  Continue Watching. On Home, long-press marked a movie and an episode watched,
  and Watch Next advanced.

### Remaining release verification

- [ ] Fresh install: add HTTPS server URL, descriptive grant label and
  provisioned token. Verify account/profile identity and restart persistence.
  Invalid token, untrusted TLS and unreachable server must fail clearly.
- [ ] Add two profiles using Settings → Profile Management within one saved grant.
  Switch via the sidebar or Settings, verify selection survives restart, and verify
  separate Home, history, resume, watched state and category visibility. Favorites
  are shared for that portal. Verify another portal never sees those favorites,
  and another grant cannot select a profile it does not own.
- [ ] Connect on an empty database. Verify the server fills Live TV, Movies
  and TV Series in the background and the app remains usable. Verify real
  titles, manual refresh and empty/loading/error states. Test filtering, Load more
  and global Search against indexed real titles. Hide and restore a category
  with Edit categories and check another profile keeps its own visibility.
- [ ] Verify posters and logos where the portal provides them. Check the inset
  plays without transport controls and follows channel focus. Select a channel
  for fullscreen and press Back to return to the same preview and focused row
  without reopening playback. Check rapid tuning and the program guide.
- [ ] Open a movie's real details and toggle its local favorite and watched
  state. Check grid focus advances title-to-title, long-press opens favorite actions,
  and the passive heart fills and changes color on the card and details.
  Restart the server after a movie checkpoint and confirm resume.
- [ ] Confirm a reopened series reads the cached hierarchy without another
  provider fetch. Verify the episode's server-side watch state and confirm
  the Home watched actions leave another profile unchanged.
- [ ] Play and pause for longer than the lease timeout while connected; verify
  checkpoints maintain ownership. Switch/exit and verify the lease closes
  and another authorized client can open one. Hard-kill and confirm idle expiry.
- [ ] Disconnect Wi-Fi and reconnect; confirm offline indication, WebSocket
  reconnect/resync and server-backed state updates. Test playback Retry,
  sleep/wake, background/foreground, audio tracks and subtitles.
- [ ] Launch from the TV launcher and compare server-backed screens with the
  [approved mockup](../../mockup/README.md#validate) and A1 captures. Check legibility,
  clipping, remote activation, keyboard dismissal, exact Back focus and
  independent Home shelf scrolling. During playback, check audio, overlay
  placement and cropping in embedded and fullscreen layouts.
- [ ] Run the remaining [A1 physical-remote and stability checks](../ANDROID-TV.md#chromecast-acceptance-checklist).
  In particular, record p95 key-to-visible-focus from at least 30 presses at
  120 fps or faster against the 100 ms target. Include repeated tuning,
  fullscreen transitions and seeks in a longer session. Record any stutter,
  audio drift or dropped frames. Use the [A1 fixtures](../ANDROID-TV.md#historical-a1-playback-fixtures)
  when a check needs a known codec, track, subtitle or owned-media segment.
- [ ] Verify that deferred YouTube, downloads and Local Library are not
  represented as successful simulated operations.

For portals that return HTTP media or artwork, the grant's explicit unencrypted
provider media and artwork option in Settings → Portal Management permits it.
Server API traffic still requires HTTPS.
This exposes media traffic to the network and should only be enabled where
necessary. Provider-side URL revocation remains an A2 documented exception.

## Performance re-verification

With existing portal favorites, open Movies → Favorites and TV Series → Favorites. Verify portal titles appear on the first open, repeated opens use the cache, the two categories share one VOD refresh, and Refresh favorites reflects changes made on the portal. Confirm the server remains responsive and other accounts cannot see these favorites.

Use the release server and latest APK. Record cold versus warm Home and page-load times, time to first frame for live, movie and episode, and server CPU while idle and during catalog sync. Navigate back to Home and through categories repeatedly; verify cached reads avoid provider traffic, and favorite/watch changes still invalidate the affected pages. Confirm the category editor has no search field. Capture sanitized `slow API:` lines when a page or playback stalls; do not capture bearer tokens or media URLs. The current cache and query changes have not been benchmarked against the owner's portal or accepted on the physical TV.

## Verification record

- Browser fixture tests remain separate from server-backed TV tests.
- The A3 Playwright tests exercise the native message contract using synthetic
  responses and player state, not real Android decoding.
- A local check of the provisioned MAG520 portal resolved a movie lease, read a
  partial MP4 response over HTTP with the content user agent and byte-range
  headers, and closed the lease. A cached poster returned JPEG over HTTP.
- On the local library, Watch History returned in 52 ms after the history
  query update, compared with about 4.5 seconds before the update. The server
  committed catalog snapshots in the background while cached reads continued.
- On the connected Chromecast, a movie and an episode from Watch Next
  produced advancing 1080p buffers on the visible video layer.
  One live channel labeled 4K produced advancing buffers in fullscreen and
  in the inset. Its decoded buffer was 1920×1088. The bundled 4K HEVC
  fixture also produced advancing buffers in both layouts.
  Injected D-pad events moved from Forward 10 seconds
  to Mute, Settings, and the seek bar, then back to Settings.
- [A2 server regression on intermediate A3 commit](https://github.com/vm75/iptv-player/actions/runs/48185609512): passed.
- [A2 server regression at `f1fa50e`](https://github.com/vm75/iptv-player/actions/runs/48235531534):
  passed Rust, Python, protocol differential and synthetic server checks.
- [Android TV CI at `92eb9af`](https://github.com/vm75/iptv-player/actions/runs/48235526713):
  passed APK assembly/lint and shared UI tests. The parity suite failed because
  the old Movies browse export differed by 36.21% after the approved toolbar
  and ordering changes. Live TV, Movies and TV Series now use
  [current browse captures](../../mockup/references/current/).
- [Android TV CI at `7d7407e`](https://github.com/vm75/iptv-player/actions/runs/48237587877):
  passed APK assembly/lint and 28 shared UI tests. The downloaded CI APK
  matched published SHA-256
  `06c3d4e01db044c9d184ed9f56a09396ae11bf6fcd055a3e1f691dd968a9ecf4`.
  The initial Live TV browse capture differed by 2.72% on the runner,
  exceeding the new 1% limit. The three current browse captures now use the
  bundled TV font to keep the font identical in local and CI renders.
- [A2 server regression at `7d7407e`](https://github.com/vm75/iptv-player/actions/runs/48237609303):
  passed all checks on the A3 pull request.
- [Android TV CI at `4556c5c`](https://github.com/vm75/iptv-player/actions/runs/48238363769):
  passed APK assembly/lint and shared UI tests. The archived parity comparison
  showed different Chromium subpixel text antialiasing between local and CI
  captures. Both browse capture configurations now disable LCD text
  antialiasing. The comparison limits stay the same.
- [Android TV CI at `48397c9`](https://github.com/vm75/iptv-player/actions/runs/48239171864/attempts/2)
  passed APK assembly and lint, 28 shared UI tests, and nine mockup parity
  tests. The first attempt was rate-limited by Maven Central. The downloaded
  APK matched the published SHA-256
  `a3e6c4bbfce2329766dcbe88920d78609c7de07f127b5632ea818557eb2432b8`.
  Its compiled DEX and web application assets matched the APK installed on
  the Chromecast.
- [A2 server regression at `48397c9`](https://github.com/vm75/iptv-player/actions/runs/48239177968)
  passed Rust, Python, protocol differential and standalone server checks.
- Local checks for candidate `7d7407e` passed 28 shared UI tests,
  nine mockup tests, nine parity tests, 58 Rust tests and 31 Python tests.
  The Rust suite skipped its opt-in transfer test.
- Local APK assembly passed. SHA-256
  `62e9e37739891f56f170291367953b57584545a39ca6b1a96190dc3a3ff16be4`.
  Local offline lint could not resolve the uncached
  `androidx.collection:collection:1.0.0` dependency. The local APK installed over
  the existing app and launched successfully through ADB. The installed APK
  checksum matched.
- Connected device identified through ADB as Chromecast with Google TV 4K
  (`sabrina`), Android 14 build `UTTA.260813.002.16086604`, with Android
  System WebView 158.0.8127.92. Display was 1920 × 1080 at 59.94 Hz during
  metadata collection.
- The local release server built at `7d7407e`, replaced the older debug
  process using the same private configuration and library, and returned HTTP
  200 from the health endpoint. The development configuration still binds to
  all interfaces. The loopback bind and trusted HTTPS proxy setup are pending
  for owner acceptance.
- A read-only probe of the configured grant's cached All catalog exercised
  all supported sort orders and both pin settings for Live TV, Movies and
  TV Series. The first 200 rows matched two successive 100-row pages, with
  no duplicate IDs and favorites grouped first when pinned. Local 200-row
  reads took 4–11 ms for Live TV, 6–36 ms for Movies and 7–10 ms for TV Series.
  The physical-remote, portal favorites and performance checks remain open.
- A3 uses a separate server-backed React screen composition built from the
  existing UI components and CSS. Exact visual/remote parity requires device
  confirmation.
- No A4 implementation or desktop migration is included.

### Catalog ordering

- [ ] From Home, verify the first Back shows the exit toast. Wait over two seconds and press Back again to confirm it prompts again. Press Back during the prompt to exit. Verify Back still dismisses dialogs and leaves fullscreen normally.
- [ ] In Live TV, TV Shows and YouTube, verify Recently played is initially selected. Play two titles, switch to another sort and back, then reopen the screen. Check newest play first and the chosen fallback for unplayed titles within pinned favorites and the remaining titles. Repeat with pinning off. Verify manual watched changes leave playback order intact.
- [ ] In Live TV, Movies and TV Series, test All, a regular category and Favorites using A–Z and Z–A. Test Last update in Movies and TV Series; in Live TV test channel number ascending and descending, with unnumbered channels last within each group. Confirm Sort and Pin favorites appear in the top toolbar alongside Refresh and List view. With favorites pinned, verify both groups follow the selected sort; uncheck Pin favorites and verify favorite badges remain while all titles sort together. Load additional pages and check for duplicates or ordering jumps. Check remote navigation and Back focus. Confirm no catalog latency or CPU regression. Last update tracks changes observed by the server, with added/first-seen fallback.

## Live TV compatibility verification

During normal startup, check [playback status](../ANDROID-TV.md#live-tv-compatibility-playback) in preview and fullscreen. Hold buffering for four seconds and verify **Buffering…** stays visible. Confirm the status clears on playback and errors still offer retry.

A local Android emulator played a synthetic interlaced H.264 and AC-3 HLS stream through libVLC after a deliberately delayed Media3 request. The local server observed both engines using the same requested URL and User-Agent. The player reported more than one second of progress and an audio track. On the connected Chromecast, the manual option opened channel 198 in libVLC. The first capture stayed black. A subsequent diagnostic build captured visible video on the Chromecast. libVLC counted 762 decoded video frames, 122 displayed pictures, 228 lost pictures and 723 audio buffers in that session. Smooth sustained playback and audible output still require verification.


- [ ] On a physical Chromecast, open a normally playable channel and verify picture and sound.
- [ ] Play channel 198 on the authorized portal. When Media3 fails to decode or buffers continuously for eight seconds, verify the compatibility message appears once. Check video, audio sync and stability for at least two minutes while the source playlist advances.
- [ ] Switch channels while compatibility playback is opening and while it is playing. Verify Media3 opens the next channel and the old audio stops. Repeat after backgrounding and returning to the app.
- [ ] When testing a black screen, leave the channel and read the libVLC session counters with `adb -s "$DEVICE_SERIAL" logcat -d -s MediaHubPlayback`. Record decoded and displayed pictures separately. A player output count cannot confirm what appeared on the TV.
- [ ] Verify a portal with unencrypted media disabled does not start the fallback. Check the release APK remains within the updater download limit.
