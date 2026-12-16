# Requirements

Android TV and browser are the production clients, sharing one UI and Rust server; browser is the desktop interface. A desktop wrapper is conditional on unresolved playback compatibility and must reuse the shared interface. Retain the Python terminal and GTK reference clients, keep protocol and library logic UI-independent, and preserve existing live/VOD/series browsing, favorites, playback and downloads. See the [implementation plan](ANDROID-TV-FIRST-IMPLEMENTATION.md) for device gates and shared UI scope.

- Live TV, VOD and Series each have a virtual Everything category, deduplicated and respecting exclusions.
- Category exclusions apply to browsing, search, filters and derived views; never erase history or cached content.
- Quick filter updates the current view as edited, locally, without a request per keystroke. Retain global search separately. Indicate incomplete catalog coverage.
- Sort name ascending/descending; Live TV also channel number ascending/descending; Movies and TV Series also last update. Pin favorites is optional. Provider added time, first-seen time and last observed update are distinct.
- Show cached title counts for visible categories, provider channel numbers in Live TV and season and episode counts for the loaded series hierarchy.
- Show thumbnails, channel logos, movie/show information and episode details. Cache images asynchronously and use an unambiguous iptv-org logo match when the portal has no usable channel artwork.
- Recently watched, resume movies/episodes, next unwatched episode across seasons. Record live history separately. Allow clearing a channel from the current profile's recently opened history; future viewing can add it again.
- Mark movie, episode, season, series watched/unwatched; marking a series affects known episodes only. Newly discovered episodes make it no longer caught up. Support mark through episode.
- Details actions and series resume priority follow the [Android TV behavior guide](ANDROID-TV.md#movie-and-series-details-actions) and are shared by Android TV and browser.
- Profiles share a portal account, catalog and server favorites, but own history, resume, exclusions, preferences and named custom collections. Collections do not mutate portal favorites. Legacy clients retain their reference-specific local favorites.
- Android TV and browser share playback UI with embedded video, fullscreen, tracks and navigation, subject to platform capabilities. Android TV uses Media3; browser uses HTML video/HLS.
- YouTube uses device authorization and external playback. The external app handles SponsorBlock where it supports it. Separate YouTube account connections per IPTV profile and password login are planned for A5.2. A5.7 hardening is accepted; remaining browser playback, artwork and concurrent playback checks are tracked in [known issues](KNOWN-ISSUES.md).
- Catch-up on provider-advertised archived programmes; server-managed catch-up programme, movie, episode, season and series downloads and immediate live recordings with progress, stop/cancel, retry, playback and confirmed deletion. Use a persistent server media volume and preserve authorized portal playback limits.
- A5.8 Local Library (deferred indefinitely; not required for release): scan server-local Jellyfin-organized folders and reuse existing metadata/artwork without requiring a Jellyfin server.
- Future: web subtitle discovery, cached external subtitles, language/offset settings; player-native rendering.

Verify shared behavior in core and protocol tests, preserve reference-client coverage, and qualify the production clients against the [platform acceptance gates](ANDROID-TV-FIRST-IMPLEMENTATION.md#11-milestones-and-acceptance-gates).
