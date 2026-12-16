# UI tracker

Review each screen in the mockup after it covers the relevant production actions and states. **Final** means the mockup design is approved (minor issues may still be identified and fixed later). Track production alignment separately until verified in the browser and on Android TV.

| Screen or flow | Mockup review | Production alignment |
| --- | --- | --- |
| Home | **Final** | Implemented; owner Chromecast check reported passing. Card subtext and progress bar overlay use real server progress when available. |
| Sidebar | **Final** | Implemented; owner Chromecast check reported passing. Renamed to **TV Shows** with `Clapperboard` icon; **Movies** keeps `Film`. |
| Shared navigation behavior | **Final** | Implemented; owner Chromecast check reported passing. Modal profile dialog traps Tab, handles directional arrows, and restores focus on Escape; browse/pane/toolbar/overlay focus rules applied. |
| Live TV | **Final** | Implemented; owner Chromecast check reported passing. Deep dark emerald accent, icon-only Refresh, separate List/Grid buttons, Catch-up channel labels, and Play/Catch-up/Record in `.live-title`. |
| Catch-up guide | **Final** | Implemented; owner Chromecast check reported passing. Dedicated **Live TV / Catch-up** screen with Catch-up channels list, 7-day strip, server archive loading, and catch-up playback. |
| Movies browsing and details | **Final** | Implemented; owner Chromecast check reported passing. Amber accent, title-only grid cards with progress bar overlay, parsed Synopsis/Year/Director/Cast credits. |
| TV Shows browsing and details | **Final** | Implemented; owner Chromecast check reported passing. Indigo accent, **TV Shows** label, `Watched` badge on completed grid cards, parsed credits, pressed-state `Watched` toggles, and `.episode` rows. |
| Playback | **Final** | Implemented; owner Chromecast check reported passing. Unified edge-to-edge `.player-overlay` with 3s auto-hide, Audio/Subtitles/Speed options, `LIVE` / `Go live`, and desktop-only Fullscreen toggle. |
| Search and Favorites | **Final** | Implemented; owner Chromecast check reported passing. 68 × 51 px bordered artwork slot with feature-accent distinct icons (`Tv`, `Film`, `Clapperboard`, `Play`). |
| Watch History | **Final** | Implemented; owner Chromecast check reported passing. Matches 68 × 51 px artwork slot and retains separate YouTube history section and filter. |
| YouTube | **Final** | Implemented; owner Chromecast check reported passing. Uses Movies/TV Shows toolbar with single `Search videos...` field, Favorites/Sort controls, plain subscription rows, and auto-loading. |
| Downloads and recordings | **Final** | Implemented; owner Chromecast check reported passing. Uses server transfer summary, status tabs with counts, `.download-row` layout, and existing server actions. |
| Settings overview, Portal Management, Profile Management, Local Library and YouTube settings | **Final** | Implemented (layouts, server-backed Add/Edit/Connect/Disconnect Portal forms, profile editor adult toggle, Local Library disabled for A5.8, Appearance tab). |
| Connection setup | **Final** | Aligned with theme/branding; uses existing [server connection setup](../../apps/web-ui/src/server-app.tsx) flow. |

## Directional selection

See [UI navigation](../UI_NAVIGATION.md) for the A5.3 interaction inventory and acceptance checklist. Directional navigation selects opt-in browsing controls; playback and mutations remain explicit. Owner reported `make regression` and Chromecast verification passing on December 10, 2026.

## Home

Keep the shelf order from the [approved Home mockup](../../mockup/src/library.tsx): Recently Opened Channels, Continue Watching, then Watch Next.

- **Continue Watching** — Replace the production resume text with descriptive subtext beneath the title and a progress bar overlaid on the artwork. The subtext identifies the episode, movie year, or YouTube channel as applicable and includes the percentage watched. For example, a series card can read `S4 E6 · 42%`.
- **Watch Next** — Use the subtext to identify the upcoming episode or the channel and new-upload status.
- **Production check** — Compare the [server-backed Home shelves](../../apps/web-ui/src/server-app.tsx) with the mockup using real viewing progress. Confirm that selecting a Continue Watching card still resumes playback.

The approved theme uses a vibrant multicolor feature palette (`#3b82f6` Home, `#10b981` Live TV, `#f59e0b` Movies, `#6366f1` TV Shows, `#ef4444` YouTube, `#06b6d4` Search, `#ec4899` Favorites, `#eab308` Watch History, `#14b8a6` Downloads, `#94a3b8` Settings) on deep dark surfaces (`#0a0d14` background, `#0f131d` sidebar, `#141925` panels, `#2a3245` borders).

## Live TV

**Adult access.** Use the same Live TV layout and controls whether adult access is locked or unlocked. Show the Adult category when access is unlocked and hide it when access is locked.

| Area | Approved mockup | Production today |
| --- | --- | --- |
| Theme and toolbar | Deep dark surfaces with vibrant emerald accent (`#10b981`), icon-only Refresh, separate List and Grid buttons, and matching borders around the filter, sort, icons, and Pin favorites. | Shared purple accent, text Refresh button, and one button that toggles the view. Refresh reloads the server catalog. |
| Channel rows | Fixture channel numbers and text marks, with a Catch-up label on eligible channels. | Provider channel numbers when available. Uses logo images when available, including matched fallback logos, and generates initials from the channel name when no image loads. Catch-up availability appears in the preview actions. |
| Preview and guide | The channel title shares a row with Play, Catch-up, and Record. The preview shows the current program, a progress bar, and upcoming programs from demo data. | Catch-up and Record channel appear below the player and guide, alongside parental controls where applicable. The player and guide use server data and expose loading and error states. |
| Catch-up and recording | Catch-up opens a separate guide screen. Record queues a simulated recording and opens Downloads. | Catch-up opens a dialog. Record channel queues a real recording and opens Downloads when the server supports transfers. |

Keep production logo images, generated initials, and server-backed actions when applying the approved layout. Approval covers the Live TV screen and the placement of its Catch-up button. The catch-up guide itself has a separate review entry.

Sources: [Mockup Live TV](../../mockup/src/playback.tsx), [mockup toolbar](../../mockup/src/library.tsx), and [server-backed Live TV](../../apps/web-ui/src/server-app.tsx).

## Catch-up guide

| Area | Approved mockup | Production today |
| --- | --- | --- |
| Screen and entry | Dedicated **Live TV / Catch-up** screen with a header **Back** button (no **Go to live TV** button). Opening Catch-up focuses the selected channel in **Catch-up channels**, and returning via Back or Escape restores focus to the channel in Live TV's channel list. | Opens a modal `ArchivePicker` dialog (`Catch-up · <Channel>`) for the current channel only, with a **Back** button in the footer. |
| Channel list | Left **Catch-up channels** pane lists visible catch-up-enabled channels (`Only channels with recordings`) without a filter input, allowing direct switching across channels. | No channel list inside Catch-up; switching channels requires closing the dialog and selecting another channel in Live TV. |
| Date bar and programs | Right guide pane shows the channel title, availability note, Previous/Next day buttons flanking a 7-day strip, and recorded program rows from demo data. | Uses **Previous day**, a native date input clamped to today, and **Next day** to call `api.archive(id, date)`, exposing server loading, error/retry, and empty states. |
| Playback | Selecting a program opens the simulated `catch-player` screen. | Selecting an archived program closes the dialog and starts server-backed catch-up playback (`kind: 'catchup'`). |

Preserve server-backed `api.archive` queries, loading/error/retry and empty states, date bounds, and catch-up playback (`kind: 'catchup'`) when replacing `ArchivePicker` with the dedicated screen.

[Mockup Catch-up](../../mockup/src/playback.tsx) · [Mockup navigation](../../mockup/src/navigation.ts) · [Server-backed archive picker](../../apps/web-ui/src/server-app.tsx)

## Movies

| Area | Approved mockup | Production today |
| --- | --- | --- |
| Browse toolbar | Vibrant amber accent (`#f59e0b`), icon-only Refresh, separate List and Grid buttons, and matching borders on the filter, sort, icon buttons, and Pin favorites. | Shared purple accent, text Refresh button, and one button that toggles views. Refresh reloads the server catalog. |
| Grid cards | Title only beneath the thumbnail. Movies in progress show a progress bar over the artwork. Completed and unstarted movies have no bar. | Uses provider poster images when available. Card subtext can show `Resume at …` or `Watched`. The grid has no viewing progress overlay. |
| Details and actions | A labeled Synopsis followed by Year, Director, and Cast when supplied. [All Pass](../../mockup/src/catalog.ts) demonstrates a long description and cast list. The primary action still says Play or Resume. | Displays the returned details as a single preformatted text block. Playback and favorites use server data, and Download appears when transfers are enabled. |

Use actual watch progress and provider metadata in production. Preserve the Play or Resume action on the details screen and verify wrapping with a long synopsis and cast list.

[Mockup browse and details](../../mockup/src/library.tsx) · [Server-backed browse and details](../../apps/web-ui/src/server-app.tsx)

## TV Shows

| Area | Approved mockup | Production today |
| --- | --- | --- |
| Navigation and toolbar | **TV Shows** in the sidebar and browse heading, with a clapperboard icon, vibrant indigo accent (`#6366f1`), icon-only Refresh, separate List and Grid buttons, and consistent control borders. | **TV Series** with a filmstrip icon and shared purple accent. Refresh is a text button, and one button toggles the view. |
| Grid cards | Season count beneath the title. Completed shows display **Watched** at the bottom right of the thumbnail. | Provider artwork when available. **Watched** appears as card subtext, and there is no season-count subtitle in the grid. |
| Details | The synopsis and labeled metadata stay visible above the season and episode lists. Breaking Bad demonstrates Year and Cast. | The provider details appear as a single preformatted text block above the season and episode lists. |
| Watched and downloads | Pressed-state **Watched** toggles at show, season, and episode levels. The season toggle sits next to **Download season**. | Actions change their labels between **Mark watched** and **Mark unwatched**, with scope in the show and season labels. Download availability depends on server capabilities. |

Preserve production playback, episode refresh and ordering, Watch Next actions, and the catalog-completeness checks for bulk watch actions when applying the approved design.

[Mockup browse and details](../../mockup/src/library.tsx) · [Server-backed browse and details](../../apps/web-ui/src/server-app.tsx)

## Playback

Covers Live TV fullscreen, Movies, TV Shows, and Catch-up playback (YouTube opens in the external YouTube app in production).

| Area | Approved mockup | Production today |
| --- | --- | --- |
| Overlay & auto-hide | Shared edge-to-edge overlay for Live TV fullscreen, Movies, TV Shows, and Catch-up. Top and bottom gradient bars auto-hide after 3 seconds of playback inactivity and reappear on pointer, key, or focus activity, or while paused or in Playback settings. | `ServerVideo` uses `.tv-fullscreen` gradient overlays on Live TV fullscreen (and when `expanded` on VOD/Catch-up) and solid header/footer bars when windowed in the browser, with no auto-hide timer. |
| Header & indicators | Top overlay has **Back**, title (with episode or subtitle), and either a single **LIVE** badge (Live TV) or **Go live** (Catch-up). No duplicate `Live` label in the bottom bar and no top-right Mute/Captions/Fullscreen buttons. | Header shows **Back**, title, and optional episode label. Live TV shows a **LIVE** badge on the video box and browser-only inline Play/Mute controls in the browse title row. |
| Controls & options | Bottom bar shows `Play/Pause`, seek bar + `Back 10s` / `Forward 10s` + elapsed/duration time (seekable modes only), `Mute/Unmute`, `Playback settings` (Audio, Subtitles, and Speed for seekable playback), and `Fullscreen` on desktop only. | Bottom bar shows `Play/Pause`, `Back 10s` / `Forward 10s` (disabled when not `seekable`), elapsed/duration time, `Mute/Unmute`, `Playback settings` (Audio and Subtitle tracks from `PlayerState`, no speed selector), and `Fullscreen` on both desktop and TV. |
| TV vs. Desktop & Back | TV runs fullscreen with the `Fullscreen` toggle omitted; Back or Escape closes open Playback settings first (restoring focus to its trigger) and otherwise returns directly to the previous screen (including restoring focus to the Live TV opener). | `ServerVideo` opens VOD/Catch-up windowed by default (`expanded = false`) and uses the `Fullscreen` toggle for `.tv-fullscreen` on both desktop and TV; `useBackLayer` exits `expanded` before navigating back. |

Preserve `browserPlayer` (HLS.js) and native Android TV Media3 playback, `ServerPlayback` leases and checkpoints, loading/error/retry overlays (`Loading…`, `Buffering…`, `Playback unavailable`, **Retry**), and live `PlayerState` audio/subtitle track lists when applying the approved overlay.

[Mockup player](../../mockup/src/playback.tsx) · [Mockup navigation](../../mockup/src/navigation.ts) · [Server-backed player](../../apps/web-ui/src/server-app.tsx)

## YouTube

| Area | Approved mockup | Production today |
| --- | --- | --- |
| Subscriptions | Plain channel names and counts beneath the Subscriptions heading. The approved panel omits the channel filter, monograms, and “Unwatched videos” subtitle. | Also uses plain channel names with no filter or monograms. Shows public video counts, inline favorite controls, favorites-first sorting, and pagination. |
| Feed controls | One search field in the feed filters video titles as you type. Favorites is a toggle beside search and sort. | A header filter narrows loaded videos, and a separate feed search submits a YouTube query with **Search** and **Clear** buttons. Favorites and sort already sit in the feed toolbar. |
| Channel actions and artwork | Subscription rows show the channel name and count. The mockup search and favorites operate on fixture videos. | Channel and video menus expose server-backed actions, including Watch Next controls. Video cards use YouTube thumbnail images when available. |
| Page actions | Account and simulated TV pairing live in YouTube settings. YouTube uses the Movies and TV Shows header, toolbar, sidebar width, and grid spacing. Subscriptions aligns with the top of the grid, and video thumbnails keep their widescreen shape. | **Account** and a live **Refresh** action, with connection, loading, and retry states. |

Preserve real YouTube search, thumbnail images, channel actions, and paging when aligning the layout. The single search field needs to retain server-backed search while supporting the approved interaction without a separate Search button.

[Mockup YouTube](../../mockup/src/youtube.tsx) · [Server-backed YouTube](../../apps/web-ui/src/server-youtube.tsx)

## Search and Favorites

- **Artwork** — The mockup uses a bordered 68 × 51 px thumbnail slot, with accent-colored icons for movies, TV shows, live channels, and YouTube. Production uses a 48 × 48 px square slot with muted placeholders and uses the same TV glyph for live channels and TV shows. Match the approved slot and distinct icons on Search and Favorites. Keep production artwork, channel logo fallbacks, and placeholder behavior during loading or on image failure.
- **Search and Favorites behavior** — The mockup uses demo data. Production searches the IPTV catalog as the query changes and supports an explicit YouTube search when connected. Production Favorites includes server-backed IPTV and YouTube results. Keep those existing actions and result handling.

[Mockup Search and Favorites](../../mockup/src/library.tsx) · [Server-backed lists](../../apps/web-ui/src/server-app.tsx) · [Production artwork component](../../apps/web-ui/src/ui.tsx)

## Watch History

- Match the wider, bordered thumbnail slot and media-specific placeholder icons approved for Search and Favorites. Production already loads artwork when available and renders a fallback in its square slot.
- The mockup follows production by showing YouTube history separately under **All** and offering a **YouTube** filter. The YouTube history shows videos marked watched in Media Hub.

[Mockup Watch History](../../mockup/src/library.tsx) · [Server-backed Watch History](../../apps/web-ui/src/server-app.tsx)

## Downloads and recordings

The approved mockup shows a storage summary, status tabs with counts, and per-transfer progress. Production lists downloads and recordings together with job state and transferred bytes, and displays a setup message when server transfers are unavailable. Apply the approved layout using available server data and preserve the existing recording and download actions.

[Mockup Downloads](../../mockup/src/settings.tsx) · [Server-backed transfers](../../apps/web-ui/src/server-app.tsx)

## Settings

| Area | Approved mockup | Production today and alignment |
| --- | --- | --- |
| Portal Management | Portal cards with Add/Edit forms for Generic Stalker and MAG520 / STBEmu. | Lists account-managed portals with status, **+ Add Portal**, **Edit**, **Actions** (`Connect` / `Disconnect`), and validated server-side Generic Stalker / MAG520 forms (token-authenticated admin sessions only; stored secrets are never sent back to clients). Android TV retains its provider media policy toggle. |
| Client password and Parental PIN | **Reset password** and **Reset PIN** open dialogs that ask for a demo client token. Resetting the shared PIN locks adult channels across demo profiles. | Password setup or reset depends on whether a password exists. Production authorizes credential changes through a token-connected session. Keep session authorization and the existing password-session revocation and PIN-reset behavior. |
| Profile Management | **Enable adult channels** in the profile editor prompts for the shared PIN when enabled. | Uses the **Enable adult channels** checkbox and **Parental PIN** prompt inside **Add profile** / **Edit profile**, backed by server PIN validation and per-profile session unlock scope. |
| Local Library | Manage folders classified as **Movies** or **TV Shows**, scan individually or together, and remove sources. Scans are simulated. | Shows a placeholder for the tab. Server folder configuration, scans, metadata, and playback belong to A5.8. |
| YouTube settings | Google account controls and the production playback and privacy copy. The panel omits the subscription count, Home integration controls, and **Sync now**. Google sign-in is simulated. | Already omits those controls and count. Uses profile-scoped Google device authorization with a QR code, verification code, and connection status. Keep that authorization flow and its error states. |

[Mockup Settings](../../mockup/src/settings.tsx) · [Production Settings](../../apps/web-ui/src/server-app.tsx) · [Production YouTube settings](../../apps/web-ui/src/server-youtube.tsx) · [Roadmap](https://github.com/vm75/media-hub/blob/4a008e8d4011902f3b7a9f8ce8109cf1203ff6c5/docs/ROADMAP.md)

## Portal configuration

Add/Edit Portal in the mockup covers the server's Stalker connection fields. Both modes take an HTTP(S) portal URL and MAC address, with serial and device IDs available for Generic Stalker. MAG520 / STBEmu requires the serial, both device IDs, signature, prehash, and hardware version 2. ADID is optional. The advanced section offers timezone, portal and media user agents, hardware version, image version, and portal version.

The [server settings conversion](../../crates/media-hub-core/src/portal_settings.rs) and [provider validation](../../crates/media-hub-providers/src/stalker.rs) define the connection fields and validation. The [GTK form](../../apps/desktop/src/portal_settings.rs) exposes the same identity and request overrides. The [Python setup form](../../src/media_hub_tui/screens/setup_screen.py) groups MAG520 fields together and also configures local playback and downloads. The portal mockup uses demo browser storage. Production portal provisioning, validation, connection testing, and secure storage remain part of A5.3.

### Browse focus

On Home, Right from the sidebar enters the first shelf row, Left and Right stay within each shelf row (Left from the first card returns to Home in the sidebar), Up and Down move between shelf rows, and the shelf Previous/More buttons are skipped by Tab and directional focus.

On Live TV, Movies, TV Shows, and YouTube, Right from the sidebar enters Categories or Subscriptions. Right from that pane enters the channel list or results. In Live TV, Right from a channel enters the channel preview. Left reverses the hierarchy and restores the originating control when it is still present. Left and Right move within a result grid row before leaving its left edge.

Up and Down move through lists. Up from the first category reaches its edit control, where Left and Right leave focus in place. Up reaches the browse toolbar or YouTube feed toolbar from the pane below it. In YouTube, Right from Subscriptions enters the grid, and Up from the top grid row reaches the search, Favorites, and sort toolbar. Left and Right stay within each toolbar, and Down or Back returns to the previous control.

Standalone favorite hearts are skipped by Tab and directional navigation throughout the app. Labeled Favorite actions and Favorites destinations remain focusable.

On Search, Favorites, and Watch History, Right from the sidebar enters results and Left from a result returns to its sidebar entry. Up and Down move through rows. Up from the first row reaches the media tabs, and Up again on Search reaches the search field. Down or Back returns from those controls. Right on a Watch History row reaches its actions when available.

On Catch-up, opening the screen focuses the selected channel in **Catch-up channels**, and returning to Live TV via Back or Escape restores focus to the channel in Live TV's channel list. Right moves from the sidebar to **Catch-up channels** and from there to the recorded programs list; Left reverses the hierarchy and restores the originating channel or sidebar entry. Up from the top channel reaches the header **Back** button, Up from the first program reaches the active day button in the date bar, Left and Right stay within the date bar, Up from the date bar reaches **Back**, and Down or Back returns from those controls.

Live TV, Movies, TV Shows, and YouTube automatically load more results as scrolling or directional focus brings the end of the current batch into view.
