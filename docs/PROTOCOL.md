# Stalker migration

The Python clients in `src/media_hub_tui/lib/stalker.py` and `stbemu.py` are the reference for Generic MAG250 and STBEmu MAG520 behavior. The Rust implementation lives in `crates/media-hub-providers/src/stalker.rs` and exposes portal operations independently of GTK.

- Generic authentication supports the legacy HTTP 404 handshake fallback and derives default serial and device IDs from the configured MAC. MAG520 discovers the same-origin shell and JavaScript assets, then authenticates with provisioned identifiers. A replacement profile token applies to subsequent requests. The provider retries transient reads and refreshes rejected authentication within a bounded request sequence.
- MAG520 loads the live channel snapshot during initialization and polls the watchdog while connected. A forced catalog refresh fetches a fresh snapshot. When the snapshot is unavailable, the provider uses the ordered-list endpoint.
- Catalog categories follow the Python naming rules. Ordered-list rows determine whether a title is a movie or a series. The provider checks advertised page coverage before publishing catalog, season, episode, or file results. It preserves provider order and deduplicates identifiers at the relevant scope.
- Live portal favorites send the complete updated channel ID list. Movie and series portal favorites send a per-title mutation. Both paths verify the resulting list before replacing the local portal favorites snapshot. A refresh fetches live favorite channel rows by ID and validates the filtered VOD list before caching favorite titles.
- Playback resolves file and episode IDs at play or capture time. The media client receives the signed URL and content user agent. API authorization headers and cookies stay with the portal. Cleanup uses the session that issued the playback link and preserves encoded query parameters in release requests.
- Metadata and short EPG use dedicated endpoints, with cached data available when a refresh fails. Short EPG responses can contain malformed slots. Keep usable programmes, reject a nonempty schedule with no valid entries and accept an explicitly empty schedule. Catalog metadata supplies title information on portals that decline the dedicated movie details endpoint. Account information is available to the shared provider.

[Run the protocol regression checks](verification/PROTOCOL.md) for synthetic HTTP fixtures and the opt-in authorized portal test. The fixtures use synthetic data modeled on the Python tests and sanitized capture summaries. Keep raw captures and provisioned device data out of the fixtures.

The shared playback worker makes a resolved MAG520 live link available before recording the last channel with the portal.

The [server differential fixture](verification/SERVER.md#verification) compares actual Python and Rust HTTP traces against the same synthetic portal. It supplements the reference protocol suite, not evidence of complete parity; the fixture checks query-key order and decoded values; exact HTTP byte encoding, remaining optional operations and live validation remain open.

Catalog scans remain serial and yield between pages. VOD/series checkpoints validate the previously accepted page and advertised coverage before resuming; identical overlaps are accepted, conflicting rows or missing reliable totals cannot authorize removal. Rate-limited API responses honor numeric and HTTP-date Retry-After (bounded to 24 hours) without sleeping while holding a provider request slot. Catalog retries and maintenance cool down separately from cached local reads.

No native portal search or parallel metadata mode is enabled. Serial scheduling retains independent cached-read access; a browse request can promote an already waiting catalog page. The local full-scope search and random-access catalog APIs do not issue provider calls.
