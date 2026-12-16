# Parental controls, Watch Next and unified favorites

**Historical record; implementation accepted as part of the completed initial product.** Individual unchecked test items below remain historical or unverified. Back up the SQLite database before upgrading (schema v14).

## Parental controls

Settings → Portal Management → Parental PIN manages the global credential. Settings → Profile Management → Adult channel access unlocks or locks the active profile. Use Reset PIN to set or replace the four-digit PIN; the saved original provisioned connection token authorizes the operation implicitly. Password-authenticated sessions cannot reset it. There is no separate administrator role in the current server grant model, so keep every provisioned token private. The PIN hash is global; random unlock credentials are held only in running client/server memory, scoped to client and active profile. Lock on app restart, profile switch or logout; resetting the PIN invalidates existing unlocks. No inactivity timeout.

Adult detection covers **live channels**, including provider adult/censored flags and category names containing adult, XXX, 18+, porn or erotic. Classification is automatic only. The profile's PIN-controlled adult channel access determines whether protected channels are visible. Category exclusions remain independent. Adult VOD classification is outside this milestone.

Locked requests filter adult channels from categories, counts, catalog, favorites, search, history, details, guide, archive and recording access. Previously issued direct provider URLs cannot be revoked by the client alone; the server closes revoked playback leases and releases provider links. A device killed without notification loses its in-memory unlock credential, and its server playback lease expires.

## Watch Next

- Long-press a series episode on Watch Next, or use series details, to mark the latest known episode watched or suppress the series from Watch Next. Restore suppression from series details. Marking latest requires a complete episode snapshot. Older episodes retain their individual watched flags.
- From a YouTube subscription, suppress or restore Watch Next and mark its latest upload watched. Suppression is separate from watched state, persists across new uploads, and is profile-specific.
- Existing bulk watched controls remain; movie watched action remains on Continue Watching.

## Favorites

Collections are retired in production API/UI. Their member items migrate once into their owners' favorites; recognized legacy episode collections also contribute their parent series. Old collection records remain for reference clients and backup/recovery. Unowned legacy shared favorites and initial, not-yet-imported portal favorites are assigned to existing profiles. Already established profile ownership is preserved; a newly created profile starts with its own empty favorites. Portal favorites synchronize to the union of profile favorites; failed synchronization is retried by the existing reconciliation worker. YouTube favorites remain private to each profile.

## Verification checklist (not yet executed on this branch)

- [ ] `make regression` and GitHub CI: Rust/server/library, FFmpeg, shared UI, Chromium, Firefox and Android APK/lint.
- [ ] Browser and Android TV: PIN setup/reset, wrong PIN/rate limiting, token-authenticated reset, rejection of password-authenticated resets, two profiles and two clients, restart/logout, PIN reset while unlocked.
- [ ] Adult cross-category membership, normal channel access, automatic provider flag detection, search, favorites, recent channels, direct media/EPG/archive requests and saved recording access before/after unlock.
- [ ] Watch Next: suppress and restore IPTV series and YouTube subscriptions, watch older/new episodes after suppression, latest watched then new content appears; verify across restart and profile switch.
- [ ] Migrate a backed-up database with collections, verify no duplicate/resurrected favorites, add/remove through two profiles and verify provider union and recovery after sync failure.
- [ ] Physical Android TV remote focus and playback; authorized real portal and YouTube validation.

No changes to the A5.3 UI consolidation, A5.4 local library or A5.5 playback-hardening scope.

### Follow-up UI and recovery changes

- Watch Next YouTube cards support Enter hold, pointer hold and context menu; dialog actions wrap into a responsive grid.
- Password and PIN resets use the saved original provisioned bearer token implicitly; password-derived sessions are rejected server-side. Password reset revokes all existing password sessions of that client. PIN reset revokes unlocks globally.
- Portal settings use separate padded sections and shared credential form styling. PIN management is global; unlock remains profile-specific and session-only, with relock on switching profiles.

### Browser navigation history (A5.2a follow-up)

Browser sidebar, details and playback navigation now create History API entries with page-level URL fragments. Browser Back/Forward traverses existing entries without pushing new ones, restoring focus, scroll and saved view state where available; the in-app Back and Escape use the same history after dismissing transient controls. Android TV retains its original navigation stack. Browser history stores only opaque entry identifiers and page types, never titles, media IDs or credentials. Reload, connection/profile switch and parental relock invalidate prior private route snapshots; stale history entries safely return to Home. Filters and other controls inside a screen are not separate history entries. Added browser regression coverage for history branching, reload, focus and playback lease release; pending CI and manual verification.

### Profile row controls

Each profile row in Profile Management now has an Unlock adult channels action. The active unlocked profile instead shows Lock adult channels. Selecting an inactive profile's unlock action switches to that profile, relocks the former profile, and opens the PIN prompt; cancelling leaves the newly selected profile locked. The global PIN remains managed under Portal Management. Regression coverage includes the profile-scoped unlock request and row state after switching.

### Consistent media action menus

Home live-channel, movie, episode and YouTube popups share one ActionDialog component. The same width, typography, close control, subtitle and vertically stacked full-width actions are used on both clients. Primary action appears first and receives initial focus; watched, favorites and Watch Next actions retain their existing semantics. YouTube retains external playback and its short watched-on-launch note, without a duplicate Back button. Regression tests check all four Home menus, focus and responsive button bounds. Acceptance remains pending CI and manual verification.

### YouTube browse and unified library

YouTube uses the IPTV category panel, inline hearts, compact header and responsive search/filter/sort controls. Subscription Watch Next and favorite actions are consolidated in Channel actions. Search, Favorites and Watch History now expose a YouTube tab, and All also includes a distinct YouTube result section when connected. Local IPTV title search remains incremental; explicit Search YouTube/Enter submits a provider query to conserve API quota. Favorites resolve all stored video and channel IDs using paged metadata requests, independently of the current upload feed. Channel favorites open the corresponding uploads page. Watch History uses the profile's locally watched YouTube IDs and records timestamps for new watched actions, including successful external launches and manual watched marks; older watched flags remain visible without fabricated dates. Marking unwatched removes the history entry. External YouTube history is not retrieved. Missing or inaccessible provider metadata is omitted without deleting saved IDs. YouTube metadata requires a connected account. Server and shared UI regression coverage added; CI and physical-device validation pending.
