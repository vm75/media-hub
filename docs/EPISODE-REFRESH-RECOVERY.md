# Episode refresh recovery

The December 16 investigation found that the catalog performance work did not
make episode browsing progressive. The original TUI reads seasons first and
loads selected seasons on demand. The production UI now uses a cache-only
series browse response and scoped, deduplicated refresh jobs.

## Upgrade an existing local installation

1. Stop the server before backing up its data. Use the database path in the
   actual server JSON configuration (the path is relative to that file).
   Do not assume the database filename. With SQLite installed, make a
   consistent backup:

   ```sh
   DB=/absolute/path/to/your/library.sqlite
   sqlite3 "$DB" ".backup '$DB.before-episode-refresh'"
   sqlite3 "$DB.before-episode-refresh" 'PRAGMA quick_check;'
   ```

   For a container deployment use the host path of the mounted data directory.
   Back up the complete configuration/data directory as well, including
   credentials, with owner-only permissions.
2. Update both server and clients to the same branch/build. For a development
   checkout use `git switch main`, `git pull --ff-only`, and
   `make run-server MEDIA_HUB_CONFIG=/absolute/path/to/server.json`.
   Rebuild/install the matching Android TV APK when using TV.
3. Schema version 28 adds `series_scope_refresh`; it does not delete existing
   episodes, identities, watch history, favorites or transfers. Old episode
   scopes have no freshness timestamp and will be treated as stale on first
   visit. Do not delete the DB or update `series_coverage.complete` globally.
4. Open an affected show, choose its latest season, and use Refresh episodes
   if necessary. The UI first uses cached records and requests a scoped
   refresh; accepted episode pages become visible while the remaining pages
   load. A separate Refresh all seasons action is available when full
   coverage is required for bulk operations.

## Inspect progress without editing the database

```sql
PRAGMA user_version;
SELECT series, season, datetime(fetched,'unixepoch','localtime') AS last_completed
FROM series_scope_refresh
ORDER BY fetched DESC LIMIT 30;
```

An absent freshness record means not yet fully validated, not an empty season.
The timestamp advances only after a complete validated list. A failed page
retains previously known episodes; it never authorizes a deletion. If you
must revalidate an already refreshed scope, use the UI refresh action rather
than clearing tables.

## Decisions and outstanding work

- Playback outranks interactive selected-series/details reads; catalog demand
  and maintenance remain below interactive work. Existing single-provider
  ownership remains in place. No additional credentials or concurrent sessions
  are opened.
- Scope freshness defaults to one hour; browsing automatically checks stale
  selected scopes. Explicit refresh bypasses that TTL. New rows are persisted
  after each accepted page; full coverage is certified only with verified
  season lists. Old rows omitted from an individual scope are conservatively
  retained until a complete hierarchy reconciliation.
- An async scoped job survives the HTTP admission response. Automatic browsing
  handles can be withdrawn when leaving a selection. Already started provider
  commands finish before releasing their guard.
- Durable resume checkpoints (not just persisted observed rows), validated
  recent-first/tail probes, per-season episode windows and targeted event
  invalidation remain follow-up work. The current provider walk still starts
  at page one and requires all pages to certify freshness. The original
  complete-hierarchy API remains compatible for existing clients and bulk
  operations.
- The seven-day movie/series category TTL and the provider bootstrap deadline
  require separate qualification; shortening the TTL without validated cheap
  probes would reintroduce bulk crawl pressure. No parallel requests are
  enabled without provider-specific evidence.
- Live qualification: test an ongoing one-season show with thousands of
  episodes while a background category page is stalled; check cache-first
  time, first new episode, total provider calls, refresh completion, playback
  priority, navigation cancellation and watch history preservation.

## Display order and portal traversal

New installations default to newest-first seasons and episodes. The shared
order toggle changes both lists; an explicit saved oldest-first preference
is respected. The selected season remains selected when changing direction.
The refresh request carries that preference. With newest-first, page 1 is
used to discover the bounds, then pages are requested from the tail back to
page 2. Oldest-first walks pages 1, 2, 3, and so on. This relies on the same
provider-order convention already used for chronological playback; actual
provider ordering must be checked in live qualification. The complete list
is committed in canonical order irrespective of fetch order. No unverified
provider sort parameter is sent. Full-refresh season traversal also follows
the preference. Legacy playback and bulk API callers retain canonical order.

## Active-profile Watch Next refresh

The connected browser/TV client admits a profile-scoped refresh on startup,
profile change, foreground return and every 30 minutes while visible. The
server includes tracked shows that are already caught up (and therefore absent
from the visible shelf), but excludes hidden and unauthorized shows. Each
batch is bounded and withdrawable; a provider page already running is allowed
to finish. Playback and interactive reads outrank Watch Next, which outranks
catalog scans and general maintenance. Shared provider scope flights and
persistent freshness stamps prevent duplicate work across profiles.

For each tracked show, refresh the season directory and its latest season.
A missing baseline or reconciliation deadline requires a full selected-season
scan. Otherwise use page 1 for bounds and inspect the tail newest-first until
a complete page agrees with cached identities, titles, numbers and canonical
ranks, with an unchanged first-page anchor. New observations are merged without
deleting history or claiming complete coverage. A tail probe does not prove
that older pages are unchanged: full reconciliation is due every 24 hours.
Older seasons are not periodically crawled; opening or explicitly refreshing
one remains the way to check its updates. No database cleanup is required. Progress notifications are coalesced when
new pages arrive, rather than waiting for a large season to finish.
Schema 29 adds separate probe timestamps, preserving prior data. The actual
interval depends on the number of tracked shows, portal availability and
interactive load; the 30-minute interval is a scheduling target, not a guarantee.
