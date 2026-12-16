# Android TV client

Media Hub packages React in Android WebView and plays server-authorized streams with Media3. The native HTTPS and WebSocket bridge integrates the Rust API. The browser fixture client remains for regression tests. See [Android TV verification](verification/ANDROID-TV.md) for setup and the authorized Chromecast checklist; the historical fixture checklist below is retained for reference.

## Upgrade from GitHub

Select **Check for app updates** on the connection screen or under **Settings**. Checking works without a Media Hub server connection. The TV contacts [GitHub Releases](https://github.com/vm75/media-hub/releases/latest) only when requested. No portal credentials or server tokens are sent to GitHub.

1. Review the installed and available versions. Choose **Download** for a newer stable version. Back cancels a pending check or download.
2. If prompted, open Android settings and allow Media Hub to install apps from this source. Return to Media Hub. Device policy may restrict this permission.
3. Confirm the update in Android’s package installer. Reopen Media Hub and check the installed version. You can disable the installation permission again.

The updater selects the release asset matching the device’s highest-priority supported ABI from `Build.SUPPORTED_ABIS` (falling back to the legacy unsplit filename if needed), and requires the exact [release APK name](RELEASE.md), GitHub asset size and SHA-256 digest, matching package and signer, and a higher Android version code. The download uses the app’s private cache. Only the verified APK is shared with the installer through a temporary read grant. An APK signed with the debug key cannot be upgraded in place with the production key.

Versions without this button, including v0.1.1, need a one-time manual installation of the first release that includes it. Use the same signing key to retain app data.

## Build and install

From the repository root, use JDK 17, Android SDK Platform 36, the SDK Platform Tools, Node.js 22.12+ and npm, and FFmpeg with `libx264` and `libx265`. Set `ANDROID_HOME` to the Android SDK directory. The checked-in wrapper can download Gradle and resolves the Android dependencies on the first build.

```sh
npm --prefix apps/web-ui ci
apps/android-tv/gradlew -p apps/android-tv :app:assembleDebug :app:testDebugUnitTest :app:lintDebug
```

Alternatively, use `make apk-dev` to build and `make apk-install DEVICE_ID=TV_IP:5555` to install. Use the serial shown by `adb devices -l`. `DEVICE_ID` takes precedence over `DEVICE_SERIAL`, which remains supported. If both are empty or unset, ADB uses its default device selection.

The installable debug APK is `apps/android-tv/app/build/outputs/apk/debug/app-debug.apk`, which includes `armeabi-v7a` and `arm64-v8a`. Split release builds (`make apk-release` and tagged releases via `-PmediaHubSplitAbis=true`) produce separate `armeabi-v7a` and `arm64-v8a` APKs and omit the bundled fixture media assets. The app targets Android TV and requires Android API 26 or later and a Chromium 105 or newer Android System WebView with AndroidX WebMessageListener support. Use the same debug signing key for in-place upgrades. A signature mismatch requires a matching build or a reinstall that erases locally saved connections.

### Android Studio emulator (local development)

In Device Manager, create and start an Android TV or Google TV virtual device with an Intel Atom x86_64 system image (API 26 or newer, with Chromium 105+ WebView). From the repository root:

```sh
make apk-emulator
make apk-emulator-install
```

The debug APK is written to `apps/android-tv/app/build/emulator-x86_64/outputs/apk/debug/app-debug.apk`. For an older 32-bit Intel Atom image use `make apk-emulator EMULATOR_ABI=x86` and `make apk-emulator-install EMULATOR_ABI=x86`. Check the emulator ABI with `adb -e shell getprop ro.product.cpu.abi`. The install target defaults to the running emulator; specify `DEVICE_SERIAL=emulator-5554` if more than one is running.

The emulator uses `10.0.2.2` to reach the development host's loopback address; configure the app with your reachable server endpoint and its existing TLS settings. These targets are local-only and do not alter the standard debug/release APKs or add a CI workflow.

### Physical Android TV

On Chromecast with Google TV, enable developer options and debugging. With Wireless debugging, use the pairing address while the pairing code is showing and then the separate connection address displayed on the main debugging screen. Some versions expose network debugging directly on port 5555 and require approval on the TV.

```sh
adb pair TV_IP:PAIRING_PORT
adb connect TV_IP:DEBUG_PORT
adb devices -l
adb -s TV_IP:DEBUG_PORT install -r apps/android-tv/app/build/outputs/apk/debug/app-debug.apk
adb -s TV_IP:DEBUG_PORT shell am start -n top.aalay.mediahub/.TvActivity
```

Omit `adb pair` when using the device's direct network debugging mode, and use the serial reported by `adb devices -l` for `-s`. The app appears as **Media Hub** in the TV launcher under application ID `top.aalay.mediahub`.

The square launcher icon uses the density-specific `tv_icon.png` artwork with padding set in [`tv_launcher_icon.xml`](../apps/android-tv/app/src/main/res/drawable/tv_launcher_icon.xml). When updating the artwork, check the square icon in Google TV's **Your apps** row and the separate 320 × 180 banner on launchers that use a wide tile.

## Server-backed browsing and playback

In Settings → Profile Management, add named profiles to the saved connection, rename added profiles, and switch between them using the sidebar profile menu. The configured default profile remains administrator-managed. The selected profile is remembered per connection; Home, watch history, watched marks, resume positions and category visibility are separate. Favorites are shared across the portal account, including existing local favorites imported at schema v8. Profile selection does not require another token. Startup resolves saved connections before displaying sign-in. On Home, open a channel's Recently Opened Channels action menu and choose Remove from Recently Opened Channels to clear that profile's history for the channel; watching it again restores it normally.

Use the pencil beside **Categories** in Live TV, Movies or TV Series to hide or show categories for the current profile. A filled heart marks a shared server or provider favorite. Grid and Home shelf hearts are indicators, not focus targets: hold the D-pad center button on a title to add or remove a shared server favorite. Left and Right move within the content or toolbar. Use Up and Down to move between them, including on series screens. Favorite toggles in lists and details also skip directional and Tab focus. The category editor lists all categories without a filter. Opening Favorites fetches the provider list if it has never been cached, then serves indexed results by media kind. A cached portal list is refreshed in the background after five minutes; Movies and TV Series share the VOD snapshot. Refresh favorites explicitly reloads the provider list. The app caches downloaded provider artwork on the device. Live TV uses the portal logo first and requests a cached iptv-org match from the server when the portal image is missing or unavailable.

**Recently played** is the default in Live TV, TV Shows and YouTube. Play an episode to move its show up. Choose another order, then return to Recently played to keep that order for unplayed entries. For example, choose Last update and then Recently played to put played shows first and order the rest by their latest update. The app remembers this choice per screen and profile on the device. An existing sort becomes the initial fallback, otherwise the fallback is A–Z. Pinned favorites come first and each group follows the same rule. Movies keep their existing sort.

Every Live TV, Movies and TV Series category (including All and Favorites) has **Sort** and **Pin favorites** controls in the top toolbar on the same non-wrapping action row as Refresh and List/Grid view. At narrower widths the filter or title can wrap, but the action controls stay together. The fixture preview uses the same controls; its channel numbers and update order follow the supplied fixture catalog. Movies and TV Series support Alphabetical (A–Z), Reverse alphabetical (Z–A), and Last update (newest first). Live TV supports both alphabetical directions and channel number ascending or descending instead of Last update. Channel numbers use the provider's numeric `number` field. Missing or invalid numbers sort last within each group. **Pin favorites** defaults to checked and moves the selected profile's favorites ahead of other titles, keeping the chosen sort within each group. Uncheck it to sort the whole category together. It is disabled inside Favorites, where every title is already a favorite. Both controls apply across server pages and are retained when navigating back to the browse view. Last update means the server's last observed change to the title's catalog record; for unchanged existing records it falls back to the provider's numeric added timestamp or the local first-seen time. It does not represent the time of an unchanged cache refresh.

Across screens, reverse direction retraces the most recent crossing between navigation regions, restoring the originating control and scroll position. Moving within a toolbar does not erase its origin. If an origin is no longer available, use the normal navigation default (media results, selected live channel, episodes via the season menu, movie Play/Resume, or catch-up recordings). Memory is local to the current screen, not a history of individual key presses.

Hold Up or Down to scroll rapidly within the current grid or list. Repeated movement stops at its first or last row, including while new pages load. Release and tap again to follow the normal navigation path into an adjacent toolbar or menu. A single press at the boundary takes effect on release.

Select a sidebar item to open the section and move focus into it. On Home, each shelf shows its titles as soon as it loads. Up and Down move between shelves with available items. Press Left from the first item in a shelf to return to the sidebar. Hold the D-pad center button on a movie or episode in Continue Watching or Watch Next to open **Mark as watched**. Watch Next advances to the next eligible episode. Opening a series with incomplete episode coverage fetches its seasons and episodes from the portal. A complete cached hierarchy opens from SQLite. Refresh episodes explicitly rechecks the portal. A genuinely empty result is shown as such, and a failed request exposes Retry.

When a saved connection opens, the server fills missing or stale Live TV, Movies and TV Series categories in the background. Completed catalog snapshots are reused for six hours; manual refresh still requests fresh data. The client coalesces and caches reads per connection for 60 seconds (five minutes for details) and invalidates affected reads on server events. Fresh SQLite metadata and guides bypass the portal worker. Playback leases and signed URLs are never cached.

Live TV, Movies and TV Series show cached title counts beside each visible category, including All and Favorites. Series details show the number of seasons and episodes in the loaded hierarchy and the episode count for each season.

The version below Media Hub in the sidebar identifies the installed client build.

### Continue Watching and Watch Next

These controls work in Android TV and the browser with the updated Media Hub server. Update the server before the clients. The v0.1.1 server lacks the new watch actions and closed-session checkpoint recovery.

- A movie or episode enters Continue Watching after 30 seconds of playback. On-demand progress is saved every ten seconds and on pause, backgrounding, completion and exit. An interrupted save retries during playback or when the client reconnects or reopens the same profile. Replaying a completed title starts at zero.
- Hold OK or right-click a Continue Watching card and select **Remove from Continue Watching** to hide it without losing the saved position, deleting history or marking it watched. Watching again for 30 seconds brings it back.
- Add a show to Watch Next from its details. Membership belongs to your profile and stays selected until you remove the show. Shows previously included solely because of play history need to be added.
- Home offers the first unwatched episode after the furthest watched episode across all seasons. If you have watched none, Home offers the first episode. Skipped episodes still count toward the show's watched status. A show with no later episode stays tracked and can return to Home when a new episode is discovered.
- Focus a Watch Next episode with the D-pad or keyboard, or hover over it in the browser, to see its episode number/title, date and synopsis above the card. Only available metadata is shown.
- Hold OK or right-click a Watch Next episode. **Mark current episode as watched** (the default) marks only the displayed episode and advances Watch Next to the next eligible cached episode. **Mark latest as watched** acts on the latest cached episode without waiting for older seasons to load. Marking that episode unwatched restores the eligible Watch Next card immediately. The active-profile refresh discovers new episodes independently; unknown episodes cannot be marked until discovered.
- While an episode is in Continue Watching, its series stays tracked and waits for that episode to finish or be dismissed before returning to Watch Next.
- To jump to a specific episode, hold OK or right-click its title in series details. Choose **Start watching from here** and confirm **Start watching**. Every earlier episode across seasons becomes watched. The selected episode and later episodes become unwatched. The series' resume positions are cleared and Watch Next tracking is enabled, even for a previously hidden show. The selected episode plays from the beginning. Reversing display order does not change which episodes are earlier. Refresh episodes first if the hierarchy is incomplete.
- **Play from beginning** resets only the selected episode. A short press still plays normally.

## Movie and series details actions

Use icon-only controls for the title actions. Size any remaining text buttons to their labels instead of giving them a shared fixed width. Every icon control must have an accessible name and show its action name on focus or hover; use a visible focus state and a generous target for remote control. Favorites use a heart outline when off and a filled heart when on.

Movie details provide Play or Resume, Watched, Download, and Favorite. Resume continues the movie from its saved position. Watched toggles the movie's watched state. A movie download queues the selected movie.

When movie details open, focus Play or Resume. Up from the title action toolbar moves to Back; Down from Back returns to the toolbar. Left from the toolbar moves to Movies in the sidebar. Left from Back does not move focus.

Series details provide Resume, Watched, Download series, Add to Watch Next, and Favorite. The Watch Next button toggles tracking. Removal is also available from Watch Next. Resume chooses the last incomplete episode in season and episode order, including its saved position when present. If there is no incomplete episode, choose the next unwatched episode. If every episode is watched, restart the first episode. For watched-state controls, a series or season is unwatched if at least one of its episodes is unwatched. Activating the control marks every episode at that level watched when any are unwatched; otherwise it marks every episode unwatched. Keep the same toggle at series, season, and episode levels. Disable series and season watched toggles until the episode list is complete, so an incomplete catalog is not mistaken for a fully watched series or season.

Provide downloads at series, season, and episode levels. Series and season download controls queue the corresponding scope; episode controls queue that episode. Confirm before queuing a whole series or season, and allow an episode download to queue directly. Always show the Refresh episodes icon at the top right of the Seasons panel. While a refresh is running, indicate progress and prevent duplicate requests; on failure, expose Retry.

In Downloads, press Right from the sidebar to enter the selected status tab. Left and Right move across tabs, and Down enters the first available transfer action. Up and Down stay within Downloads. Up from the first transfer returns to the selected tab. Up at a tab and Down at the last transfer keep focus in place. Left and Right move between a transfer's actions. Left from the first action returns to Downloads in the sidebar. Press OK to activate an action. If the focused action disappears during a refresh, focus moves to another available action or back to the selected tab.

When a series opens, focus its selected season. Left from the Seasons panel returns focus to TV Shows in the sidebar; Right enters the selected season's episode list, and Left from an episode row returns to that season. Up from a season row moves to Refresh episodes, then Show more when available, the title action controls, and Back to TV Shows. From the episode list, Up moves through episodes to the season menu (Watched, Download, Sort), then Show more / Show less (when available), then the show menu (title actions), then Back to TV Shows. Down retraces the branch used to reach the shared controls, including the exact season action or show action; without a remembered branch, prefer the episode list. Left and Right traverse enabled actions within each menu without activating them. Disabled or unavailable controls are skipped. The separate Seasons panel retains its Refresh episodes and Show more navigation.

Live TV details keep channel selection as an inset preview. Provide Play, Record, Favorite, and Catch-up when the selected channel supports it. Do not show series watched or resume controls for live channels.

Catch-up opens with focus on the channel you launched it from. Press Left from the channel list to reach Live TV in the sidebar, or Right to enter the recordings. Press Left from a recording to return to the channel row you came from. Up moves to the previous recording. From the top recording, Up moves to the dates, where Left and Right move between date controls. Up from dates or the top channel row moves to Back. Down from Back returns to the control you came from. See [catch-up playback and downloads](verification/CORE-FEATURES.md#catch-up-downloads-and-recordings).

Live TV shows the provider channel number and logo in each row. List view hides the logo for a more compact list. The preview displays the current program and upcoming guide when the portal supplies them. Live TV starts a preview and tunes to the focused channel after a short pause. Clicking a channel in the list selects it for the inset preview; pressing Enter / Center D-pad on a channel or activating the Play channel icon expands playback. Press Back to return to the inset while the same stream continues. The inset has no transport controls.

If the media server rejects a stream request, the preview displays the HTTP status when Media3 reports it and releases the failed playback session. **Retry** requests a fresh stream.

Both clients defer the preview's guide request until playback starts or reaches a paused, ended, or failed state. Live guide refreshes and **Retry guide** wait for the shared portal session. If the wait expires or the provider fails, the last saved programmes remain visible with a reason. Retry bypasses the cache. The client reuses a failed guide response for at most five seconds.

Use **Previous channel** and **Next channel** or press Up and Down in fullscreen Live TV to cycle through the current category or Favorites in the saved Live TV sort order. See [simultaneous stream settings](verification/BROWSER.md#browser-playback-and-input) for accounts with provider limits.

At Home with no overlay open, press Back once for the Android toast “Press Back again to exit”. Press Back again within two seconds to exit. Another remote key or leaving the app cancels the prompt.

Opening a channel, movie or episode from Home starts playback. Press Back from the player to return to the Home card you opened.

Use Left and Right to move through the player controls. For seekable movies and episodes, press Up to reach the seek bar, Left or Right to seek, and Down to return to the control you came from. The player's on-screen Back button does not take directional focus; use the Back button/key to leave the player. For shows, pressing Up from the seek bar (or controls when unseekable) and Down from the playback controls jumps to the previous or next episode of the same show; movies do not cycle.

If a portal uses an `http://` URL and provides HTTP streams or artwork, enable **Allow unencrypted provider media and artwork** inside that portal's settings (**Settings → Portal Management → Edit portal**). The API connection still uses HTTPS.

For performance measurements, run the Rust server in release mode. Slow API requests (500 ms or longer) are logged by default. To diagnose stalls, stop the running server and use:

```bash
MEDIA_HUB_TRACE=1 cargo run --release --locked -p media-hub-server -- ~/.config/media-hub/server.json 2>&1 | tee media-hub-server-trace.log
```

Wait until readiness, open the affected TV page, reproduce the stall, and record the time. Capture the log from server startup through the stall, including unfinished `start` and `queued` lines. If CPU is high, run `top -H -p "$(pgrep -n -x media-hub-server)"` in a separate terminal (or `pidstat -t -p "$(pgrep -n -x media-hub-server)" 1` if installed). Named threads identify browse/history/writer and portal work.

Trace lines include epoch milliseconds, operation IDs, request method and route template, SQLite source locations, queue and execution times, catalog kind/page sizes/result counts, provider operation/page timings, portal lock waits, playback resolution, startup and invalidation events. IDs pair start/end within each subsystem; provider IDs are separate. Pending API requests log every five seconds. No raw URLs, tokens, query strings, titles, credentials or request bodies are included in these trace messages. Review any other output before sharing. Disable `MEDIA_HUB_TRACE` after collecting diagnostics to avoid verbose logging. Server diagnostics do not measure Media3 buffering or the TV rendering time after the API responds.

### Live TV compatibility playback

The player shows **Loading…** while opening a stream and **Buffering…** while waiting for media. The labels follow player state and stay short during longer waits.

Live TV opens in Media3. After a decoder error, eight seconds of continuous buffering or eight seconds without a first frame while a video track is playing, the app can retry once with libVLC software decoding on the current lease. The player shows **Opening with Android compatibility playback…** during the handoff. Switching channels starts a new Media3 session. To try libVLC manually, open a channel in fullscreen and select **Use compatibility playback** in **Playback settings**.

This fallback applies to portals with **Allow unencrypted provider media and artwork** enabled because libVLC follows redirects and playlist links internally. libVLC deinterlaces and decodes on the TV device. The server continues to issue the playback lease. The fallback supports live playback, volume, aspect and audio selection. Subtitles and seeking are unavailable in this mode.

The release includes [libVLC 3.7.8](https://repo.maven.apache.org/maven2/org/videolan/android/libvlc-all/3.7.8/) under LGPL 2.1. Build and install with `make apk-dev` and `make apk-install` to try it on an existing connection.

## Historical playback fixtures

| Action | Media |
| --- | --- |
| Open Live TV or tune **Sky Sports Main Event HD** | Packaged HLS with six MPEG-TS segments, AVC 1080p/24 and AAC |
| Tune **BBC One HD** | Public Shaka Player Angel One multi-track HLS, for network recovery |
| Tune another channel | Packaged standalone AVC/AAC MPEG-TS, looped |
| Play **Oppenheimer**, an episode, or a catch-up recording | Packaged 36-second AVC 1080p/24 MP4, distinct English and Spanish AAC tones and two WebVTT subtitle tracks |
| Play **Dune: Part Two** | Packaged 4K SDR HEVC Main 10/24 MP4 with the same audio and subtitle fixture |
| Enable **Skip test segment** in on-demand playback settings | Merge the overlapping synthetic intervals and skip from 0:08 to 0:13. **Undo segment skip** jumps back and permits that pass through the interval. |

The local fixtures are generated from FFmpeg test patterns and tones. The BBC fixture uses a public Shaka demo input and an internet connection. [Shaka Player demo](https://shaka-player-demo.appspot.com/demo/)

## Chromecast acceptance checklist

Historical fixture checklist; use the [production TV checklist](verification/ANDROID-TV.md) for the server-backed APK.

Record the Chromecast model (HD or 4K), Android build, WebView version, display resolution and refresh rate, APK SHA-256, media fixture, and observed results. Use the physical remote and capture any failures with their focused control, key sequence, and screen. Record the owner's acceptance alongside the results.

- [ ] **Launcher and visuals.** Launch from the TV launcher. Compare Home, Movies, details, Live TV/EPG, player overlays, dialogs and the four Settings sections with the [approved mockup](../mockup/README.md#validate) and [current management captures](../apps/web-ui/tests/reference/). Check text, clipping, focus outlines, spacing, and legibility at normal viewing distance.
- [ ] **D-pad and scroll.** Step through every sidebar entry and all three Home shelves. Hold directions across the catalog and channel lists, including at both ends. Confirm one activation per center press, stable focus, independent shelf scrolling, and smooth movement at the device refresh rate. From a 120 fps or faster recording, measure at least 30 key-to-visible-focus intervals and report p95 against the plan's 100 ms target.
- [ ] **Back and text entry.** Open a scrolled Home card and a filtered Movies item. Back restores the preceding screen, filter, focused card and scroll. Open category management and a profile editor. Enter text using the TV keyboard, dismiss the keyboard, and press Back again to close the dialog and restore its opener. Check the profile popover and all four Settings sections.
- [ ] **Embedded and fullscreen.** Tune Sky and a standalone TS fixture. Check motion, audio, letterboxing, corners and cropping beside the channel list. Move up and down with the embedded preview visible. Enter fullscreen and use Back to restore the embedded layout without restarting playback. Switch channels rapidly and confirm the latest selection owns the surface and audio.
- [ ] **On-demand playback.** Play Oppenheimer. Pause, resume, seek with both ten-second buttons and the timeline, change rate/aspect, switch between the two distinguishable audio tracks, and select each subtitle language and Off. Inspect overlays and captions in embedded and fullscreen layouts. Test the segment skip and undo on this fixture.
- [ ] **Recovery and lifecycle.** Disconnect Wi-Fi during BBC playback, wait beyond the buffer, restore Wi-Fi and test automatic recovery or the Retry button. Test app background/foreground, sleep/wake, audio route changes, and Back to exit. Confirm no audio plays in the background and that completed or stopped sessions release playback.
- [ ] **Codec and stability.** Verify AVC at 1080p and HEVC Main 10 at 4K on models that support it. Note decoder name and dropped frames where available, and watch for persistent judder, subtitle errors or audio drift. Run a longer session that includes repeated channel changes, fullscreen transitions and seeking.

[Implementation and verification record](verification/ANDROID-FEASIBILITY.md)

## Release deployment

See [release APK signing and Google OAuth production](ANDROID-RELEASE.md) for the signed sideloading build, upgrade and account authorization instructions.

### YouTube channel actions

Right from a subscription enters the video grid or list. Up from its first row reaches Channel actions. Use Left and Right to reach Favorite, Mark latest watched and the Add or Remove from Watch Next toggle. Subscriptions are opt-in. A tracked channel starts with its newest upload if you have watched none. After you mark an upload watched, Home offers the first unwatched upload published after the furthest watched upload. Membership survives catching up. On Home, long-press a YouTube card to mark that video watched or remove its channel from Watch Next. For an individually queued video, removal affects only that video. Normal selection opens the video externally.

### YouTube playback handoff

Android TV tries installed SmartTube variants first, followed by PipePipe (F-Droid, package `InfinityLoop1309.NewPipeEnhanced`), then official YouTube (TV/mobile). An unavailable app or failed intent launch falls through to the next candidate. Media Hub marks the video watched only after a successful external handoff, not after confirming playback completion. Browser playback still opens official YouTube. To check the PipePipe package on an emulator/device, run `adb shell pm list packages | grep -i newpipe`. Verify handoff with SmartTube installed, with only PipePipe installed, and with only official YouTube installed.

### Adult channel visibility

Live TV adult-content classification is automatic, using provider flags and category names. Manage visibility through Settings → Profile Management → Enable adult channels, protected by the global parental PIN. Edit categories only manages ordinary category visibility, independent of parental access. No manual classification overrides are supported.

Live TV uses a red record circle for Start recording. In Downloads, a running live recording has a red stop square and Stop recording action. Movies, episodes and catch-up retain download icons. The existing transfer workflow is unchanged.

### YouTube browsing

All subscriptions and Favorites show the latest available upload from each applicable channel. Recently played orders these rows and the subscriptions list by the last successful YouTube launch for each channel. Within a channel it orders videos by their own launches. Ordering applies to loaded results as pages arrive. Use Last update for newest uploads first. Launch tracking starts with this update because older watched flags also include manual changes. Unwatched only hides watched latest uploads without substituting older videos. Individual channels retain full paged uploads; aggregate search filters latest uploads locally, while global Search can still search YouTube. Favorites are channel-level only; legacy video favorites are ignored and removed on the next channel favorite update. Watch history and Watch Next behavior are independent.

### Catch-up verification

The server checks yesterday's archive for advertised catch-up channels in categories enabled by at least one profile daily at 04:00 server-local time (configure `MEDIA_HUB_CATCHUP_REFRESH_TIME=HH:MM` in .env; set the container's TZ if needed). A missed daily scan is started after startup once the configured time has passed and cached channels exist. Results persist in SQLite per portal and channel. An empty successful response hides the Catch-up badge and list entry; errors preserve the last result. Unknown channels retain the provider flag. Use the refresh icon in Catch-up channels to start the same scan immediately. Scans are deduplicated, yield the portal lock between pages, stop as soon as a recording is found, and wait at least one second between archive page requests per account. Browsing a day no longer triggers verification of other days.

Catch-up headers remain fixed above independently scrolling channel rows. When focused entries are removed, keyboard focus follows the next surviving entry, the previous entry at the end, or the parent controls if the collection is empty.

For bridge cancellation, playback timeouts and the on-device hardening checklist, see [hardening verification](verification/HARDENING.md#qualification-procedure).
