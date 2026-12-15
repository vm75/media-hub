# Watch Next, show controls and Downloads focus

Temporary implementation checklist for `fix/watch-next-and-downloads-focus`, based on `main` at `5ec794c`. Delete this file once implementation and verification are complete. Keep lasting behavior and verification results in the existing guides.

## Expected behavior

Use the existing **Watch Next** name for the watch list. A profile's selection persists until removal. The toggle reflects membership even when Home has no card. Playback, watched changes, refreshes and new releases leave the selection alone.

For a tracked show, scan all seasons in canonical episode order. Find the furthest episode marked watched, regardless of playback timestamps or display sort. Offer the first unwatched episode after it, or the first episode if none are watched. Earlier gaps still count toward the show's watched status. Never fill a gap by changing watch flags automatically.

| State for a show with two seasons of three episodes each | Home Watch Next | Show toggle |
| --- | --- | --- |
| Never added or explicitly removed, S1E2 watched | Absent | Unwatched |
| Added, none watched | S1E1 | Unwatched |
| S1E3 watched, earlier episodes skipped | S2E1 | Unwatched |
| S2E2 watched, then S1E1 watched | S2E3 | Unwatched |
| Only S2E3 watched | Absent, still tracked | Unwatched |
| All watched | Absent, still tracked | Watched |
| S2E4 arrives after either previous case | S2E4 after refresh | Unwatched |
| Mark the entire show unwatched | S1E1 | Unwatched |

### Proposed defaults to verify

- Keep the existing suppression while a show is in Continue Watching. Reevaluate Watch Next on finish or dismissal. Keep Resume's independent playback behavior.
- Preserve explicit series additions unless subsequently hidden. Previously inferred membership from playback and automatic YouTube subscriptions become opt-in. Preserve watch history, progress, favorites and separately queued videos.
- Keep **Start watching from here** as an explicit combined action because its confirmation promises to add the show. Ordinary episode playback never opts in.
- For a tracked YouTube subscription with no watched uploads, start with the newest available upload. Once there is watch history, advance in publication order. This starting point differs from a show's first episode and needs product review.

## 1. Restore Downloads navigation on Android TV

- [ ] Reproduce [A4-K03](KNOWN-ISSUES.md) in the server-backed TV flow in `apps/web-ui/tests/a3-server.spec.ts`. Seed multiple rows with different actions. Reach Downloads from the sidebar using only remote keys. Assert the actual focused element after each press. Do not use clicks or programmatic focus to enter the list.
- [ ] Inspect `ServerDownloads` in `apps/web-ui/src/server-app.tsx` and the key handler in `navigation.ts`. The sidebar already targets the active tab. The list has removal recovery, but tab-to-row movement relies on geometric scoring. Confirm the failing destination before changing it.
- [ ] Give Downloads explicit movement within its own page using the existing visible, enabled controls and focus helpers. Keep dialog and player key handling first. Leave other screens' directional scoring unchanged.

| Starting focus | Remote behavior |
| --- | --- |
| Downloads in sidebar | Right enters the selected status tab. Also check arrival after queuing a transfer. |
| Status tab | Left and Right select adjacent filters. Left at the first tab returns to Downloads in the sidebar. Down enters the first enabled action of the first available row, preferring the primary action over Delete. |
| Row action | Left and Right traverse enabled actions. Left from the first action returns to the sidebar. Up and Down visit adjacent rows, keeping the action when available and otherwise using the primary action. Up from the first row returns to the selected tab. Down at the end stays put. |
| Empty or loading filter | Stay on the tab if there is no target. Keep error Retry reachable. A completed request must not steal focus. |

- [ ] Exercise All, Active, Completed, Queued and Failed / canceled. Include Play, Cancel, Stop recording, Retry and Delete-only rows. Check scrolling and repeated keys. Arrows must never start playback, change a transfer or open a confirmation.
- [ ] During two-second polling, preserve focus by transfer ID and action. If an action vanishes, prefer a surviving action on that row, then the next row, previous row or active tab. Reuse removal recovery where possible. Verify deletion confirmation, Back, cancellation, last-row removal and return from playback.

## 2. Recover incomplete show details

- [ ] Reproduce A5.3-K01 using the partial cache setup in `crates/media-hub-server/src/tests.rs` for `watch_next_latest_syncs_incomplete_series_before_marking`. Cover cold, partial, complete, genuinely empty and failed refresh cases.
- [ ] In `media.rs`, change automatic loading in both `series` and the post-lock check in `sync_hierarchy` to fetch incomplete coverage even when rows exist. Rename the empty-only flag to match. Reuse the existing coalesced refresh and full traversal in `media-hub-core/src/series.rs`. Keep explicit refresh unconditional and complete-cache opens local.
- [ ] Keep cached episodes and watch IDs safe on failure. Show progress and actionable Retry in details. Prevent request loops and stale responses after switching shows. Keep server checks in `api.rs` and `transfers.rs`. Enable series and season bulk actions once coverage is complete and the selection has episodes. Preserve download confirmations.
- [ ] Verify the existing all-episodes check and transactional `mark_series`. A single gap makes the toggle unwatched. Pressing it marks every episode across seasons watched. Pressing again clears all watched flags and resume positions. Check the badge, details, Home and a second client after success and a rejected request. Season actions stay scoped.

## 3. Separate show membership from Home selection

- [ ] In `media-hub-library/src/personalization.rs`, use explicit profile preferences for both `watch_next_tracked` and `PersonalView::ContinueSeries`. Respect legacy hidden entries, remove the playback-derived fallback, and make add/remove idempotent. Keep provider aliases, profile visibility and parental filtering intact.
- [ ] In `watch_next_episode`, derive the next episode from ordered `series_status` rows. Retire the special latest marker as a selection rule. Keep **Mark latest as watched** scoped to the last episode. Recompute after undoing that flag. Keep the all-watched badge independent in `lib.rs` and `services.rs`.
- [ ] Check `api.rs` history limiting. Apply the 50-card limit to eligible results so skipped or suppressed shows cannot crowd out later candidates. Use indexed profile lookups. Verify newly discovered episodes appear after hierarchy refresh without re-adding the show.
- [ ] Test the table above, reverse display order, duplicate aliases, new seasons, remove then play, restart, two profiles, Continue Watching transitions and more than 50 candidates. Confirm no new portal traversal per Home card.

## 4. Add subscription-level YouTube tracking

- [ ] In `crates/media-hub-server/src/youtube.rs`, persist explicit channel IDs per profile independently of the expiring video queue. Return membership with subscription and favorite channel data. Reuse the channel Watch Next endpoint, validate IDs, publish profile updates and keep existing removals effective.
- [ ] In `apps/web-ui/src/server-api.ts` and `server-youtube.tsx`, replace the hidden-only restore control with a persistent Add/Remove toggle in the selected subscription's actions. Preserve focus, pressed state, busy handling and rollback on failure. Verify both clients update after removal from Home.
- [ ] Select one automatic card per tracked subscription by publication order, with a deterministic tie-breaker. Ignore earlier unwatched gaps. Keep subscription browsing and favorite filters independent. The feed caches only ten recent uploads per channel. Test a watched boundary older than that window. Resolve missing pages for tracked channels as needed, reusing the existing cache and quota controls. Treat incomplete results as partial and avoid silently skipping ahead.
- [ ] Distinguish a displayed next upload from the newest upload. Make the Home watched action's label match its target. Keep channel **Mark latest watched** targeting the newest upload. Preserve external launch behavior, individual queue removal and deduplication when a video qualifies both ways.
- [ ] Replace tests that assume automatic inclusion. Cover opt-in, gaps, new uploads, undo, successful launch, disconnect/reconnect, profile isolation, manual videos from untracked channels and failed updates. Use synthetic provider responses.

## 5. Verify and finish

- [ ] Update shared TV tests and `apps/web-ui/browser-tests/production.spec.ts`. Exercise real server behavior where supported. Follow [shared UI](A0-A1-VERIFICATION.md), [browser](A4-VERIFICATION.md) and [Android TV](ANDROID-TV.md) prerequisites. Run from the repository root.

```sh
cargo test --locked -p media-hub-core -p media-hub-library -p media-hub-providers -p media-hub-server
cargo build --locked -p media-hub-server
npm --prefix apps/web-ui ci
npm --prefix apps/web-ui run build
npm --prefix apps/web-ui test
npm --prefix apps/web-ui run build:browser
npm --prefix apps/web-ui run test:browser
MEDIA_HUB_BROWSER_TEST_FORMAT=webm npm --prefix apps/web-ui run test:browser -- --browser=firefox
apps/android-tv/gradlew -p apps/android-tv :app:assembleDebug :app:testDebugUnitTest :app:lintDebug
```

- [ ] Repeat the Downloads path with a physical Android TV remote, including a long list and active recording. Check the show and subscription toggles across TV and browser with the same profile, then switch profiles. Record device, results and any blocked checks.
- [ ] Update [Android TV](ANDROID-TV.md), [navigation](UI_NAVIGATION.md), [database behavior](DATABASE.md) and applicable [TV](A3-VERIFICATION.md) and [browser](A4-VERIFICATION.md) verification records. Update the [backlog](KNOWN-ISSUES.md) only for verified outcomes. Keep unrelated navigation work open.
- [ ] Review the branch diff and run `git diff --check`. Delete `docs/WATCH-NEXT-AND-DOWNLOADS-PLAN.md` as the final implementation step. Verify the final diff contains no temporary plan or links to it.
