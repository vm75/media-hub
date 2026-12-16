# YouTube external playback

**Accepted December 9, 2026.** The owner confirmed completion of fresh phone authorization, SmartTube preference, and live cross-profile isolation. Known issues remain tracked in the [backlog](../KNOWN-ISSUES.md).

CI for implementation commit `1079bfd` passed: [Browser client](https://github.com/vm75/iptv-player/actions/runs/48390786361), [Android TV](https://github.com/vm75/iptv-player/actions/runs/48390786175), and [A2 server](https://github.com/vm75/iptv-player/actions/runs/48390786200).

## Setup

Create a Google Cloud project, enable YouTube Data API v3, configure the consent screen, add your account as a test user if necessary, and create an OAuth client of type **TVs and Limited Input devices**. Configure the Rust server using:

```sh
export MEDIA_HUB_YOUTUBE_CLIENT_ID='<TV client ID>'
export MEDIA_HUB_YOUTUBE_CLIENT_SECRET='<TV client secret>'
export MEDIA_HUB_YOUTUBE_TOKEN_KEY='<64 hex characters>' # generate once with openssl rand -hex 32
cargo run --locked -p media-hub-server -- ~/.config/media-hub/server.json
```

Use the same encryption key at every restart. Google device authorization uses the verification URL shown in the app. Connect from Settings → YouTube on the intended IPTV profile, scan the QR or visit the displayed Google URL, enter the code, and approve read-only access. See [per-profile credential migration and recovery](CORE-FEATURES.md#youtube-migration).

## Manual verification

- Authorize on a phone without opening a TV browser. Verify shared account status from a second configured client and after server restart.
- Open YouTube, inspect subscriptions and global newest-first unwatched feed, browse a channel, search and toggle hearts.
- Verify the latest upload from each subscribed channel appears automatically in Watch Next if unwatched. Older uploads do not replace a watched latest upload. Explicitly queued older videos remain supported. Launch on Android TV with SmartTube installed, then test official YouTube without SmartTube. A launch failure must not mark watched.
- Verify that a launched video disappears from the feed and Watch Next, remains in its channel, can be marked unwatched, and never appears in Continue Watching.
- In a browser, verify the official YouTube opens in a new tab. Repeat with pop-ups blocked.
- Verify profile isolation and synchronization between clients using the same profile.
- Smoke-test Stalker browsing and playback.

## Deployment validation — December 9, 2026

Tested the release server with the existing authorized YouTube account, Chromium against the deployed browser build, and a Chromecast running Android 14 and WebView 158. The installed debug APK matched SHA-256 `d5da75f7f0d6c35feb407d1458fe22b294999458ea4ce473e5c81b40e582817a`. ADB drove the TV checks.

| Check | Result |
| --- | --- |
| Existing authorization after restart | Passed. The configured owner grant remained connected and loaded three real subscriptions. |
| Subscription feed, channel browsing, search and favorites | Passed in the browser. The Chromecast also loaded the real subscriptions and video thumbnails. |
| Automatic Watch Next | Passed against the live API. An unwatched latest upload appeared automatically. Marking it watched removed it without promoting an older upload. A manually queued older video was also tested. |
| Browser handoff and blocked pop-ups | Passed. The official watch destination opened in a new tab. A simulated blocked pop-up left the video unwatched. |
| YouTube handoff on Chromecast | The official app opened and recorded the launch during the initial check. After adding `app.smarttube.fdroid` to the preference list, the patched APK opened SmartTube's playback activity with both apps installed. The test video remained unwatched after returning from SmartTube. |
| Watched state and synchronization | Passed for two tabs using the same profile. Launch removed the video from the global feed and Watch Next. The channel retained the video with its watched mark. Marking it unwatched restored it to the feed. The video did not appear in Continue Watching. The test restored the previous app flags. |
| Device authorization and live profile isolation | The owner confirmed both checks after the initial deployment run. The shared UI fixtures cover the QR and failed handoff paths. |

The Rust workspace suite, 32 shared UI and Android bridge tests, and five production-browser tests each in Chromium and Firefox passed. The handoff test verifies the watched update and checks the refreshed feed after closing the YouTube tab. See [known issues](../KNOWN-ISSUES.md) for the clipped dialog button and TV keyboard behavior.

The SmartTube F-Droid recheck used APK SHA-256 `5a1c201f3c3d80d66571974fbdbf78e351a4215adc948beea32e343914726c2b`. Android APK assembly and lint passed.

The external application owns playback, ads, resume and SponsorBlock. Media Player records a successful launch, not playback completion. External activity is not synchronized. This is not a claim of YouTube API policy approval; review applicable developer terms before distribution.

For production OAuth publishing and persistent server configuration, see [Android release and Google OAuth production](../ANDROID-RELEASE.md#2-move-youtube-oauth-from-testing-to-in-production) and [server deployment](../DEPLOYMENT.md).
