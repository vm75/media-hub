# verification

**Status: accepted December 11, 2026; owner confirmed device/browser verification and all three CI workflows passed; squash-merged into main in `2a10b01`.**

## Implemented scope

### 1. Token-enforced password and parental PIN resets
- Server endpoints `PUT /api/v1/password` ([login.rs](../../crates/media-hub-server/src/login.rs)) and `PUT /api/v1/parental` ([parental.rs](../../crates/media-hub-server/src/parental.rs)) require `{ token, ... }` in the request body and verify the provisioned client token for `grant.client` via `App::verify_client_token` ([state.rs](../../crates/media-hub-server/src/state.rs)) with bounded failure rate limiting (`Login::verify_client_recovery_token`), rejecting password session tokens and cross-client tokens with `403 invalid_client_token`.
- Both token-authenticated and password-authenticated sessions can open **Set password**, **Reset password**, and **Reset PIN** in Settings and submit the provisioned client token directly in the dialog ([server-app.tsx](../../apps/web-ui/src/server-app.tsx)). Existing password-session revocation and global parental lock on reset remain intact.

### 2. Simplified password login
- `POST /api/v1/login` ([login.rs](../../crates/media-hub-server/src/login.rs)) accepts `client` as optional: when omitted, it verifies the password across configured client password bindings and issues a session when an unambiguous match is found.
- Connection setup ([server-app.tsx](../../apps/web-ui/src/server-app.tsx), [server-bridge.ts](../../apps/web-ui/src/server-bridge.ts), [browser-server.ts](../../apps/web-ui/src/browser-server.ts), [TvServer.kt](../../apps/android-tv/app/src/main/java/top/aalay/mediahub/TvServer.kt)) removes the `Client ID` field and defaults blank connection labels to `Media Hub` (or server hostname on Android TV).

### 3. Per-portal unencrypted provider media policy
- Moved `allow_http_media` onto server-persisted `PortalSettings` ([portal_settings.rs](../../crates/media-hub-core/src/portal_settings.rs)) and `PortalInput` ([portals.rs](../../crates/media-hub-server/src/portals.rs)), forcing `false` when the portal URL uses `https://` and exposing it in portal summaries, portal details, and non-browser playback leases ([sessions.rs](../../crates/media-hub-server/src/sessions.rs)). Editing a currently connected portal (`PUT /api/v1/portals/{id}`) automatically reconnects it on save.
- Removed the checkbox from the Android TV connection screen and portal list cards; **Add/Edit Portal** ([server-app.tsx](../../apps/web-ui/src/server-app.tsx)) displays **Allow unencrypted provider media and artwork** when the portal URL uses `http://`.
- Android TV ([TvServer.kt](../../apps/android-tv/app/src/main/java/top/aalay/mediahub/TvServer.kt)) enforces the active portal's `allow_http_media` policy for both Media3 playback leases and `/artwork` loads.

### 4. Strict Settings navigation and modal visual ordering
- Updated [navigation.ts](../../apps/web-ui/src/navigation.ts) so `.settings-nav` allows only Up/Down within the menu, Left only to `Settings` in the sidebar, and Right into `.settings-main`.
- Inside `.settings-main`, navigation stays strictly scoped within the active panel in visual row/column order (`visualRows`) and Left from the leftmost control of a row returns to the active `.settings-nav` entry.
- Inside `dialog[open]` modals (including portal, profile, password, and PIN dialogs), directional navigation follows strict top-to-bottom / left-to-right visual row ordering without jumping across unrelated controls.

### 5. Client and server performance
- Server SQLite read/writer connections configure `cache_size=-16384` and `temp_store=MEMORY` ([lib.rs](../../crates/media-hub-library/src/lib.rs)).
- Moved read-only queries (`fresh_metadata`, `guide`, `profiles`) off the serialized writer `app.store` onto `app.reads` ([media.rs](../../crates/media-hub-server/src/media.rs), [api.rs](../../crates/media-hub-server/src/api.rs)); skipped unused `resume_progresses` / `cached_season_counts` lookups on Live TV favorites and Live TV history; added lock-free-string `ChannelLogos::has_logo` ([channel_logos.rs](../../crates/media-hub-server/src/channel_logos.rs)); dropped `portal.lock()` before SQLite session creation in `start_playback` ([sessions.rs](../../crates/media-hub-server/src/sessions.rs)); and switched `epg` to a bounded `portal.lock()` wait + fresh-cache recheck so Live TV channel switching does not fail EPG with `429` during playback link resolution.
- Client caches `capabilities` ([server-api.ts](../../apps/web-ui/src/server-api.ts)), skips redundant pre-stop `PUT` checkpoints on Live TV channel switches ([server-playback.ts](../../apps/web-ui/src/server-playback.ts)), shares a single `IntersectionObserver` with a bounded 200-entry object-URL artwork cache per profile/grant ([ui.tsx](../../apps/web-ui/src/ui.tsx)), fetches multi-page catalog loads concurrently and memoizes filtering/categories, and isolates `guideProgram` state in `LivePreviewPanel` ([server-app.tsx](../../apps/web-ui/src/server-app.tsx)) so EPG updates do not re-render the channel list.

### 6. Player Up/Down cycling, Back focus, and Live TV channel activation
- Excluded the player's on-screen Back button from directional/keyboard focus (`tabIndex={-1}` in [server-app.tsx](../../apps/web-ui/src/server-app.tsx) and [playback.tsx](../../apps/web-ui/src/playback.tsx)); Back/Escape continues to leave the player.
- Enabled Up/Down player cycling in [navigation.ts](../../apps/web-ui/src/navigation.ts) and [server-app.tsx](../../apps/web-ui/src/server-app.tsx) for both Android TV and browser (including when pointer clicks move focus to `document.body`, and keeping the browser fullscreen container mounted across channel/episode switches): Live TV cycles channels, TV shows jump to previous/next episode within the same show without pushing history entries, and movies disable cycling.
- Pressing `Enter` / Center D-pad on a Live TV channel row in [server-app.tsx](../../apps/web-ui/src/server-app.tsx) opens the fullscreen player while mouse clicks continue to preview in the inset.
- Updated [ANDROID-TV.md](../ANDROID-TV.md) and [A4-VERIFICATION.md](BROWSER.md) (including `media-hub-server` and `MEDIA_HUB_BROWSER_TEST_FORMAT=webm` commands) and added coverage in [a3-server.spec.ts](../../apps/web-ui/tests/a3-server.spec.ts) and [production.spec.ts](../../apps/web-ui/browser-tests/production.spec.ts).
