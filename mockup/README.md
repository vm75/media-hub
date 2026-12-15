# Shared IPTV UI mockup

The shared visual and interaction baseline for Android TV and browser, a standalone React, TypeScript, and Vite prototype of the media player shown in the [Figma exports](references/). Playback, IPTV portals, server downloads, Google sign-in, and TV pairing use local demo data and simulated actions. Preferences and viewing activity persist in browser localStorage.

The mockup previews a dark theme with a distinct accent for each navigation feature. Details, playback, and dialogs carry the feature color through to focus and selection.

## Run locally

Run these commands from the repository root with Node.js 20.19+ or 22.12+ and npm.

```sh
cd mockup
npm ci
npm run dev
```

Open the URL printed by Vite. Run `npm run build` to type-check and build, then `npm run preview` to serve the build locally.

Use Tab or the arrow keys to move between controls, Enter to select, and Escape to close dialogs or go back. The sidebar lists the same ten destinations in the same order across browsing screens. On a narrow viewport, use the menu beside the app title. On Home, each shelf scrolls independently. **Settings** contains Portal Management, Profile Management, Local Library, and YouTube. Local Library simulates adding, scanning, and removing server folder sources; each folder is classified as Movies or TV Shows, and its type, path, and scan timestamp persist in browser storage. No actual filesystem access is performed. To try phone-controlled playback, open **Settings → YouTube → Link with TV code → Simulate phone pairing → Play phone queue**.

In Live TV, Movies, TV Shows, and YouTube, the Refresh, List view, Grid view, Sort and Pin favorites controls are grouped in the header. Refresh simulates reloading the fixture catalog and preserves the current filters and view. Live TV, TV Shows, and YouTube default to **Recently played** and keep the selected fallback order for unplayed entries. Movies default to A–Z. Live TV, Movies, TV Shows, and YouTube offer A–Z and Z–A; Live TV also offers channel number in both directions, while Movies, TV Shows, and YouTube offer Last update (fixture catalog order). Pinning puts favorites first while ordering each group by the selected sort. Clicking a channel in the Live TV list selects it for preview; use Play to open playback.

On Live TV, **Record** queues a simulated recording of the selected channel and opens Downloads. Each download row has a delete control.

Movie, TV Show, and Live TV detail actions follow the [production behavior guide](../docs/ANDROID-TV.md#movie-and-series-details-actions), including series resume priority, watched-state toggles, scoped downloads, and icon-only controls. Long-press or right-click Home, Live TV, Movies, TV Shows, and YouTube cards or rows to open the shared action popup with favorite controls; Home shelves also offer their watched, **Remove from Continue Watching**, and Watch Next actions, and Series episodes offer **Play from beginning** and **Start watching from here**.

## Component structure

| Location | Responsibility |
| --- | --- |
| [main.tsx](src/main.tsx), [session.ts](src/session.ts) | App shell, hash navigation, and shared actions |
| [ui.tsx](src/ui.tsx), [styles.css](src/styles.css), [navigation.ts](src/navigation.ts) | Reusable controls and cards, CSS design tokens and breakpoints, and directional focus |
| [catalog.ts](src/catalog.ts), [store.ts](src/store.ts) | Demo catalog and browser persistence |
| [library.tsx](src/library.tsx), [playback.tsx](src/playback.tsx), [youtube.tsx](src/youtube.tsx), [settings.tsx](src/settings.tsx) | Screen and dialog implementations |

## Validate

```sh
npx playwright install chromium
npm test
```

Set `PLAYWRIGHT_CHROMIUM_EXECUTABLE` to use an existing Chromium binary. The [visual suite](tests/visual.spec.ts) captures all 22 screens at 1440 × 810 and crops all five dialogs to their exported bounds. It writes renders, side-by-side comparisons, and per-image RGB metrics under `test-results/`. The [workflow suite](tests/workflows.spec.ts) covers profile isolation, filtering and favorites, playback and catch-up, downloads, YouTube pairing, Home scrolling, and mobile and TV-sized navigation.

The [visual suite](tests/visual.spec.ts) uses the bundled TV font (`LiberationSans`) across all 22 screens and 5 modals in `references/` (including [current browse captures](references/current/)) and enforces a 1% changed-pixel limit. Clicking a channel selects it in the preview; Play opens playback. Grid hearts are passive indicators. Hold Enter or the pointer on a title, or right-click it, to open its favorite action. Pass `--update-snapshots` to `playwright test` to re-baseline `references/`. Management layouts in the standalone `apps/web-ui` fixture remain covered by the [shared UI snapshots](../apps/web-ui/tests/reference/). The suite also captures `local-library.png` for review.
