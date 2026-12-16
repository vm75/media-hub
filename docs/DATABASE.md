# Database design and implemented schema

The original conceptual model below is a design reference, not the actual table list. See implemented schema sections for current names. SQLite migrations; foreign keys enabled; transactional sync; indexes for profile/account, category membership, title and timestamps. Conceptual tables:
- portal_accounts (id, provider_type, config_reference); profiles (id, account_id, name).
- media_items (id, account_id, kind, provider_id, parent_id, title, provider_added_at, first_seen_at, availability); stable scoped identity; include parent scope where IDs are reused.
- categories (id, account_id, kind, provider_id, name); media_categories (media_id, category_id).
- metadata (media_id, source, payload, updated_at); thumbnail disk cache.
- watch_state (profile_id, media_id, position, duration, watched, last_played); watch_history (session_id, profile_id, media_id, started_at, ended_at).
- local_favorites (profile_id, media_id); portal_favorites (account_id, media_id).
- category_exclusions (profile_id, category_id); collections (id, profile_id, name); collection_items (collection_id, media_id, position).
- catalog_sync_state (account_id, scope, generation, completeness, refreshed_at); profile_preferences; downloads; subtitles; media_fts.
Everything is a query over visible category membership, not a stored duplicate list. Items in multiple categories remain visible if any included category remains. Pin favorites before chosen sort with deterministic ID tie-break. Failed or partial sync never implies removal. Preserve personalization for unavailable media. Caught-up status is derived from known episodes; unknown/incomplete episodes must not imply caught up.

## Implemented schema v3
The implemented names differ from the original planned names above. The library uses `profiles`, `media`, `categories`, `membership`, `sync_state`, `exclusions`, `favorites`, `watch`, `series_nodes`, `series_scopes`, `series_episodes`, `episode_identity`, `series_coverage`, `catalog_order`, and `metadata` from v1/v2. Schema v3 adds:
- `watch_sessions`: session ID, profile, media kind/ID, title, start/end timestamps, last position, duration, accumulated actual playing seconds, completed flag. The Recently played browse order uses the newest session ID per profile and channel or show with positive playing time or a completed session. Episodes map to shows through `episode_identity`. A 30-second minimum applies to recent history views; short sessions may still update resume state. Legacy `watch.last_played` contributes to recent VOD history. Clearing a live channel's history closes and resets its historical session counters for the selected profile, retaining session IDs to prevent late checkpoints from reviving cleared history; new sessions are unaffected.
- `profile_preferences`: key/value settings scoped by profile; catalog sort is the first exposed preference.
- `portal_favorites`: account/channel IDs, independent of local favorites.
- `collection_items.rank`: deterministic ordering; existing entries retain membership on migration.
Episode watch keys remain JSON arrays of portal series ID, season ID and episode ID. Profile IDs are preserved when renamed. Deleting an explicitly selected inactive profile removes its local personalization but does not remove the shared catalog or portal favorites. Excluded titles are filtered from derived views, not deleted from history.

## Implemented schema v4

`epg_programs` stores normalized program times, titles and descriptions by portal account and channel. `epg_refresh` records the age of each channel snapshot, including empty guides. Refresh replaces a snapshot atomically. A failed refresh can return the last cached guide. Playback uses the existing `profile_preferences` table for volume, mute, aspect, automatic episode continuation and preferred languages.

## Implemented schema v5

`transfers` stores the portal account, title, media kind and identity, transfer state, bytes written and an optional error. Episode identities use the same series, season and episode tuple as watch state. A saved episode uses the same profile resume state as a streamed episode. Live recordings and catch-up downloads use their transfer IDs for local playback progress. Schema v16 adds catch-up transfer identities (channel ID, archive date and programme ID), a snapshot of the channel title, and the original start time as Unix seconds.

The queue resolves media links when a job starts. SQLite stores no signed transfer URLs or media headers. Temporary files use numeric transfer IDs. Startup reconciles files published before a database commit and requeues interrupted movie, episode and catch-up downloads. Interrupted live recordings are marked failed.

## Implemented schema v6

The queue reserves each new media file's name in `transfers.filename` before capture. Saved files from schema v5 retain their numeric names and remain available offline.

Portal favorite refreshes store the account's favorite IDs and returned media in one transaction per scope (live or VOD). Known category memberships support profile visibility rules. Favorite refreshes do not mark categories as fully synced.

## Implemented schema v7

The library migrates portal account keys to hashes of the configured endpoint and MAC. Profiles, cached titles, watched state, favorites, guides and transfers retain their account associations. The first catalog refresh checks the existing snapshots against the stricter pagination and title-type rules.

The `portal_favorites` cache tracks live channel IDs and VOD title IDs in separate scopes. Each scope is replaced independently after a verified read.

## Saved desktop portal settings

GTK stores the active portal in `portal.json` beside `library.sqlite`. See [GTK setup](DESKTOP.md#build-and-run) for credential storage and the desktop data directory.

## Schema v8 — server connection profiles

`client_profiles` associates additional profiles with a configured client and its default profile. Watch rows, history, exclusions and preferences retain their profile keys. `server_favorites` is keyed by portal account, media kind and ID. The migration copies the union of existing local favorites into this server list without deleting legacy rows; legacy clients retain profile-local favorites. Server writes update the shared list only.

## Schema v9 — indexed server favorites

`media_provider_video` indexes the canonical provider video ID by portal account and media kind, including IDs that differ from catalog IDs. Server favorite reads start from the favorite sets and join indexed media IDs, without traversing the episode hierarchy. `portal_favorite_refresh` records successful live and VOD snapshots, including empty results; failed refreshes preserve the previous snapshot.

## Schema v11 — catalog ordering

A nullable `media.updated_at` records the last observed change to a catalog record (parent, title, raw metadata or provider added timestamp), not each refresh. Existing unchanged rows sort using `COALESCE(updated_at,added,first_seen)`. `media_browse_updated` indexes that expression for newest-first pagination; the existing case-insensitive title index supports both alphabetical directions. Profile favorites remain a separate indexed set; when pinned, the server merges bounded ordered favorite and ordinary pages before hydrating watch badges.

## Schema v12 — Live TV channel ordering

Two partial expression indexes on live media support channel-number ascending and descending, with missing or invalid numbers last. The number is read from the cached provider `number` field, never from the opaque media ID. Non-live catalog rows are excluded from these indexes.

## Schema v15 — episode history lookup

`episode_identity_by_watch` indexes existing episode watch IDs by portal account. Recent history, Continue Watching, and Watch Next can resolve episodes from a profile's watch records. The migration preserves stored watch IDs and progress.

## Schema v17 — persistent password sessions

`client_sessions` stores SHA-256 session-token digests keyed to a client password record. The server restores sessions whose password binding still matches the provisioned client and deletes invalid sessions at startup. Signing out deletes the individual session. Updating a client password and deleting that client's sessions happen in one transaction.

## Schema v18 — automatic adult detection only

The migration drops the obsolete `adult_overrides` table. Existing manual classification rules are discarded; the global parental PIN, profiles and category exclusions are unchanged.

Schema v19 adds `archive_availability` (portal identity, channel ID, last verified availability) and `archive_scan` (portal identity, last daily scan date). Only channels in a real category enabled in at least one account profile are scanned. Failed provider requests preserve previous results. Neither table contains stream URLs or credentials.

### YouTube playback order

The profile preference `youtube_played_at` maps video and channel IDs to their most recent external launch time in Unix milliseconds. Manual watched changes leave these times intact. No schema migration is needed.

### YouTube subscription feed cache

The server stores one expiring upload snapshot per profile in `profile_preferences` under `youtube.feed.v1`. The value contains the expiration time and normalized feed encrypted with AES-256-GCM using the configured YouTube key. Authenticated data binds the ciphertext to the profile, cache version and current refresh-token digest. The token and its digest are never written into the preference. Expired, unreadable or mismatched values are cache misses. Disconnecting or authorizing clears the value. The lifetime starts at 15 minutes and increases with subscription count to limit API use. Watched, hidden and favorite flags are applied separately on read.

## Schema v21 — playback delivery

The additive migration preserves existing watch state, history and shelf entries. The server uses one `watch_delivery` row per profile, media kind and ID. The row identifies the latest playback session and records Continue Watching eligibility separately from the resume position. New titles qualify after 30 seconds of actual playback. A dismissed item keeps its position and history. A qualifying replay can clear an earlier completion. Live TV keeps its separate history rules.

A client can retry a lost checkpoint after lease closure using the same authenticated client, profile, session number and playback start idempotency key. The server checks the current delivery row and rejects regressions in elapsed playing time. Starting another session for this item, dismissing it or explicitly changing its watched state supersedes the old receipt. This mechanism grants no stream access. The shared UI stores pending session numbers, request IDs and counters locally, without playback URLs. If local storage is unavailable, retries are limited to the running client.

The episode reset requires complete cached coverage. One SQLite transaction clears positions, assigns watched state by canonical episode order, invalidates affected delivery receipts, clears the hidden marker and explicitly tracks the series. Playback starts after commit. A failed playback start leaves the chosen episode available in Watch Next.

### Watch Next membership

Series and YouTube subscriptions use explicit profile preferences. Existing explicit series additions remain tracked unless hidden. Earlier playback and automatic subscription inclusion no longer imply membership. Watch and progress records remain independent of membership. Home computes its next item from ordered episode or upload data and the profile's watch flags. Independently queued YouTube videos retain their existing expiration.

## Schema v22 — remote credential storage foundation

The additive migration stores Android TV installation identities, owner binding and optional password-session digest, device and agent credential digests, revocation generations and explicit device/profile agent permissions. It stores no plaintext bearer secrets, command payloads, playback state or viewing history. Storage alone does not enable enrollment, socket authentication or MCP; those require the server integration in A5.6.

## Schema v23 — remote title candidate index

A title-only FTS5 trigram index is backfilled during migration and maintained by catalog insert, update and delete triggers. It supports bounded candidate retrieval without upstream requests. Remote ranking uses the existing profile membership and locked visibility policy before returning results; ordinary browsing is unchanged. No provider URLs or commands are copied into the index.

Schema v24 records the last validated profile for each remote device. This is discovery metadata only and never grants access; the existing owner binding and explicit agent profile permission must still be checked.

Schema v25 adds `catalog_scan` and `catalog_scan_rows`: per-provider/category validated VOD page checkpoints and staged raw observations. Cold VOD membership can be published incrementally; warm membership is reconciled only at successful completion. Recovery rechecks the previous page boundary before continuing. Live channels are not incrementally exposed while cross-category restrictions may be unresolved.

Schema v26 adds per-provider category-discovery freshness. Maintenance rechecks coverage independently of category discovery and prunes expired staging checkpoints in bounded batches; published snapshots are not deleted by pruning.

Schema v27 records the established owner of legacy catalog data and maps stable logical profile IDs to provider-specific storage profiles. A known single-provider legacy snapshot remains in place. Ambiguous legacy multi-provider snapshots are retained under their old account key, not attributed to an active provider. Each provider namespace has independent cached titles, metadata, episode data, exclusions, favorites, progress and transfers; logical login/profile and YouTube identity remain unchanged.

Staged VOD/series scans bound deduplicated observations to 250,000 rows and 256 MiB per category. The provider retains page-boundary data and hashes rather than all raw rows; terminal reconciliation reads the durable staged observations in order. SQLite read-only connections cache compact projections and ordered-window digests only while their observed data version remains unchanged. These caches are not persistent schema changes. Existing databases should be backed up before upgrading to schema v27; restore a matching database and binary together if rollback is necessary.
