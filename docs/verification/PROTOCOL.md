# Protocol and reference backend verification

These commands retain useful regression coverage from the former desktop development effort. They are not an active milestone. Legacy environment variable names are retained because the tests read them.

Run from the repository root after installing the Python dependencies with `uv sync --locked`.

```sh
cargo test --locked --workspace
uv run --no-sync python -m unittest discover -s tests -q
cargo test --locked -p iptv-core transfers::tests::captures_http_movie_hls_episode_and_live_recording -- --ignored --exact
cargo test --locked -p iptv-desktop transfers::tests::plays_saved_episode_from_downloads_with_portal_disconnected -- --ignored --exact
```

The workspace suite includes a synthetic HTTP portal on loopback. The capture test needs FFmpeg and FFprobe. The saved-episode test also needs a GTK display and the GStreamer plugins listed in [desktop setup](../DESKTOP.md).

| Check | Evidence |
| --- | --- |
| Generic and MAG520 authentication | The HTTP fixtures check shell discovery, request order, profile fields, headers, cookies, generic handshake fallback, refreshed authorization, and the request limit after a transient error. |
| Catalog and series | The fixtures check provider order, pagination, duplicate IDs, title types, and errors on incomplete hierarchies. Shared-core and library tests check cached browsing, account isolation, cancellation, exclusions, and migration. |
| Playback and acquisition | The fixtures check live tuning, episode file fallback, the content user agent, and cleanup of signed links. The capture and offline tests exercise the media paths. The library tests check batch queue order, deduplication, and transaction rollback. |
| Favorites and credentials | The fixtures check live replacement lists, VOD per-title changes, rejected unfiltered results, and verification after a mutation. The desktop settings tests check private files, keyring migration, and behavior when the keyring cannot save. |

## Authorized portal

Use an account you are authorized to access and select one available live channel, movie, and series. The smoke test reads the settings file and performs a small media read for each selection. It reads portal favorites and releases temporary VOD links.

Set the settings path and six catalog values in the environment. The live channel, movie, and series IDs are catalog IDs.

| Variable | Value |
| --- | --- |
| `IPTV_M6_PORTAL_SETTINGS` | Desktop `portal.json` path, under `$XDG_DATA_HOME/iptv-player` or `~/.local/share/iptv-player` |
| `IPTV_M6_LIVE_CATEGORY`, `IPTV_M6_LIVE_ID` | Live category and channel |
| `IPTV_M6_MOVIE_CATEGORY`, `IPTV_M6_MOVIE_ID` | Movie category and title |
| `IPTV_M6_SERIES_CATEGORY`, `IPTV_M6_SERIES_ID` | Series category and show |
| `IPTV_M6_EXPECT_SEASONS`, `IPTV_M6_EXPECT_EPISODES` | Optional counts from the reference client on the same account |
| `IPTV_M6_SKIP_LIVE_MEDIA` | Set only to run a catalog and EPG check without opening the live stream |

```sh
cargo test --locked -p iptv-desktop portal_smoke::authorized_portal -- --ignored --exact --nocapture
```

Run the same suite with each provisioned device mode available for live verification. Record the device mode and results without profile credentials, signed URLs, or raw response bodies. Catalog-only live checks leave live playback unverified. The scripted fixtures cover favorite mutations, resume updates and authentication failures without changing the authorized account.
