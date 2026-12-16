# Known issues and deferred work

A4 is accepted for progression on December 9, 2026. The owner reported most workflows validated and CI successful, with the following exceptions deferred. This is a living backlog for both production clients. Do not report an issue as fixed until its applicable verification passes.

| ID | Observation | Follow-up |
| --- | --- | --- |
| A4-K01 | Browser codec failures and intermittent Live TV stalls. See the [channel 198 and 265 investigation](A4-VERIFICATION.md#live-channel-compatibility-investigation-december-14-2026). | Verify sustained [browser-local conversion](A4-VERIFICATION.md#browser-compatibility-fallback) on affected channels and verify the [Android libVLC fallback](ANDROID-TV.md#live-tv-compatibility-playback) on a physical Chromecast. Provider-side stalls may still prevent playback. |
| A4-K02 | Android TV and browser screens do not always match the mockup. | A5.3 UI fixes: inventory discrepancies and align with the mockup. |
| A4-K03 | Navigation problems affect both clients. Downloads D-pad entry and movement were verified for v0.1.6. | Continue the A5.3 review of navigation, Back and scroll restoration on other screens. See [Downloads verification](A3-VERIFICATION.md#v016-downloads-verification). |
| A4-K04 | Some movies and shows have missing thumbnails. For the cases checked, both the cached portal catalog and detail records lack artwork, so the clients have no image URL to fetch. | A5.7 hardening: assess fallback artwork for titles without a source. Investigate relay, cache, and rendering failures for titles with a supplied URL. |
| A4-K05 | Some provider accounts may limit concurrent streams. Media Hub now allows simultaneous streams by default and supports a [per-portal single-stream setting](A4-VERIFICATION.md#browser-playback-and-input). | Verify simultaneous playback on the authorized provider account. |
| A4-K06 | Browser navigation history was empty. | A5.2a integrates browser Back/Forward with route and focus restoration; acceptance pending browser regression and manual verification. |
| A4-K08 | The configured Stalker provider does not supply channel logos. Unambiguous iptv-org matches now provide cached fallback logos. | The authorized portal matched BBC News HD and CNN International. BBC ONE (UK-HD) used the text fallback. Check matching for provider country and quality suffixes. |
| A4-K09 | Server connection requires manually entered tokens; owner wants passwords. | Design password-based login with secure password storage, rate limiting, TLS and revocable sessions; avoid requiring users to copy bearer tokens. Internal session credentials may still be needed. |
| A4-K11 | AMC HD video was intermittently black or partially obscured on the Chromecast in the inset and fullscreen. The playback clock advanced and the same channel played in Chromium. | Check Media3 surface composition and clipping across inset/fullscreen transitions on the device. |
| A4-K12 | Some portal program titles show entity fragments such as `#039;` and `amp;` in the Live TV guide. | Inspect the cached EPG title and normalize provider text before rendering. |
| A4-K13 | Browser playback setup was reported at 537 ms for a successful lease. | Use the [server performance trace](ANDROID-TV.md#server-backed-browsing-and-playback) to measure portal lock wait, provider link resolution, and SQLite work on the affected deployment. |
| A4-K14 | Live TV previews were reported to start slowly or stay blank. Chromecast logs recorded HTTP 403 and 404 during playlist loads, and Chromium reported a decode error on AMC HD. The owner later confirmed playback works in both clients. | Measure tune-to-first-picture time on the authorized provider in both clients. |
| A5.1-K01 | The four-action YouTube video dialog can clip the Back button in the browser. At 1440 px the dialog clipped the left edge and the center of the button did not receive clicks. Escape still closed the dialog. | Allow the footer actions to wrap and test the ordinary video dialog at browser and TV widths. |
| A5.1-K02 | Opening YouTube from the Android TV sidebar can focus the filter and open the on-screen keyboard over the feed. Back dismisses the keyboard. | Place initial focus on a browse control and keep the filter reachable by the remote. |
| A5.1-K03 | SmartTube F-Droid opens correctly on Chromecast, but the selected video remained unwatched in Stalker TV after returning. | Trace the Android handoff acknowledgement and watched update when SmartTube takes focus. |

## Catalog performance

The owner reports stalls and busy errors on large categories. The compact-index path now filters the full bounded authorized cache, including titles beyond the initial page. Capable servers also provide bounded random-access windows for oversized catalogs and large channel/result lists. Older-server fallback retains accumulated paging; production qualification is still pending. Follow the [catalog performance plan](PERFORMANCE-IMPROVEMENT-PLAN.md) to reproduce the stalls, identify where requests wait and verify complete filtering on both clients.

See [A4 acceptance](A4-VERIFICATION.md#acceptance), [A3 remaining release checks](A3-VERIFICATION.md#remaining-release-verification), and [roadmap](ROADMAP.md). See the [A5.1 validation record](A5.1-VERIFICATION.md#deployment-validation--december-9-2026) for the YouTube checks.
