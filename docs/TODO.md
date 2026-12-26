# TODO

- [Local Library](#local-library)
- [Verification and handoff](#verification-and-handoff)

## Implementation workflow

Follow [AGENTS.md](../AGENTS.md) and the [repository map](ARCHITECTURE.md#repository-and-responsibilities). Use the decisions below as defaults for unattended work. An explicit owner assignment to implement Local Library approves that work.

- **KISS.** Read the current diff and relevant code once. Follow an existing working flow from Rust through the shared React UI. Keep changes local to that flow and preserve unrelated edits.
- **YAGNI.** Build the requested behaviour directly. Skip generic frameworks, speculative configuration, unrelated refactors and new tooling. Keep dependencies locked. Use synthetic fixtures and temporary data. Leave the Python reference client and operator installations alone.
- **DRY.** Extend the existing queries, controls, jobs and playback services. Keep each rule in one place. Add focused cases to existing suites as you work, then run them together. The steps below describe implementation order and have no intermediate test gates.

## Local Library

Index administrator-configured, read-only movie and show folders on the Media Hub server. Use the current login, Movies and TV Shows screens, and profile state. No Jellyfin service or network metadata lookup is required. Keep downloads and recordings separate. Start with one movie and one episode working through the existing stack, then finish the remaining cases using the same path.

### 1. Configure access and discover media

Add default-empty `accounts[].local_libraries` and `clients[].local_library` (default `none`) to private JSON in `crates/media-hub-server/src/config.rs`. Example account fields follow.

```json
{
  "local_libraries": [
    {"id":"films","label":"Family films","kind":"movie","path":"/library/movies"},
    {"id":"shows","label":"TV collection","kind":"series","path":"/library/shows"}
  ]
}
```

- In `state.rs` bind `read` to browsing, playback and personal edits. `manage` adds scan and cancel. Expose boolean `local_library` and `local_library_manage` capabilities only with configured roots and appropriate access. Preserve profile exclusions. Keep Settings disabled and make no local calls for missing capabilities, denied grants or no roots. Only server configuration can change paths. Reload on restart.
- Require unique `config::valid_id` values, nonempty labels, typed absolute roots and no overlap with another root, state, private config, web assets or downloads. Document read-only Compose mounts such as `/srv/films:/library/movies:ro`. Missing mounts leave other roots and IPTV usable.
- In `media-hub-core` use one directory-relative, no-follow open helper for discovery, artwork and streams. Reject traversal and symlinks at every component. Verify the opened file, skip nonregular files and never expose paths in APIs, logs or events. Never write, rename or delete source files.

Use this synthetic fixture for parser, scan and playback cases. Expect two top-level titles, two seasons and three playable episode rows.

```text
Movies/
  North Pier (2024) [tmdbid-12345]/
    North Pier (2024) [tmdbid-12345].mp4
    movie.nfo
    poster.jpg
Shows/
  Signal House (2022) [tvdbid-67890]/
    tvshow.nfo
    Season 00/
      Signal House S00E01 - First Light.mkv
    Season 01/
      season.nfo
      Signal House S01E01-E02 - Arrival.mkv
      Signal House S01E03 - Return.mp4
      Signal House S01E03 - Return.nfo
      Signal House S01E03 - Return-thumb.jpg
```

| Input | Parsing rule in `media-hub-core` |
| --- | --- |
| [Movies](https://jellyfin.org/docs/general/server/media/movies/) | Match the exact folder stem, optionally followed by a version label separated by a hyphen, period, underscore or brackets. Group versions under one title. |
| [Shows](https://jellyfin.org/docs/general/server/media/shows/) | Parse numeric `Season N` and case-insensitive `SxxEyy` with optional titles. Require matching season numbers. Group equal ranges as versions. Keep a range as one row and progress record. Advance numerically from E01–E02 to E03. List `Season 00` specials separately, including descriptive filenames, outside regular automatic progression. |
| [Identifiers](https://jellyfin.org/docs/general/server/metadata/identifiers/) | Extract optional year and recognized IMDb, TMDb and TVDb tags for display and matching. Never merge copies across roots by title or provider ID. |
| [NFO](https://jellyfin.org/docs/general/server/metadata/nfo/) and [artwork](https://jellyfin.org/docs/general/server/media/movies/#metadata-images) | Prefer `movie.nfo` over the movie stem, `tvshow.nfo`, `season.nfo` and episode-stem NFOs for title, year, plot, runtime, genre and IDs. Use filenames for hierarchy. Limit XML to 1 MiB and depth 32. Reject DTDs, external references and imported watch state. Prefer episode `-thumb`, then season/show art. Use `poster`, `folder`, `cover` in order and `backdrop` before `fanart`. Accept verified JPEG, PNG or WebP up to 2 MiB. Fall back to parsed labels and placeholders. |
| [Exclusions](https://jellyfin.org/docs/general/server/media/excluding-directory/) | Honour empty `.ignore` files for entire subtrees and nonempty files as relative Git-style patterns. Skip extras, trailers, samples, hidden media and sidecars before version grouping. Report split parts, conflicting ranges, disc layouts and unsupported formats as skips. |

Support direct MP4, MKV and WebM playback. Leave transcoding, external track discovery, filesystem watchers and source file management out. Use existing libraries or a focused parser dependency with its lockfile update when necessary.

### 2. Publish a stable index and expose scan controls

In `crates/media-hub-library/src/services.rs` append the next transactional migration (32 on schema 31). Update the version guard and assertions. Use a local namespace per stable logical account and `Library::catalog_profile` for each authorized profile. Keep local IDs and progress stable across portal changes.

- Reuse `categories` (one per root), `media`, `membership`, metadata, search, series hierarchy and coverage. Keep episode watch keys as `[show_id,season_id,episode_id]`. Reuse favourites, exclusions, watch, history and delivery tables. Clean up the mapped personal state on profile removal. Preserve shared items and existing user data.
- Store only local facts missing from those tables. Key root state by namespace and root ID with directory identity, generation, availability and last success. Map relative files to stable opaque title/episode and version IDs with role, parent, file identity, size and modification stamp. Index root/path and file identity. Keep display data in the existing catalog. Avoid a second catalog or job framework.
- Queue one scan per root at startup or on demand. Coalesce duplicates. Use one blocking worker outside the request path. Keep file I/O outside write transactions. Skip parsing unchanged files and reconsider changed sidecars. Preserve IDs on unambiguous same-root renames using file identity, size and modification stamp. Keep group progress while a version survives. Give unrelated replacements fresh IDs, even at the same path.
- Stage bounded batches using existing [catalog limits](ARCHITECTURE.md#storage-invariants-and-schema). Check cancellation between batches and recheck mount identity before publishing. Commit a complete root's diff, search and hierarchy together. Only changed content advances its generation. Ignore canceled or interrupted staging on restart. Read errors, invalid ignore rules, limit failures and missing or replaced mounts preserve the last good snapshot. Show offline titles as unavailable. Only a verified complete scan retires missing entries. Removing a root revokes access and removes its index entries only.

Register these routes under `/api/v1/local-library` using existing auth, origin and error handling. Accept configured IDs only. Return 400 for invalid input, 403 for insufficient permission, 404 for hidden, foreign or missing IDs and 409 for cancellation after commit begins.

| Route | Behaviour |
| --- | --- |
| `GET /roots` | Return `{items}` in config order with visible `id,label,kind,available,count,last_success,state,examined,skipped,code`. Include the active job ID for managers. |
| `POST /roots/{id}/scan` | Managers start or join a job. Return 202 with `{job,state}`. |
| `DELETE /scans/{job}` | Managers cancel an authorized queued or running job. Return 202 with `canceling`. |

Use the existing job states and sanitized errors. Refresh status only while work is active and Settings is visible. Publish scoped `local-library` events after inventory or availability changes. Reuse existing personal events and resync. Invalidate affected local and mixed views. Keep unchanged lists and focus intact.

### 3. Connect the catalog and player

Extend `api.rs`, `media.rs` and `apps/web-ui/src/server-api.ts`. Keep existing kinds and use one optional `source` field. Omission preserves portal behaviour. Allow `all` only for combined reads. Return a concrete `portal` or `local` for each opted-in item. Reject unknown or unsupported source combinations before provider work. Never retry a local action against IPTV.

| Flow | Reuse and changes |
| --- | --- |
| Browse | Fetch categories and counts per source. Use `/catalog?kind=movie&source=local&category=films&window=true` for a root and `source=all` without a category for Everything. Reuse windowed browsing. Keep compact indexes, coverage and provider refresh on portal paths. |
| Combined lists | For catalog, Search, Favourites, History, Continue Watching and Watch Next, combine authorized lightweight rows in one SQLite snapshot before ordering, counting and paging. Apply exclusions within each source. Keep existing sorts with source as the final tie-break. Hydrate the page with the correct profile. Retain YouTube's current merge. |
| Identity and edits | Include source in revisions, cache and focus keys, `itemKey`, routes, edits and playback, including `after_source` for `after_series`. Use mapped-profile watch, favourite and Watch Next mutations. Keep local items out of transfers, portal sync, favourite reconciliation and remote commands. |
| Details and artwork | Read the indexed hierarchy locally. Return availability and `versions:[{id,label}]` for playable items. Serve authenticated art by source, kind, ID and role through `artwork.rs`, `server-bridge.ts` and `TvServer.kt`. Scope episode IDs to their show and preserve existing channel artwork. |

In `sessions.rs` extend the existing playback selection with `source` and optional `version`. For example, use `{"source":"local","kind":"series","id":"s_301","season":"n_401","episode":"e_501"}`. Resolve the visible parent chain and verify the file before `begin_playback`. Return 404 for foreign IDs and 409 `version_required` or `local_media_unavailable` for missing choices or stale files. Include the version in idempotency checks.

Reuse the saved-stream ticket route and `transfers.rs` Range logic with a verified open file, correct MIME type and independent read positions. Bypass provider locks and stream slots. Check access and identity on every request. Close revoked leases. Bind start, checkpoints, teardown and closed-lease retries to the original mapped profile and logical movie or episode. Preserve [watch semantics](ARCHITECTURE.md#product-behavior-and-watch-semantics) across versions and portal changes.

### 4. Finish the shared screens

- In `ServerBrowse` and `ServerList` group labelled local roots after Everything and Favourites, before portal categories. Badge local results. Reuse sort, pin, filter, details, context menus, remote keys and focus restoration. Hide Download and provider refresh for local titles. Managers can rescan a selected root.
- Use one version chooser for all play entry points. Skip it for a single file. List unlabelled first, then label and ID. Back cancels before starting playback. Explain offline and unsupported codec errors. Disable Play when offline.
- In Settings → Local Library show permitted roots, progress and results. Managers get Scan, Cancel and Retry. Keep focus on the same root. Mirror the shared UI in the fixture and mockup using synthetic read and manage grants. Keep default and stale routes disabled until authorized.

### Acceptance cases

| Where | Cover once |
| --- | --- |
| Rust library and core | Upgrade a populated database and open a fresh one. Check the example tree, a second version, malformed metadata, exclusions, unchanged rescan, rename, replacement, added episode, cancellation and mount loss. Preserve user state and source bytes. |
| Rust server | Use two profiles and colliding portal/local IDs across a page boundary. Check denial, hidden roots, duplicate scan requests, traversal, symlink swaps, stale leases and playback with a stalled provider. For a 1,024-byte file check 200, `bytes=10-19` → 206 with ten bytes and `bytes=1024-` → 416. |
| Shared clients | Reuse `tests/a4_browser_fixture.py` media in temporary roots. In `production.spec.ts` scan, find, play, seek and resume across sessions. Verify E03 follows the combined episode. Cover disabled, read, manage and offline states in the existing UI and mockup suites. Extend `TvServerTest.kt` for authenticated art and ticket handling. |

## Verification and handoff

**Batch verification once.** Add regression cases alongside the code. Run an earlier check only to resolve a concrete blocker. Reuse results for unchanged code and build each artifact once. Use the [development prerequisites](DEVELOPMENT.md#prerequisites-and-local-builds).

```sh
cargo test --locked -p media-hub-library -p media-hub-core -p media-hub-server local_library
CI=1 npm --prefix apps/web-ui test -- --grep 'Local Library'
CI=1 npm --prefix mockup test -- --grep 'Local Library'
cargo build --locked -p media-hub-server
npm --prefix apps/web-ui run build:browser
CI=1 MEDIA_HUB_BROWSER_TEST_FORMAT=mp4 npm --prefix apps/web-ui run test:browser -- --browser=chromium --grep 'Local Library'
git diff --check
```

For Kotlin changes include `apps/android-tv/gradlew -p apps/android-tv :app:testDebugUnitTest --tests '*TvServerTest*'`. Review the diff and any intentional snapshot changes once. If checks fail, group fixes by cause and rerun only affected checks and their prerequisites. If the same failure persists, investigate or report the blocker instead of retrying unchanged work. Zero selected tests, skipped checks and unavailable tools are unverified. Continue independent work.

Update [architecture](ARCHITECTURE.md) and the [user guide](USER_GUIDE.md) with shipped behaviour, configuration and recovery. Keep reusable test instructions in [development](DEVELOPMENT.md#regression-and-testing). Report changes, checks run and remaining gaps. Remove completed plan text without disturbing unrelated TODOs.

Leave broad regression and performance runs to CI or [release qualification](DEVELOPMENT.md#physical-and-performance-qualification) unless a specific regression warrants them. When a broader run is required, use its results for the checks it covers. Keep Local Library disabled by default pending migration, authorization, browser and physical Android TV checks with authorized media. Report any outstanding device checks separately.

## Optional aspirations (not committed)

- A minimal desktop wrapper only if browser playback has a demonstrated unresolved limitation; reuse the shared UI.
- External subtitle discovery, caching and language/offset controls, only if needed.

Do not implement speculative functionality as part of routine bug fixes.
