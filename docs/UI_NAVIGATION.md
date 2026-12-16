# UI navigation

The shared React UI separates directional selection from explicit activation. The same rules apply to Android TV remotes and browser arrow keys. Tab, programmatic focus restoration and mouse hover do not activate selectors.

| Screen | Select with directional focus | Explicit activation |
| --- | --- | --- |
| Sidebar | Home, Live TV, Catch-up, Movies, TV Shows, YouTube, Search, Favorites, Watch History, Downloads, Settings | Profile menu, profile and connection switching, mobile drawer |
| Home | None | Media cards, play/resume, context menus, favorites, watched, Watch Next |
| Live TV | All Channels, favorites and categories; delayed channel preview | Fullscreen, Catch-up shortcut, recording, favorites, parental rules, category editor |
| Catch-up | Channels and date choices | Previous/next day, watch/download recording, favorites, Go live |
| Movies/TV Shows | Categories and seasons | Details, episodes, play/resume, synopsis, downloads, favorites, watched, reverse order, Watch Next, [episode long-press actions](ANDROID-TV.md#continue-watching-and-watch-next) |
| YouTube | All/favorite/individual subscriptions | Open video, external playback, channel menu, account, refresh, watched and queue mutations |
| Search/Favorites/History | Media type tabs; local text filtering as edited | Media rows, external YouTube search submission, pagination, mutations |
| Downloads | Status tabs and transfer rows | Down enters the list. Arrows move between enabled actions. See [Downloads navigation](ANDROID-TV.md#continue-watching-and-watch-next). |
| Settings | Section tabs; fixture category-management tabs | Portal/profile changes, credential and PIN reset, parental unlock, category visibility, appearance, Google authorization |
| Common | Content tabs | Sort, list/grid, pin favorites, refresh, retry, checkbox/switch, dialog actions, submit, Back |
| Player | None | Play/pause, mute, skips, tracks, speed, fullscreen and settings; focused seek bar adjusts with Left/Right |

Local selectors update synchronously. Matching cached catalog pages display immediately. New catalog, catch-up archive and YouTube feed requests wait 200 ms; stale responses are ignored using the existing load-generation guards. Entering a loading results pane flushes its pending read and restores the intended focus once results exist, unless another key or pointer action cancels that intent. Live channel preview waits 350 ms after directional focus and cancels pending changes on blur. Directional sidebar entry alone does not start playback.

Opt in using `selectOnFocus` on shared Button/Row or `data-navigation="select-on-focus"` on a navigation link. Supply selected state through aria-pressed/aria-current; do not add automatic selection to mutation or playback buttons. The directional engine activates only the explicitly marked target when reached by an arrow key. Ordinary Tab, mouse hover and restoration are not selection events. Existing click/Enter handlers remain the authoritative selection path.

Browser history pushes the first directional sidebar transition and replaces consecutive sibling transitions until focus leaves the sidebar; explicit routes retain history. Catch-up appears as a subordinate Live TV sidebar destination. The existing modal/back and focus restoration mechanisms remain in use.

Selected automatic navigation controls use their existing filled selection state with subtle brightness on focus, without an extra rounded/rectangular focus outline. Live preview rows lose the outline only once selected. Unselected Tab targets, pending previews, explicit actions, and forced-colors accessibility mode keep a visible outline. The standalone mockup mirrors these policies and directional sidebar selection.

## Acceptance checklist

- Traverse sidebar, catch-up, category, subscription, season, settings and filter tabs without pressing Enter.
- Verify focus stays on the selector, selected styling updates, and Right enters its content.
- Verify cards, settings changes, downloads, external YouTube launches and destructive actions require confirmation.
- Verify no playback is started by sidebar focus alone; verify preview debounce and Back from fullscreen.
- Verify rapid directional input, loading/empty/error states, keyboard editing, Tab, mouse/touch, Back/Forward, context menus and profile isolation.
- Run `make regression` and physical Android TV acceptance; owner reported `make regression` and Chromecast verification passing on December 10, 2026 (see [UI verification](verification/UI-AND-REBRAND.md)).
