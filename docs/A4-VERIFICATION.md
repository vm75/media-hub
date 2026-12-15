# A4 — Browser Client Foundation

A4 adds a browser client for the server-backed Android TV workflows accepted in [A3](A3-VERIFICATION.md). The GTK and Python clients remain reference implementations. The browser and Android TV use the same React screens, Rust API and playback lease lifecycle.

## Build, serve and test

From the repository root:

```sh
npm --prefix apps/web-ui ci
npm --prefix apps/web-ui run build:browser
cargo build --release --locked -p media-hub-server
```

Set `web_ui` in the private server JSON to the absolute path of `apps/web-ui/dist-browser`, or to a path relative to that JSON file. Start the server using the [existing deployment instructions](A2-VERIFICATION.md#configuration-and-operation). Open its HTTPS origin in a browser and use an administrator-provisioned client token. For local testing, browsers also permit a loopback HTTP origin. A reverse proxy must preserve the public Host and support WebSocket Upgrade on `/api/v1/browser/events`. Forward the browser artwork and stream routes to the same backend. Preserve Range requests and avoid buffering stream responses. Omit or redact `/api/v1/browser/stream/` paths in access logs because they contain temporary playback tickets.

The browser connects to the origin that served the app. Password sign-in persists across browser and server restarts using an HttpOnly cookie. The browser stores the connection label and ID separately and uses the ID to select the cookie for REST and WebSocket requests. Legacy provisioned tokens stay in the tab's session storage and use bearer authentication. The server checks the selected profile on both transports. Android TV keeps its native credential storage and bridge.

To sign out of a password connection, select **Choose connection**, then **Remove** on that saved connection. If a browser clears its site data or the server rejects a saved grant, the client returns to sign-in. See [password setup and recovery](A5.2-VERIFICATION.md#password-setup-and-recovery-replaces-password-file-configuration).

Re-run the production-browser verification against the built server and synthetic portal:

```sh
cargo build --locked -p media-hub-server
npm --prefix apps/web-ui run build:browser
npm --prefix apps/web-ui exec playwright -- install chromium firefox
npm --prefix apps/web-ui run test:browser
MEDIA_HUB_BROWSER_TEST_FORMAT=webm npm --prefix apps/web-ui run test:browser -- --browser=firefox
```

The test fixture requires Python 3 and FFmpeg with libx264 and libvpx. The [browser workflow](../.github/workflows/browser.yml) runs Chromium with H.264 MP4 and Firefox with VP8 WebM. The local Firefox runtime advertised no H.264 support, so it uses the WebM fixture. Run [Android TV verification](A3-VERIFICATION.md) separately for Media3 and the physical remote.

## Watch Next and client version

Verify that the sidebar displays the client build version. Add a show from its details and confirm the button remains selected after catching up. Mark the furthest episode watched with an earlier gap, then refresh after a new episode is available. Only the later episode should appear on Home. Repeat subscription opt-in and removal from Home with YouTube. The production suite covers the series and Continue Watching transition with a synthetic portal and uses synthetic responses for YouTube.

## Browser playback and input

- The server relays catalog artwork and eligible media over the browser’s own HTTPS connection. Configure the portal URL as usual. For playback, the server follows links issued by the portal to publicly reachable media hosts on standard HTTP(S) ports. When the portal supplies an HLS playlist on a public port of 1024 or higher, the relay also accepts that exact origin for the playlist and its resources. The relay applies the provider User-Agent and forwards byte ranges for seeking. Playback tickets expire with the lease. Unencrypted provider traffic is confined to the server-to-provider leg.
- An operator can approve an additional private or nonstandard-port media origin using the account’s optional `browser_media_origins` array in the private server JSON. An origin consists of a scheme, host, and optional port. Playback uses only the URL from an active lease and validates redirect destinations and public DNS results before connecting. Relayed artwork must come from a visible catalog entry or its matched logo. The server accepts explicitly configured origins and public HTTPS artwork hosts on the standard port.
- Live TV, Movies and TV Series show counts from the server’s cached catalog for the selected profile. Live TV shows the provider’s channel numbers and logos, and series details show season and episode counts. Clicking a channel keeps it in the inset preview; pressing **Enter** / Center D-pad on a channel or clicking **Play channel** expands playback. The preview uses the portal guide for current and upcoming programs. Both clients use the same screens.
- Browser catalog artwork and shared channel-logo fallback downloads use the server’s bounded disk caches. The iptv-org index requires no account or API key. See [server artwork and counts](A2-VERIFICATION.md#catalog-artwork-and-counts) for freshness, matching and origin rules.
- The browser uses its own decoder. Test containers and codecs with the authorized provider. The server rewrites HLS playlist and segment references into lease-scoped URLs. The browser uses native HLS or hls.js with Media Source Extensions. Codec support depends on the browser. The server does not transcode media. See the [browser compatibility fallback](#browser-compatibility-fallback) for Live TV.
- **Allow multiple simultaneous streams** is enabled by default for each portal. Clear it under **Settings → Portal Management → Edit portal** if the provider limits concurrent streaming. With the setting off, playback, recording, and downloads share one stream slot. Existing streams may finish, and new streams wait until the slot is free. The server reads the same policy from `allow_multiple_streams` in portal settings.
- Fullscreen Live TV has **Previous channel** and **Next channel** controls, and Up/Down also cycle channels. They wrap through the category or Favorites list used to open the player, using the last Live TV sort and any active channel filter. For shows, Up from the seek bar (or controls when unseekable) and Down from the playback controls jump to the previous or next episode of the same show; movies do not cycle, and the player's Back button does not take keyboard focus.
- The browser attempts preview playback with audio and retries muted if autoplay with audio is blocked. HLS quality is selected by the player. **Play channel** expands the current session and exposes Play/Pause and Mute/Unmute controls. Audio and subtitle selection depends on track information the browser exposes. A playback failure stays visible until retrying or changing channels. The browser closes the failed lease so Retry can request a fresh stream. It also closes playback when leaving the page. If the tab crashes or cleanup cannot reach the server, the idle lease expires after about two minutes.
- Tab, Enter and mouse clicks operate the standard controls. Left and Right stay within the toolbar or content area. Use Up and Down to move between them. Tab and arrow navigation skip per-item favorite toggles. The YouTube subscriptions list shows channels directly, with video filtering in the toolbar. Escape closes overlays or returns to the preceding screen. A narrow layout opens navigation from the header. Android TV continues to use native surfaces and its remote-specific focus and input behavior.

## Shared UI specification

Use the [interactive mockup](../mockup/README.md) and its current captures as the visual baseline.

- Use the shared sidebar, headings, panels, spacing, type scale, and focus indicators. Shelf rows scroll independently. On narrow browser widths, open the sidebar from the header.
- On the browser, episode cards in Continue Watching and Watch Next use the parent series poster when an episode image is unavailable.
- Local server check with a 42,673-item catalog: Watch Next fell from 812 ms to 46–53 ms with all three Home shelves requested concurrently. All three response bodies matched the baseline. Both visible series posters were present in the disk cache and repeat requests returned in 3–5 ms.
- With 5,000 unrelated series and 50,000 cached episodes in a synthetic catalog, four library reads across Recent and Continue Watching took about 5 ms total, down from 239 ms. These views use indexed lookups from the profile's watch records.
- Keep view, sort, and Pin favorites controls together in the browse header. YouTube uses the same toolbar and includes All subscriptions and Favorites in its sidebar. Category dialogs list available categories directly. Grid favorite hearts show state. Expose the favorite action from cards and rows with a remote hold, long press, or browser context menu. List and detail controls remain directly actionable.
- Expanding a channel keeps its playback session, and Back restores the channel row. Player capability controls reflect the active platform and stream.
- The backend defines catalog ordering, portal-wide favorites and profile-specific watch state. Shared screens own layout, navigation and focus. Platform adapters handle credential storage, player capabilities and device input. Exercise common workflow changes in both clients.

## Acceptance

**Accepted December 9, 2026 for progression to A5.1.** The owner reported most functional checks validated, all automated checks successful and accepted the [known issues](KNOWN-ISSUES.md) for deferral. Specific remaining unchecked manual/release checks below are not claimed as passed.

CI for implementation commit `d764b50` passed: [Browser client](https://github.com/vm75/iptv-player/actions/runs/48319707191), [Android TV](https://github.com/vm75/iptv-player/actions/runs/48319707201), and [A2 server](https://github.com/vm75/iptv-player/actions/runs/48319707225). The browser push workflow [also passed](https://github.com/vm75/iptv-player/actions/runs/48319695356).

Automated verification covers the server-served entry, grant validation, events, profiles, HTTP artwork, cached external channel-logo fallback, category counts, channel numbers, ranged same-origin browser playback and lease release against synthetic media, catalog interaction and a narrow viewport.

Local verification passed four production-browser tests each in Chromium and Firefox, 28 shared UI and Android bridge tests, nine standalone mockup tests, nine shared preview parity tests, 58 Rust tests, 31 Python tests, and both synthetic A2 server modes. APK assembly passed locally. The Rust suite skipped its opt-in transfer test.

The browser relay passed Chromium and Firefox fixture tests for HTTP poster decoding, provider User-Agent forwarding, ranged playback, and rejecting a stream ticket after lease closure. Chromium also played a nested HTTP HLS fixture through the relay, and the segment URL expired when playback closed. The A4 single-stream policy returned the active-playback error to a second grant. The configured portal's Movies and TV Series poster samples returned JPEG through the local backend.

AMC HD played in Chromium against the running local server with the configured portal. The portal supplied an HTTP HLS playlist on port 6061. The relay fetched complete playlists, Chromium advanced playback, and returning Home released the session.

### Deployment recheck — December 9, 2026

The production browser and the Chromecast showed matching Live TV, Movies and TV Series counts for the selected profile. The Chromecast showed provider channel numbers, decoded fallback logos, long channel names contained within their artwork cards, and season and episode counts. The Live TV inset displayed the cached current and upcoming guide after an upstream refresh failed. The live guide exposed provider entity fragments in two program titles.

AMC HD advanced in Chromium against the configured portal. On the Chromecast the playback clock advanced and Back exited fullscreen and restored focus to the AMC HD row. Device captures showed an intermittently black or partially obscured picture, so video rendering on the Chromecast remains open. See [known issues](KNOWN-ISSUES.md).

- [ ] Open the deployed HTTPS browser application and verify grant entry, reload, profile selection, and same-origin WebSocket resync.
- [ ] Verify representative live, movie and episode streams on the supported browsers against an authorized portal. Confirm artwork, seek, tracks where available, resume, and lease cleanup. Record specific incompatible sources and browsers.
- [ ] Compare browser and Android TV screens with the mockup at the intended widths. Check mouse, keyboard, narrow navigation and the physical remote.
- [ ] Confirm A3 release checks carried forward in the [A3 record](A3-VERIFICATION.md) for Android TV.

## Browser compatibility fallback

Live TV starts with normal playback. When hls.js rejects every variant for codec compatibility or the browser reports a video decode error, the browser retries once on the existing lease. **Converting on this device…** indicates that a local worker is preparing the stream. The fallback is experimental and can increase startup time, battery use and client CPU load. It does not address network failures or stale playlists.

- The browser downloads the same-origin FFmpeg WebAssembly asset on first use (about 32 MB uncompressed). Its hashed URL allows caching. The browser processes one MPEG-TS segment at a time, deinterlaces flagged video, and encodes H.264 at up to 480 lines with the first audio track in stereo AAC. The existing HTML player handles synchronization and controls.
- This requires a browser with WebAssembly, Media Source Extensions and H.264/AAC playback support. It targets ordinary, unencrypted HLS with MPEG-TS segments and muxed tracks. Separate renditions, fragmented MP4, byte ranges and low-latency parts are unsupported. Each segment must fit within 16 MiB and complete within 20 seconds including worker startup. Changing channels or leaving playback terminates the worker.
- The server serves the worker and its WebAssembly file as static assets. Preserve the worker script's Content Security Policy and the `application/wasm` MIME type through the reverse proxy. No provider URLs or credentials are passed to FFmpeg. The browser build uses [@ffmpeg/core 0.12.10](https://www.npmjs.com/package/@ffmpeg/core/v/0.12.10) (GPL-2.0-or-later). The Android APK excludes these assets.
- To verify locally, run `npm --prefix apps/web-ui ci` and then `make run-server`. Reload the browser tab. Check a normally playable channel first, then channels 198 and 265 if available. Watch for at least two minutes, check lip sync and buffering, switch channels during conversion and confirm the old worker exits. Verify a normal channel still plays without a worker.

## Live channel compatibility investigation, December 14, 2026

The owner reported a manifest codec error in Chrome and Firefox for channel 198, plus a stall on Chromecast. Channel 265 failed to decode in Chrome and played in Firefox. Sequential probes used one authorized playback lease at a time. Playlists and segments for both channels returned HTTP 200.

| Channel | Advertised and observed format | Local Chromium sample |
| --- | --- | --- |
| 198 | The only variant advertised `avc1.640028,ac-3`. Segments contained interlaced H.264 High at 1920×1080 and six-channel AC-3. The playlist included discontinuities. | hls.js rejected the manifest. Converting only audio to AAC exposed a video decode failure. |
| 265 | Interlaced H.264 High at 720×576 with MP2 audio. The master advertised 1024×576 and only `avc1.64001e`. | The video decoder failed with both original and AAC audio. |

The local test replayed three in-memory segments per channel through hls.js in Chromium. Both samples advanced past two seconds with decoded audio after deinterlacing and encoding to progressive H.264 with stereo AAC. Both failed on video packets when the original video was retained. The test used finite playlists and did not isolate which video bitstream feature caused the failures.

The subsequent [browser fallback](#browser-compatibility-fallback) test used the production UI and four fresh, in-memory segments per channel. Each provider lease was closed before local replay. Chromium advanced 8.1 seconds on channel 198 and 8.8 seconds on channel 265, crossing a segment boundary with decoded audio and 480-line video. Both tests used one browser playback start. Sustained live playback, audio sync, Firefox fallback and physical Android TV behavior remain unverified.

For channel 265, Firefox is the confirmed workaround on the reported setup. For channel 198, try another provider variant with progressive H.264 and AAC if available.

Channel 198 also returned an unchanged four-segment playlist across three reads spanning 14 seconds, with a program timestamp several minutes behind. A stalled source can exhaust the player buffer. Confirm sustained playlist advancement and inspect device playback logs before attributing the Chromecast failure to a specific decoder.
