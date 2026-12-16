# verification

Status: accepted (December 10, 2026); owner-validated (local regression, browser rebrand, Chromecast, and post-rename smoke check) and PR #11 CI passing (`A2 server/test`, `Browser client/verify`, `Android TV/verify`). Post-merge GitHub repository slug rename to `media-hub` performed by owner.

See the [A5.3 UI tracker](UI-TRACKER.md) for screen approvals and production alignment.

## Rebranding

The product name is Media Hub; the target repository slug is `media-hub`. The shared production and fixture UI, browser tab, connection screen, Android launcher label/banner, Android package (`top.aalay.mediahub`), WebView bridge/storage keys, Rust crates/binaries (`media-hub-*`), environment variables (`MEDIA_HUB_*`), Python TUI (`media-hub-tui` / `media_hub_tui`), Gradle project, npm package metadata, and interactive mockup use the Media Hub naming.

Historical verification records (`A0-A1` through `A5.2a`) retain their original names. Backward compatibility with legacy `org.stalker.tv` installs, `stalker-*` browser storage keys, or `iptv-*` binary/env names is intentionally dropped.

The actual GitHub repository rename requires owner coordination; do not change remotes or deployment instructions until the rename is confirmed. Container image naming is tracked with A5.5. Review remaining build/package names and repository references as part of the coordinated rename.

### Verification recorded (December 10, 2026)

- Owner reported `make regression` passed.
- Owner reported Chromecast verification successful (Media Hub upgrade/branding, remote navigation, and playback).
- Owner reported browser rebrand verification successful (credentials, profile, watch history, favorites, downloads, and Media Hub branding).
- Owner reported post-rename smoke check passed after switching to `top.aalay.mediahub` and `media-hub-*`.
- GitHub PR #11 CI checks passed (`A2 server/test`, `Browser client/verify`, `Android TV/verify`).

### Post-merge owner action

- Coordinated GitHub repository rename to `media-hub` (performed by owner after merge, updating remotes as needed). Container image naming remains tracked in A5.5.

## UI and navigation alignment

Shared production UI (`apps/web-ui/src/`) and navigation (`apps/web-ui/src/navigation.ts`) are aligned with the finalized mockup in `mockup/` across Home, Sidebar, Live TV, Catch-up guide, Movies, TV Shows, Playback overlay, Search, Favorites, Watch History, YouTube, Downloads, and Settings (`Portal Management` with server-backed Add/Edit/Connect/Disconnect/Delete portal configuration, `Profile Management` with in-editor adult PIN toggle, disabled `Local Library` placeholder, `YouTube`, and `Appearance`). Per-screen grid/list view, sort, and pin-favorites preferences persist in browser storage, and YouTube items launch external playback on default click while opening the action popup on long press/right-click. See [A5.3 UI tracker](UI-TRACKER.md) for per-screen status.

## Client refresh behavior

Playback lease heartbeats and progress persistence (`PUT /api/v1/playback/{id}` every 20 seconds) remain enabled while suppressing redundant `"watch"` events on Live TV heartbeats and unchanged paused VOD checkpoints (`crates/media-hub-server/src/sessions.rs`), separating YouTube state updates onto the `"youtube"` topic (`crates/media-hub-server/src/youtube.rs`), replacing the global UI revision counter with topic- and scope-specific revision counters (`apps/web-ui/src/server-app.tsx`, `apps/web-ui/src/server-api.ts`), and keeping background refreshes free of `"Loading…"` layout shifts (`Status` and `usePage` in `apps/web-ui/src/server-youtube.tsx`) so focus, scroll, selection, EPG, and active playback stay undisturbed.

## A5.3 closure

Playwright assertions in `apps/web-ui/tests/a3-server.spec.ts` and `mockup/tests/visual.spec.ts` are updated, `mockup/references/` is re-baselined to the approved A5.3 mockup renders, and `.github/workflows/android-tv.yml` runs `npm --prefix mockup test` directly against `mockup/`. Local automated checks, owner validation (`make regression`, browser rebrand, Chromecast, and post-rename smoke check), and PR #11 CI all passed; A5.3 is accepted with A5.4 (Local Library) next. See the [roadmap](https://github.com/vm75/media-hub/blob/4a008e8d4011902f3b7a9f8ce8109cf1203ff6c5/docs/ROADMAP.md) and [implementation plan](https://github.com/vm75/media-hub/blob/4a008e8d4011902f3b7a9f8ce8109cf1203ff6c5/docs/ANDROID-TV-FIRST-IMPLEMENTATION.md#11-milestones-and-acceptance-gates).
