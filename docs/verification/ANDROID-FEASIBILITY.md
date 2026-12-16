# and implementation and verification

## Baseline

The repository baseline is `a3dcb37bc7047cca8119118c100f0fae2cebd392`. The approved mockup is `4c02eb116d380f369c757367d0bfac19ed171a29`, with identical mockup content at the repository baseline. The original Figma exports stay in `mockup/references`. Current renders for the redesigned management screens and new Local Library screen are pinned in [the shared UI tests](../../apps/web-ui/tests/reference/).

| Lockfile | Baseline SHA-256 |
| --- | --- |
| `mockup/package-lock.json` | `d476d6710d8bd408943f2f737193a6870cd804aed37f642ed607ee65a2860773` |
| `Cargo.lock` | `26fdae61773d37b818ab43fbea2a3fb1005049edbf3bef5ce0c4f16cceb34675` |
| `uv.lock` | `ba4f0244af01ad386548f27f700ed964aac6ef587783937aa61ed8771ed09ce1` |

On December 8, 2026, the original mockup built and passed eight Playwright tests, including 22 screen renders and five dialog comparisons. The Python/Textual reference passed 31 tests. The Rust backend passed 51 tests. The opt-in FFmpeg and HTTP integration test passed separately. The full workspace run passed 53 tests, with three opt-in tests excluded from that run. The Rust providers continued to use the [documented protocol](../PROTOCOL.md) and fixtures. No live portal accounts were used for A0/A1.

The client and build require no database migration. For an eventual server migration, stop legacy processes that might write to the database, back up the GTK data directory (`${XDG_DATA_HOME:-$HOME/.local/share}/iptv-player`) and use a copy of `library.sqlite` for rehearsal. Prefer SQLite's online backup operation when the source must stay open. Protect the backup because the directory can also contain portal settings. Restore to a separate location first and check the database integrity, schema version and representative favorites and progress before any production switch. [Database history](../DATABASE.md)

## Implementation

The shared React app ports the approved components and CSS. Its presentation state includes per-entry catalog filters, focus identity and scroll offsets. `DataAdapter` supplies a catalog snapshot and resolves playback descriptors. The [proposed HTTP and WebSocket contract](https://github.com/vm75/media-hub/blob/4a008e8d4011902f3b7a9f8ce8109cf1203ff6c5/docs/ANDROID-TV-FIRST-IMPLEMENTATION.md#api-contract-initial-proposal) remains the draft for the server integration. Fixture preferences and playback progress are stored in the WebView profile.

The Kotlin host loads bundled assets from a trusted WebView origin and forwards commands through an origin-scoped message listener. A playback generation identifies commands and state updates. Media3 initializes on the first playback request and handles decoding, audio focus, tracks and cue rendering. If the WebView renderer exits, the host releases the current playback session and offers Retry to reopen the app. A native SurfaceView sits beneath the transparent video region. React measures its viewport and clipping in CSS pixels and sends the effective scale and position to Kotlin. Fullscreen uses the same session and changes its layout. The TV bundles Liberation Sans to match the approved mockup’s Linux browser fallback. React owns the playback controls and uses snapshots with playback state, seekability, position, duration and available tracks. [Implementation contracts](../../apps/web-ui/src/contracts.ts)

## Re-run checks

```sh
npm --prefix apps/web-ui ci
npm --prefix apps/web-ui run build
npm --prefix apps/web-ui test

# Run the approved mockup checks as in Android TV CI.
npm --prefix mockup ci
npm --prefix mockup test
```

Install Chromium with `npm --prefix apps/web-ui exec playwright -- install chromium` or set `PLAYWRIGHT_CHROMIUM_EXECUTABLE` to an existing Chromium. The five pinned pixel comparisons were captured using Playwright Chromium on Linux with the reference fonts available.
The management screenshots retain the original sidebar brand layout for comparison with the frozen references. The shared TV and production browser tests verify the version subtitle separately.

## YouTube and SponsorBlock

| Capability | Android TV A1 | Future browser qualification |
| --- | --- | --- |
| Official YouTube playback | Candidate paths are an official app handoff and an isolated IFrame integration. Neither path is implemented or verified on hardware in A1. | Qualify the official embed or browser handoff after Android acceptance. |
| Accounts, subscriptions and phone queue | Fixture UI only. YouTube's own TV pairing interoperability remains unverified. | Deferred with account and server work. |
| SponsorBlock lookup and auto-skip with YouTube | Unavailable. Metadata access and player behavior are separate qualification questions. | Same policy gate. |
| Segment handling on owned media | Synthetic intervals exercise validation, merging, seek gating and undo on the on-demand fixture. | Shared segment code is available for the browser adapter. |

The IFrame API exposes playback state and seeking. The embed must support a valid client identity, including the HTTP Referer or equivalent identification. An absent identity can cause error 153, and individual video owners may disable embedded playback. Google documents using an app-ID HTTPS Referer for native embeds. Its Android Media Integrity integration can also attest the package and signing identity. Keep any embed in a separate WebView without access to the IPTV bridge and qualify it with the eventual distribution signing key. A future integration should preserve YouTube controls, branding and ads and test D-pad traversal inside the player or official handoff. [YouTube IFrame API](https://developers.google.com/youtube/iframe_api_reference), [Required minimum functionality](https://developers.google.com/youtube/terms/required-minimum-functionality)

SponsorBlock exposes both video-ID lookup and hash-prefix lookup. That capability does not establish permission to modify YouTube playback. Automated skipping against the official player remains disabled pending a confirmed permitted integration. The owned-media fixture consumes synthetic intervals locally and makes no SponsorBlock API calls. [SponsorBlock API](https://github.com/ajayyy/SponsorBlock/wiki/API-Docs), [YouTube policy guidance](https://developers.google.com/youtube/terms/developer-policies-guide)

## Built artifact and automated checks

- Debug APK `org.stalker.tv` 0.1.0, SHA-256 `251b7af8767c592eb020d1135697c02c02e786058b0910537f52da7e8748ef26`. Gradle assembled and linted the APK with no lint errors. Lint reported dependency/version and resource advisories. Android SDK checks verified signing, alignment and the Leanback launcher entry.
- Chromium loaded the UI assets extracted from the APK at the Android asset URL and opened Live TV with directional input. The shared UI passed all eight original Playwright tests and ten additional tests covering the frozen management visuals, focus and Back, the bridge's playback commands and stale-event handling, and owned-media segment logic.
- FFmpeg decoded the packaged progressive, MPEG-TS and HLS fixtures. FFprobe verified the 1080p AVC and 4K Main 10 HEVC fixture streams and English and Spanish AAC tracks. The public HLS master playlist responded over HTTPS.

## A1 acceptance status

The Android 16 x86-64 TV emulator installed both APK builds. The first software WebView renderer crashed before Home appeared. The recovery build installed with direct SwiftShader, and its screen remained blank during the startup check while the emulator logged an invalid color buffer. Native playback and surface composition tests remain pending. The host now releases the playback session after a renderer exit and offers a native Retry action that creates a fresh WebView. [Android renderer recovery](https://developer.android.com/develop/ui/views/layout/webapps/handle-termination)

The [Chromecast acceptance checklist](../ANDROID-TV.md#chromecast-acceptance-checklist) is pending a connected Chromecast and physical remote. Browser automation exercises the React side of the bridge and cannot establish hardware video composition, D-pad latency, decoder performance, or TV keyboard behavior. Server and desktop milestones remain gated on the Chromecast results.

## WIP follow-up (base `e04b7e4`)

The source review found that Back from fullscreen left focus on whichever control was last used, rather than on the fullscreen opener. The follow-up remembers the exact opener for both live and on-demand playback, including the on-demand header and footer buttons. It preserves the existing Media3 session. The native keyboard request is posted after the DOM key event and is ignored for a destroyed or unfocused WebView. Browser regression assertions cover repeat suppression, retained text focus, fullscreen bounds, return to embedded bounds and focus after using another control. These changes have not been executed or built in the follow-up environment; earlier test counts and APK hash above describe the historical build, not this revision.

### Emulator rendering investigation

The existing evidence (renderer crash, then invalid color buffer and a blank screen with SwiftShader) is consistent with a graphics/compositor problem but does not establish its cause. Packaged assets loading in Chromium does not prove Android WebView rendering works. No rendering mode or Media3 surface type was changed without device evidence. The host now logs the WebView provider/version, bundled page completion and renderer exit details to distinguish navigation from renderer failure.

On an Android SDK-equipped host, cold boot the same TV AVD separately with `-gpu host` (when available) and `-gpu swiftshader`; if supported, repeat with `-feature -Vulkan`. Compare against a fresh TV AVD with a supported, updated WebView. Do not use `-wipe-data` on a device with needed fixture state. See [Android Emulator troubleshooting](https://developer.android.com/studio/run/emulator-troubleshooting).

```sh
emulator -version
emulator -list-avds
# In separate runs, replace TV_AVD with the AVD name:
emulator -avd TV_AVD -no-snapshot -gpu host
# or: emulator -avd TV_AVD -no-snapshot -gpu swiftshader
adb shell dumpsys webviewupdate
adb logcat -c
adb shell am force-stop org.stalker.tv
adb shell am start -n org.stalker.tv/.TvActivity
adb shell input keyevent KEYCODE_DPAD_RIGHT
adb exec-out screencap -p > tv-startup.png
adb logcat -d -v threadtime > tv-startup.log
```

Inspect the `StalkerTv`, Chromium, SurfaceFlinger and graphics messages alongside the screenshot. If page completion is logged but pixels are missing, compare an opaque WebView-only reproduction against the existing transparent WebView and native surface on the same AVD before changing production composition. If no page completion is logged, inspect asset requests and renderer startup first. Only after Home renders, run the playback and remote checklist. Do not treat a screenshot of Chromium outside Android as a native pass.

**Pending:** fresh shared UI/reference Playwright runs, Gradle assemble/lint, signed APK, emulator rendering and native Media3 playback, overlays, track selection, keyboard dismissal/Back, and the entire physical Chromecast checklist. The follow-up environment lacked the Android SDK, emulator, repository checkout/network access and installed JS dependencies. A0 baseline remains recorded; A1 remains open and A2/desktop remain blocked.

### Physical Chromecast smoke-test report (December 8, 2026)

The owner reported the app working on Chromecast with Google TV, with a YouTube error and some minor issues that can be fixed later. Android TV OS 12 was reported during installation troubleshooting. The APK hash, exact source revision, model, WebView version and individual checklist results were not supplied. This is positive user-reported basic real-device feasibility evidence, not a recorded pass of every acceptance item. YouTube playback remains intentionally unavailable in A1; account and playback integration remain deferred. The unspecified minor issues still need reproduction details. The emulator failure and individual device checks remain unverified.

The first Android TV CI run ([48141901891](https://github.com/vm75/iptv-player/actions/runs/48141901891)) failed at SDK setup because `sdkmanager` was not on PATH; build, lint and browser checks did not run. The workflow now explicitly sets up Android command-line tools before installing Platform 36. A successful rerun is pending. A1 full acceptance remains open until the relevant checks are recorded; no A2 or desktop work has started.

CI run [48156093201](https://github.com/vm75/iptv-player/actions/runs/48156093201) successfully assembled and linted the debug APK and published the APK/checksum artifact. Shared UI tests: 10 passed, one failed (Home shelf scroll restoration: 216px sampled before activation, 232px restored). The test sampled an in-flight smooth scroll before the route captured its position; the follow-up waits for the scroll to settle while retaining exact offset and focus assertions. This diagnosis is provisional until the rerun passes. The approved mockup parity suite was skipped in that run. The workflow now runs it independently of shared test failure when Chromium installation succeeds. Full A1 validation remains open.

## A1 acceptance decision (December 8, 2026)

CI [48158202374](https://github.com/vm75/iptv-player/actions/runs/48158202374), at `9e0d9535da4da68ba872a89f1e64e87eaa19cb57`, passed Gradle assemble/lint, APK artifact upload, all 11 shared UI tests and all eight approved mockup parity tests. The earlier scroll-restoration test passed after waiting for the animation to settle. The debug APK and checksum are available from that run's `android-tv-debug` artifact.

Following the owner's positive Chromecast smoke test and decision to merge the A1 work and move to the next phase, A1 is accepted for progression to A2 with documented exceptions. This supersedes the earlier open-gate status, not the historical test records. The emulator WebView rendering issue, exact device/APK identity, detailed physical-device checklist (including keyboard, native media composition, tracks, recovery, performance and stability) and unspecified minor UI issues remain outstanding; do not report these as passed. Carry them forward to the Android TV integration and release qualification milestones. YouTube and SponsorBlock integration were deferred; the current roadmap schedules them for A5.1 subject to the capability and policy gates. The browser now serves as the desktop client; see the [current roadmap](https://github.com/vm75/media-hub/blob/4a008e8d4011902f3b7a9f8ce8109cf1203ff6c5/docs/ROADMAP.md). No A2 implementation is included in this change.
