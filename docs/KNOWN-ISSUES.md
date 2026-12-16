# Known issues and qualification backlog

Media Hub is deployed. This document tracks observed defects and unverified scenarios, not planned features. Older observations are listed for revalidation; they are not automatically current bugs. Close an item only after applicable checks pass.

## Playback and provider behavior

| Issue | Follow-up |
| --- | --- |
| Browser codec incompatibilities, intermittent Live TV stalls, including previously reported channels 198 and 265 | Verify sustained browser-local conversion and Android libVLC fallback on the physical device. Provider-side stalls may still prevent playback. |
| Chromecast AMC HD inset/fullscreen black or obscured video | Recheck Media3 surface clipping, composition and transitions. |
| Provider simultaneous-stream limits | Verify authorized concurrency, single-stream enforcement, cancellation, lease cleanup and expired credentials. |
| Slow Live TV preview / stream startup | Measure tune-to-first-picture and provider vs local latency in Chrome, Firefox and Android TV. |
| Missing artwork and channel logos | Placeholders and iptv-org fallback exist; recheck titles with supplied URLs, country/quality suffix matching, relay and cache failures. |
| Encoded EPG title fragments | Reproduce and normalize provider text if still present. |

## Shared UI and YouTube

- Revalidate mockup parity, D-pad/keyboard focus, Back/Forward and scroll restoration across screens and dialogs.
- Recheck historical YouTube dialog clipping, accidental keyboard activation on entry and watched-on-handoff behavior with SmartTube.
- Password login, browser history and artwork placeholders are implemented; regressions belong here only when reproduced.

## Performance and resilience

- Qualify large real catalogs and episodes, partial coverage, rapid navigation, concurrent refresh/playback and stale-cache recovery. Record p95 API/screen/input latency, portal lock waits, memory and cache hit ratios; synthetic benchmarks are not production measurements.
- Verify offline recovery, expired credentials, server/client restart, migration and backup/restore, persistent storage, reverse-proxy streaming, production OAuth lifetime and APK upgrade on target hardware.
- Verify remote-control physical lifecycle/revocation and longer idle soak (24 hours was proposed; the documented shorter run does not prove it). The owner declined physical logout to preserve enrollment; synthetic revocation passed. Revisit only with a disposable enrollment or explicit owner approval.
- Recheck relevant authorization, profile/parental isolation, relay boundaries and secret redaction on releases.

See the [historical verification records](https://github.com/vm75/media-hub/tree/bf8db24beba8207ef8f9b3d10d35f1c231100078/docs) for original evidence and exact test procedures. Release availability does not prove every qualification check passed.
