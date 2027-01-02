# User guide

Deploy, connect, operate and recover Media Hub. For local builds, CI and releases, see [Development](DEVELOPMENT.md). For behavior and technical decisions, see [Architecture](ARCHITECTURE.md).

## Server deployment

Run the server natively or with Docker Compose v2 / Podman with a Compose provider (`podman compose version`). No container runtime is needed for native development or regression. Use Linux rootless Docker or rootless Podman where available. Both use the same OCI Containerfile and Compose file.

### Shared environment

From the repository root:

```sh
umask 077
cp .env.example .env
chmod 600 .env
# Edit .env locally; uncomment all three YouTube values only if configured.
```

Never commit or paste credentials into logs. Use literal dotenv assignments (single-quote secrets, no shell substitutions). The server loads the nearest .env from its current directory or ancestors before starting Tokio; run from the repository root for predictable results. Missing .env is allowed natively. Explicit process variables override .env defaults. Compose reads .env for interpolation and explicitly imports it as the service environment; service environment overrides env_file (the container's media path is /media). For a one-off Compose run, -e KEY=value overrides the service environment. No manual sourcing needed. Move existing exports from dist/env.sh into .env without the export prefix. Preserve the YouTube client ID, secret and token encryption key. Do not set empty values for disabled optional services; comment them out. Compose requires the file; .env.example is intentionally credential-free.

### Native

```sh
npm --prefix apps/web-ui ci
npm --prefix apps/web-ui run build:browser
cargo run --locked -p media-hub-server -- ~/.config/media-hub/server.json
# or make run-server (MEDIA_HUB_CONFIG can override its config path)
```

The native JSON can use 127.0.0.1:8080 and web_ui pointing at the absolute dist-browser path. MEDIA_HUB_DOWNLOAD_DIR is an absolute host path when enabled; FFmpeg and FFprobe must be installed. See [server configuration](#server-configuration).

### Containers

Choose one command prefix for all commands below:

```sh
docker compose version
# OR:
podman compose version
# Examples below use docker compose; substitute podman compose.
# After the publishing workflow has succeeded:
docker compose pull
# To build locally instead:
docker compose build
```

The image contains the compiled Rust server, production browser bundle, CA certificates, curl, FFmpeg and FFprobe; no build tools or credentials. It runs as UID/GID 10001, with no added privileges. HTTP is published on loopback port 8080 by default. The server config must bind 0.0.0.0:8080 inside the container. For TV and remote browsers, use your existing trusted HTTPS reverse proxy. Forward Host, WebSocket Upgrade, Range and streaming responses; redact playback-ticket paths from access logs. Do not expose plain HTTP authentication to the network. See [browser and TV connection](#connect-your-clients).

#### Standalone Compose without a checkout

```sh
umask 077
mkdir -p ~/media-hub
cd ~/media-hub
```

Save the following as `compose.yaml`. This standalone configuration uses the published Docker Hub image; no Git checkout or local build is needed.

```yaml
services:
  media-hub:
    image: ${MEDIA_HUB_IMAGE:-docker.io/vm75/media-hub:latest}
    env_file:
      - .env
    environment:
      MEDIA_HUB_DOWNLOAD_DIR: /media
    ports:
      - "${MEDIA_HUB_BIND_ADDRESS:-127.0.0.1}:${MEDIA_HUB_BIND_PORT:-8080}:8080"
    volumes:
      - state:/var/lib/media-hub
      - media:/media
    restart: unless-stopped
    stop_grace_period: 60s
    security_opt:
      - no-new-privileges:true
    cap_drop:
      - ALL

volumes:
  state:
  media:
```

Save as `.env`:

```dotenv
MEDIA_HUB_IMAGE=docker.io/vm75/media-hub:latest
MEDIA_HUB_BIND_ADDRESS=127.0.0.1
MEDIA_HUB_BIND_PORT=8080
MEDIA_HUB_TRACE=0

# Optional YouTube integration: configure all three together.
# MEDIA_HUB_YOUTUBE_CLIENT_ID='your-TV-client-id'
# MEDIA_HUB_YOUTUBE_CLIENT_SECRET='your-TV-client-secret'
# MEDIA_HUB_YOUTUBE_TOKEN_KEY='your-64-character-hex-key'
```

```sh
chmod 600 .env
docker compose pull
```

Use literal dotenv values, not shell expressions. Keep `.env` private. For YouTube configuration, see the [Google OAuth setup](#google-youtube-oauth). Generate the encryption key once with `openssl rand -hex 32` and preserve it across upgrades.

#### Fresh install / migration

Prepare a private staging directory (mode 700, outside the checkout) containing server.json and authorized portal JSON files, following the [server configuration](#server-configuration). Keep account/client IDs and tokens identical when migrating. In the staging copy only, set:
- listen: "0.0.0.0:8080"
- database: "library.sqlite" (or your existing relative path)
- web_ui: "/opt/media-hub/web"
- accounts[].settings: relative paths to the corresponding portal files.

Ensure JSON files are mode 600. Generate new tokens with openssl rand -hex 32 only for fresh installations. Preserve managed portal files and associated database/cache/encrypted YouTube credential files. Stop the native server and any other writers before copying an existing installation. Copy the complete configuration directory and any database/portal files stored separately, adjusting relative paths but not filenames or identities. Back up existing state before changing anything. If recordings are enabled, also back up the existing media directory. Keep the original source untouched until acceptance.

Import the staging directory into the new named volume (do not overwrite a live deployment):

```sh
# Set this to your prepared staging directory.
STATE=/absolute/path/to/staging
tar -C "$STATE" -cf - . | docker compose run --rm -T --no-deps --entrypoint tar media-hub -x --no-same-owner -f - -C /var/lib/media-hub
# Optional existing media, using its original directory structure:
tar -C /absolute/path/to/existing/downloads -cf - . | docker compose run --rm -T --no-deps --entrypoint tar media-hub -x --no-same-owner -f - -C /media
docker compose up -d --no-build
docker compose ps
curl --fail http://127.0.0.1:8080/api/v1/health
```

The transfer queue stores filenames relative to its configured media root; preserve the original media directory structure under /media. No transfer database path rewrite is needed. Verify existing recordings and downloads play on both clients before retiring the native installation.

The state volume holds JSON, SQLite/WAL, logo and artwork caches, managed portal files and encrypted OAuth credentials. The media volume holds recordings and downloads. Named volumes avoid host bind-mount UID and SELinux labeling problems: the image seeds both with ownership 10001; the runtime maps that ID when rootless. If first-use permissions fail, inspect with `docker compose run --rm --no-deps --entrypoint id media-hub` and `docker compose run --rm --no-deps --entrypoint ls media-hub -ld /var/lib/media-hub /media`. Do not chmod private files 777 or run the application as root. On SELinux hosts use runtime-managed named volumes; custom bind mounts require correct mapped ownership and private :Z labeling. Never mount the Docker/Podman socket.

#### Rootless Podman with existing host directories

If you prefer bind mounts over named volumes, use this standalone `compose.yaml` with a recent rootless Podman and a Compose provider that supports `userns_mode` and logging options. It uses the published image, without a source checkout or build. Run as the regular host user, not with sudo.

```yaml
services:
  media-hub:
    image: ${MEDIA_HUB_IMAGE:-docker.io/vm75/media-hub:latest}
    userns_mode: "keep-id:uid=10001,gid=10001"
    user: "10001:10001"
    env_file:
      - ${DATA_ROOT}/media-hub/media-hub.env
    environment:
      MEDIA_HUB_DOWNLOAD_DIR: /media
    ports:
      - "${MEDIA_HUB_BIND_ADDRESS:-127.0.0.1}:${MEDIA_HUB_BIND_PORT:-8080}:8080"
    volumes:
      - ${DATA_ROOT}/media-hub/data:/var/lib/media-hub:Z
      - ${DATA_ROOT}/media-hub/downloads:/media:Z
    restart: unless-stopped
    stop_grace_period: 60s
    security_opt:
      - no-new-privileges:true
    cap_drop:
      - ALL
    logging:
      driver: k8s-file
      options:
        max-size: "10kb"
```

Set `DATA_ROOT` to an absolute host directory in the Compose project's `.env` (or export it in your shell). Put application variables, including the existing YouTube credentials and encryption key, in `$DATA_ROOT/media-hub/media-hub.env`. The latter is the service environment file, not the source of Compose path interpolation.

Create the host directories as the regular user, and keep the environment file private:

```sh
# Replace with your actual storage root; match DATA_ROOT in .env.
export DATA_ROOT="$HOME/storage"
umask 077
mkdir -p "$DATA_ROOT/media-hub/data" "$DATA_ROOT/media-hub/downloads"
# For a new env file only; preserve an existing file and its secrets.
test -e "$DATA_ROOT/media-hub/media-hub.env" || touch "$DATA_ROOT/media-hub/media-hub.env"
chmod 600 "$DATA_ROOT/media-hub/media-hub.env"
```

For a native migration, stop the native server, back up its data and copy the complete configuration/database directory into `data` (including `server.json` directly at its root). Adjust the copied JSON as described in the migration instructions above. Copy existing downloads into `downloads` with their original relative paths. No tar import or database migration is needed for bind mounts. Keep both directories writable by the host user running Podman; keep sensitive JSON files mode 600. The keep-id mapping makes that user's host UID/GID appear as 10001:10001 inside the container. The private `:Z` label allows access on SELinux hosts; use dedicated directories, not shared system paths. Do not apply recursive chown, chmod 777, or disable SELinux as a workaround.

```sh
podman info --format '{{.Host.Security.Rootless}}' # must be true
podman compose version
podman compose pull
# Check access without starting the server; do not print credentials.
podman compose run --rm --no-deps --entrypoint /bin/sh media-hub -c 'id; test -r /var/lib/media-hub/server.json && test -w /var/lib/media-hub && test -w /media'
podman compose up -d --force-recreate
podman compose logs --tail=100 media-hub
curl --fail http://127.0.0.1:8080/api/v1/health
```

If the server reports `Cannot open configuration file`, confirm that `data/server.json` exists, the launching host user owns/can access it, the container reports UID/GID 10001, and the above read/write check succeeds. If the Compose provider rejects or ignores the keep-id or log options, update Podman/provider or use the named-volume setup. Back up the host directories and both environment files privately while the server is stopped. See [Podman run options](https://docs.podman.io/en/stable/markdown/podman-run.1.html).

#### Limit container logs

The rootless example above uses Podman's file-based `k8s-file` driver with a 10 KB maximum-size setting. Older messages may be discarded when the limit is reached; this is a log-file size setting, not a guarantee of exact total disk usage. For a Podman named-volume deployment, add just that `logging` block under the service (no keep-id change is necessary).

For Docker (including rootless Docker), instead use its JSON log driver:

```yaml
    logging:
      driver: json-file
      options:
        max-size: "10k"
        max-file: "1"
```

Insert this under `services.media-hub`, at the same indentation as `volumes`. Recreate the container with `docker compose up -d --force-recreate` or `podman compose up -d --force-recreate` as appropriate. Do not remove volumes. These settings bound container stdout/stderr logs, not reverse-proxy, system journal or application-managed files. Keep trace logging off unless troubleshooting. See [Docker log rotation](https://docs.docker.com/engine/logging/drivers/json-file/).

#### Backup and upgrade

```sh
umask 077
docker compose stop
docker compose run --rm -T --no-deps --entrypoint tar media-hub -cf - -C /var/lib/media-hub . > state.tar
docker compose run --rm -T --no-deps --entrypoint tar media-hub -cf - -C /media . > media.tar
# Back up .env privately as well.
docker compose pull
docker compose up -d --no-build
curl --fail http://127.0.0.1:8080/api/v1/health
```

Restore both archives together into fresh named volumes using the import commands above, with `cat state.tar | ...` and `cat media.tar | ...`. Restore the matching private .env and configuration. Keep the same Compose project name during upgrades. Do not use down -v unless deliberately deleting data. If reverting across a schema migration, restore the corresponding pre-upgrade database and media snapshot rather than running an older binary against newer state. Check both clients after restart.

See [release procedures](DEVELOPMENT.md#release-versioning-and-publication) and [Google OAuth setup](#google-youtube-oauth).

### Published images

GitHub Actions publishes the same Linux amd64 image to `ghcr.io/vm75/media-hub` and `docker.io/vm75/media-hub` only on pushed stable version tags (vMAJOR.MINOR.PATCH) matching VERSION on main. Each release publishes the plain version, v-prefixed version, latest and full commit SHA tags. A version increase merged into main automatically creates a stable tag and dispatches publication; ordinary pushes without version changes do not publish. Choose the registry or pin a release using MEDIA_HUB_IMAGE in .env. GHCR is the default. See [registry setup](DEVELOPMENT.md#ci). Private registries require a separate read-only login on the deployment host. No registry credentials belong in the server .env.


### Server configuration

Use a private directory (mode 0700), with private JSON files (0600) and an authorized portal configuration. Generate a fresh unique 256-bit token for each provisioned client using `openssl rand -hex 32`. Never commit real tokens or provider credentials. Preserve existing IDs and tokens when migrating.

```json
{
  "listen": "127.0.0.1:8080",
  "database": "library.sqlite",
  "web_ui": "/absolute/path/to/apps/web-ui/dist-browser",
  "accounts": [{"id": "home", "label": "Home", "settings": "portal.json",
    "local_libraries": [{"id":"films","label":"Family films","kind":"movie","path":"/library/movies"}]}],
  "clients": [{"id": "tv", "token": "REPLACE_WITH_64_HEX_CHARACTERS", "account": "home", "profile": "Default", "local_library":"manage"}]
}
```

Paths relative to the JSON resolve in its directory, except legacy local library roots, which must be absolute and disjoint from server state and web assets. Mount media read-only, for example `/srv/films:/library/movies:ro`. New setups manage categories directly in **Settings → Local Library** without editing JSON. Authorize or revoke a trusted library manager once using the server administration command:

```sh
media-hub-server --library-admin /path/to/server.json ACCOUNT CLIENT grant
media-hub-server --library-admin /path/to/server.json ACCOUNT CLIENT revoke
```

Local Library is enabled by default for all authenticated clients (`level = 3`, manager) so **Settings → Local Library** is always available after mounting your media directories read-only. You can still restrict individual clients to `Denied` (`0`), `Read` (`1`), or `Scan` (`2`) in **Settings → Local Library** or revoke/grant access via `--library-admin`. Legacy `accounts[].local_libraries` and explicit `clients[].local_library` fields are imported once per account (`read` = `1`, `manage` = `3`) and ignored after import. Upgrading to schema v35 automatically clears previously defaulted `level = 0` rows so existing setups gain access immediately without running `--library-admin`. Back up the database and configuration before upgrading. Optional `profile_id` must identify an existing profile in that account. In a container use `0.0.0.0:8080` and `/opt/media-hub/web`; publish only on loopback behind TLS. The service exposes `/api/v1/health` without authentication; use scoped credentials for other requests. See `crates/media-hub-server/src/config.rs` for current configuration fields. Do not use a keyring reference as a server portal JSON. Stop writers before backup/migration. Never open the production DB concurrently in the reference clients.

The Local Library routes are `GET /api/v1/local-library/folders`, `GET|POST /api/v1/local-library/roots`, `PUT|DELETE /api/v1/local-library/roots/{id}`, `GET|PUT /api/v1/local-library/details/{kind}/{id}`, `GET|PUT /api/v1/local-library/access`, `POST /api/v1/local-library/roots/{id}/scan`, `DELETE /api/v1/local-library/scans/{job}`, `GET /api/v1/catalog?kind=movie|series&source=local|all&category={root-id}`, `GET /api/v1/details?kind=movie|series&id={id}&source=local`, `GET /api/v1/artwork?source=local&kind=movie|series|season|episode&id={id}&role=poster|backdrop|thumb`, and `POST /api/v1/playback` with `{"source":"local","kind":"movie|series","id":"..."}` (returning an authenticated `/api/v1/saved/stream/...` ticket with HTTP byte-range support). Trusted managers can edit local movie and show details (title, year, synopsis, genres, and JPEG/PNG/WebP poster/backdrop up to 2 MiB) from the **Edit details** button on local title screens; edits persist across rescans and each field can be reset to the latest scanned value. A missing mount reports unavailable while leaving other roots and portal access usable. Local Library remains disabled by default until real-media, container, and physical Android TV qualification are completed.


Save `staging/portal.json` with your authorized Stalker provider settings. This example is for a generic device; replace the endpoint, MAC and other device identifiers with the values required by your provider. MAG520 configurations require their corresponding device fields and `mag520: true`.

```json
{
  "endpoint": "https://your-provider.example/stalker_portal/server/load.php",
  "mac": "REPLACE_WITH_AUTHORIZED_MAC",
  "serial": "",
  "device_id": "",
  "device_id2": "",
  "signature": "",
  "prehash": "",
  "hw_version_2": "",
  "adid": "",
  "profile": "Default",
  "mag520": false
}
```

```sh
chmod 600 staging/*.json
```

## Connect your clients

Open the server's HTTPS origin in a browser; Android TV connects to the same trusted HTTPS endpoint. Local browser loopback HTTP is allowed for development. Reverse proxy must preserve public Host, WebSocket Upgrade on `/api/v1/browser/events` and `/api/v1/remote/ws`, Range and streaming responses; do not buffer media. Redact `/api/v1/browser/stream/` and `/api/v1/saved/stream/` ticket paths and all credentials from logs.

On the first connection use **Use legacy client token** with the provisioned token. In Settings → Portal Management → Client password, set/reset a password (12–256 UTF-8 bytes). Subsequent sign-in uses the password, no Client ID required for an unambiguous match. Reset requires the original provisioned token (automatically supplied for token-authenticated connections); it revokes that client's password sessions. Keep the token private for recovery. Browser password sessions survive restart via HttpOnly cookies; removing the saved connection while online revokes its session. Android credentials are protected by Keystore. Use the sidebar profile menu and Settings → Profile Management to switch, add or rename authorized profiles.

The sidebar connection badge shows the running server version when connected and reported by the server. The version beside the Media Hub logo is the client version; these can differ after an independent server or Android app upgrade. Older servers that do not report a version omit the subtitle.

### Install Android TV

Download the signed APK matching the TV ABI from [GitHub Releases](https://github.com/vm75/media-hub/releases). Verify its SHA-256 checksum. Android API 26+ and Chromium 105+ WebView are required. To install with ADB, enable developer options and wireless debugging, pair using the pairing port, then connect using the separate debugging port:

```sh
adb pair TV_IP:PAIRING_PORT
adb connect TV_IP:DEBUG_PORT
adb devices -l
adb -s TV_IP:DEBUG_PORT shell getprop ro.product.cpu.abi
adb -s TV_IP:DEBUG_PORT install -r /path/to/media-hub-release.apk
```

Some devices support direct network debugging on port 5555 without pairing. Use the device serial reported by ADB. App ID is `top.aalay.mediahub`. A debug-signed installation cannot be upgraded with a production-signed APK; use the matching signing key or reinstall (local saved connections are erased).


### Upgrade from GitHub

Select **Check for app updates** on the connection screen or under **Settings**. Checking works without a Media Hub server connection. The TV contacts [GitHub Releases](https://github.com/vm75/media-hub/releases/latest) only when requested. No portal credentials or server tokens are sent to GitHub.

1. Review the installed and available versions. Choose **Download** for a newer stable version. Back cancels a pending check or download.
2. If prompted, open Android settings and allow Media Hub to install apps from this source. Return to Media Hub. Device policy may restrict this permission.
3. Confirm the update in Android’s package installer. Reopen Media Hub and check the installed version. You can disable the installation permission again.

The updater selects the release asset matching the device’s highest-priority supported ABI from `Build.SUPPORTED_ABIS` (falling back to the legacy unsplit filename if needed), and requires the exact [release APK name](DEVELOPMENT.md#release-versioning-and-publication), GitHub asset size and SHA-256 digest, matching package and signer, and a higher Android version code. The download uses the app’s private cache. Only the verified APK is shared with the installer through a temporary read grant. An APK signed with the debug key cannot be upgraded in place with the production key.

Versions without this button, including v0.1.1, need a one-time manual installation of the first release that includes it. Use the same signing key to retain app data.

## Everyday use

Watch History displays IPTV results in pages of 50. Media Hub preserves viewing state and recency but retains detailed closed playback sessions for 30 days. This does not remove watched flags or resume progress.

- Use categories and Everything to browse, the pencil to manage category visibility, and the filter to narrow cached results. Sort and pin favourites from the toolbar; settings are retained per profile/device. Hold OK or right-click a movie or TV show in grid or list view to play or resume, toggle favourites, download, mark watched or unwatched, or view title information. Shows also offer Watch Next membership. Downloading or marking an entire show requires all episodes to be loaded. Directional focus selects sidebar/categories/seasons; explicit actions require activation. Opening a movie or show focuses Play or Resume in the action toolbar. Catalog refreshes show a spinner in the lower-right corner.
- Home shows Continue Watching, Watch Next and recent channels. Long-press/right-click a recently opened channel and remove it to clear only its history; viewing again adds it back. Adult live channels never create viewing history, even when adult access is unlocked. The server removes existing history for positively identified adult channels during upgrade and subsequent classification updates; normal channel history is retained. Use the sidebar profile menu to switch. Favourites are profile-specific and reconcile their union to the portal.
- Settings → Portal Management → Parental PIN sets/resets the global four-digit PIN with the provisioned token; Settings → Profile Management → Adult channel access unlocks/locks the active profile. Adult live channels are filtered while locked; unlock expires on profile switch, logout or restart. Category exclusions remain independent.
- Live TV previews include audio; use Play for fullscreen. Use Previous/Next or Up/Down in fullscreen to change channels in the current list. In details, download a movie or episode directly, confirm a season/series queue. Record channel starts an immediate live recording, not a scheduled job. Downloads displays progress, stop/cancel, retry, playback and confirmed deletion. Keep server media directory writable and persistent. Saved files use authorized leases and Range; playback compatibility depends on the client.
- In Catch-up, choose a channel, date and completed programme to play or download. Refresh requests the selected channel and date from the portal. Previously loaded recordings remain available if refresh fails. Sort and Pin favourites apply to the full Catch-up channel list and are saved separately from Live TV. The heart edits the profile's Live TV favourites. Use Filter channels to find a channel by title and Clear search to recover from no matches. Playback Back restores the search and selection. Older servers provide Back and Refresh.
- In **YouTube**, choose **Subscriptions** or **Playlists** at the top of the category panel. On TV, press Up from the first control to reach the tabs and use Left or Right to switch. On mobile, tap the current library name to switch views. Swipe through the categories to its right. The library and playlist add buttons stay in place. In the desktop and mobile browser, select the magnifying glass to open search. An eye icon marks watched movies, shows and YouTube videos in the bottom-right corner of their thumbnails.
- **All playlists** shows Liked videos, playlists created by the linked account (including private ones) and playlists linked in Media Hub. YouTube does not automatically supply Watch Later or other creators’ playlists saved to your library.
- To link a public or unlisted playlist, choose **＋ Add playlist** above **All playlists** (the **＋** button on mobile), paste the YouTube playlist URL or ID and select **Add**. The link is available on devices using the same Media Hub profile. Refresh the playlist to see the creator’s changes. To unlink it, open the playlist and select **Remove link from Media Hub** beside the heart. This also removes it from playlist favourites. Neither action changes your YouTube account.
- Select a playlist to browse in its original order. Unavailable entries may leave gaps in the numbering. Search filters loaded playlist names or videos. Select the heart on a playlist to include it under **Playlists → Favourites** for this profile. Opening a video launches that individual video.
- Hold OK or right-click a YouTube subscription to toggle favourites, mark its latest upload watched or unwatched, or change Watch Next tracking. In an individual channel, hold OK or right-click a video and choose **Watch from this video**. Older uploads become watched. The selected upload and newer uploads become unwatched, and the channel returns to Watch Next without starting playback. This works in grid and list views, regardless of sort order. **All subscriptions** and **Favourites** omit both the channel menu and this video action.
- YouTube authorization is per IPTV profile. Connect in Settings → YouTube and complete the device authorization. External playback opens SmartTube/official YouTube on TV and a new tab on web; watched state records a successful handoff, not playback completion. SponsorBlock is managed by the external player where supported.
- See [navigation contract](ARCHITECTURE.md#navigation-contract) for specific focus behavior and [known issues](KNOWN-ISSUES.md) for compatibility limitations.

### Continue Watching and Watch Next

These controls work in Android TV and the browser. Update the server before the clients.

- When a movie finishes, the player closes and Home focuses another title in Continue Watching. If none remain, focus moves to Watch Next.
- When an episode finishes, Home focuses the next available episode of that show in Watch Next. At the end of a show, focus moves to another Watch Next card.
- YouTube controls its own playback. When you return to Media Hub or close the YouTube tab, Home focuses the next upload from the same subscription or the next entry in playlist order. Returning early works the same way. If there is no next video, focus moves to another Watch Next card.
- These suggestions can appear for this visit even when you haven’t added the show or channel to Watch Next. They don’t change your tracking preferences.

- A movie or episode enters Continue Watching after 30 seconds of playback. On-demand progress is saved every ten seconds and on pause, backgrounding, completion and exit. An interrupted save retries during playback or when the client reconnects or reopens the same profile. Replaying a completed title starts at zero.
- Hold OK or right-click a Continue Watching card and select **Remove from Continue Watching** to hide it without losing the saved position, deleting history or marking it watched. Watching again for 30 seconds brings it back.
- Hold OK or right-click a Continue Watching or Watch Next card and choose **Go to movie**, **Go to episode**, or **Go to video** to open the corresponding movie details, series episode list at that season and episode, or YouTube channel feed at that video without starting playback.
- Add a show to Watch Next from its details. Membership belongs to your profile and stays selected until you remove the show. Shows previously included solely because of play history need to be added.
- Home offers the first unwatched episode after the furthest watched episode across all seasons. If you have watched none, Home offers the first episode. Skipped episodes still count toward the show's watched status. A show with no later episode stays tracked and can return to Home when a new episode is discovered.
- Focus a Watch Next episode with the D-pad or keyboard, or hover over it in the browser, to see its episode number/title, date and synopsis above the card. Only available metadata is shown.
- Hold OK or right-click a Watch Next episode. **Mark current episode as watched** (the default) marks only the displayed episode and advances Watch Next to the next eligible cached episode. **Mark latest as watched** acts on the latest cached episode without waiting for older seasons to load. Marking that episode unwatched restores the eligible Watch Next card immediately. The active-profile refresh discovers new episodes independently; unknown episodes cannot be marked until discovered.
- While an episode is in Continue Watching, its series stays tracked and waits for that episode to finish or be dismissed before returning to Watch Next.
- To reload only one season, select it and choose **Refresh season** beside the watched and download controls. Cached episodes remain available if the portal fails.
- To set progress starting at a specific episode, hold OK or right-click its title in series details and choose **Watch from this episode**. Every previous episode and season becomes watched, and the selected episode and all subsequent episodes and seasons become unwatched without launching playback. Cached episodes update immediately. The server fetches missing seasons in the background. If the portal fails, the selection still applies when those episodes load later. The series' resume positions are cleared and Watch Next tracking is enabled (even for a previously hidden show). Reversing display order does not change which episodes are earlier.
- For partially watched episodes, **Play from beginning** resets only the selected episode. A short press still plays normally.

## Google YouTube OAuth

The server uses the Google OAuth device authorization flow with a TVs and Limited Input devices client, not an Android SHA-fingerprint OAuth client. Keep the OAuth secret and encryption key on the server only.

1. Open [Google Auth Platform — Audience](https://console.cloud.google.com/auth/audience) and select the existing Media Hub Cloud project (not Google Play Console).
2. Check that YouTube Data API v3 is enabled and the OAuth client type is TVs and Limited Input devices. In Data Access, confirm the actual scope is https://www.googleapis.com/auth/youtube.readonly.
3. Review Branding, support email and developer contacts. For a public app, supply valid homepage, privacy policy and verified domain as required.
4. Under Audience, for an External app with status Testing, click **Publish app** and confirm. Check the status becomes In production.
5. Review Verification Center. Publishing is not verification. For personal/limited-audience use, Google documents exceptions; unverified warnings and user caps can still apply. For public distribution of sensitive scopes, follow the verification requirements before onboarding users.
6. Keep the production server's existing client ID, client secret and token encryption key if retaining the same project. Google recommends a separate test project for ongoing development. If switching projects/clients, reconnect each profile; old credentials may not be valid for the new client.
7. After publishing, reconnect Google in Settings → YouTube for each relevant profile as necessary, then verify subscriptions/Watch Next and access after server restart and beyond seven days. Existing test authorizations may need renewed consent; production does not guarantee refresh tokens never expire.

Official references: [Audience and publishing status](https://support.google.com/cloud/answer/15549945), [verification exceptions](https://support.google.com/cloud/answer/13464323/), [sensitive scope verification](https://developers.google.com/identity/protocols/oauth2/production-readiness/sensitive-scope-verification), [TV device authorization](https://developers.google.com/identity/protocols/oauth2/limited-input-device).

The operator must perform the Google Console change and real account verification; repository code does not change the Cloud project's publishing status.

## Authenticated MCP

For local assistants (Hermes, OpenJarvis, OpenClaw), Open WebUI with Ollama, and custom scripts. No OAuth server or browser sign-in is required.

**Status:** Configuration examples follow the clients' upstream documentation. A real Codex CLI client has passed bearer-authenticated Streamable HTTP initialization, discovery, cached search, observed playback, pause and resume against the public HTTPS/Nginx endpoint `https://iptv.aalay.top/mcp`. The official Python MCP SDK also passes the isolated integration checks. The current Media Hub adapter uses stateless Streamable HTTP with MCP revision `2025-11-25`.

### 1. Set up Media Hub once

Deploy behind trusted HTTPS as described in [server deployment](#server-deployment). Replace the example public hostname `iptv.aalay.top` with your own trusted HTTPS authority (including port if non-default). Do not expose the cleartext backend or disable certificate verification.

In the server's `.env` (native or Compose):

```dotenv
MEDIA_HUB_REMOTE_ENABLED=true
MEDIA_HUB_MCP_ENABLED=false
MEDIA_HUB_REMOTE_HOST=iptv.aalay.top
```

Restart the server. On the Android TV, open **Settings → Remote control**, name the TV and enable the listener. Allow background launch if you want play commands to open the app from another app. Boot startup is optional.

### 2. Create one agent token per assistant

Run administration against the same private configuration and persistent database as the server. Choose **one** of these shell functions.

Native Cargo (from the repo root):

```sh
remote_admin() {
  cargo run --locked -p media-hub-server -- --remote-admin "$HOME/.config/media-hub/server.json"
}
```

Docker Compose (from the deployment directory):

```sh
remote_admin() {
  docker compose exec -T media-hub media-hub-server --remote-admin /var/lib/media-hub/server.json
}
```

For rootless Podman, substitute `podman compose` for `docker compose`.

Create a credential in a private directory outside the repository:

```sh
umask 077
mkdir -p "$HOME/.config/media-hub/agents"
printf '%s\n' '{"action":"create_agent","label":"Hermes"}' |
  remote_admin > "$HOME/.config/media-hub/agents/hermes.json"

printf '%s\n' '{"action":"list"}' | remote_admin
```

The private file contains an `agent_id` and a secret `token`. The list shows device IDs and profile IDs, not tokens. Grant the new agent access to a TV and profile (replace all example values):

```sh
printf '%s\n' '{"action":"grant","agent":"AGENT_ID","device":"DEVICE_ID","profile":1,"play":true,"control":true}' |
  remote_admin
```

Use the device's `last_profile` (or its base profile if appropriate), not necessarily profile 1. Repeat the grant for each permitted device/profile. Repeat credential creation with a different label and private filename for each assistant.

Set `MEDIA_HUB_MCP_ENABLED=true` and restart the server with the updated environment (recreate the Compose service if needed, e.g. `docker compose up -d`). The endpoint is `https://iptv.aalay.top/mcp`.

### 3. Connect your assistant

Every example below uses the **agent** token, not a TV credential or ordinary Media Hub login token. Do not give the token to the language model in a prompt. Configure it in the assistant's transport or secret store.

#### Hermes Agent

```sh
hermes mcp add mediahub --url https://iptv.aalay.top/mcp
```

When prompted, choose bearer authentication, enter the Hermes agent token privately, and enable the desired tools. The CLI stores the token in its private environment file. Reload MCP or start a new chat.

For manual setup, add the token as `MEDIA_HUB_AGENT_TOKEN` in `~/.hermes/.env` and merge this entry into `~/.hermes/config.yaml`:

```yaml
mcp_servers:
  mediahub:
    url: https://iptv.aalay.top/mcp
    headers:
      Authorization: "Bearer ${MEDIA_HUB_AGENT_TOKEN}"
```

[Hermes MCP documentation](https://hermesagent.com/docs/user-guide/features/mcp).

#### OpenJarvis

Merge into your `config.toml`:

```toml
[tools.mcp]
enabled = true
servers = "mcp-servers.json"
```

Create `mcp-servers.json` next to that file (permissions 600):

```json
[
  {
    "name": "mediahub",
    "url": "https://iptv.aalay.top/mcp",
    "token": "REPLACE_WITH_OPENJARVIS_AGENT_TOKEN"
  }
]
```

Preserve any existing server entries. Restart OpenJarvis and use a tool-capable agent rather than its simple agent.

[OpenJarvis MCP documentation](https://open-jarvis.github.io/OpenJarvis/user-guide/mcp-external-servers/).

#### OpenClaw

Set `MEDIA_HUB_AGENT_TOKEN` in the private environment of the running OpenClaw process. Merge this into its configuration (normally `~/.openclaw/openclaw.json`):

```json
{
  "mcp": {
    "servers": {
      "mediahub": {
        "url": "https://iptv.aalay.top/mcp",
        "transport": "streamable-http",
        "headers": {
          "Authorization": "Bearer ${MEDIA_HUB_AGENT_TOKEN}"
        }
      }
    }
  }
}
```

Do not set OAuth authentication. Probe from the configured environment:

```sh
openclaw mcp doctor mediahub --probe
```

Ensure the tools are permitted by the agent's tool policy.

[OpenClaw MCP transport documentation](https://docs.openclaw.ai/cli/mcp/transports).

#### Open WebUI + Ollama

Ollama supplies the model; Open WebUI makes the MCP requests.

1. As an Open WebUI administrator, open **Settings → Integrations → Tools** and add an MCP connector. Older versions may call this External Tools or Tool Servers.
2. Select Streamable HTTP. Enter URL `https://iptv.aalay.top/mcp`, connection ID `mediahub`, Auth **Bearer**, and the agent token in the Key field (without the Bearer prefix).
3. Verify the connection, save it, and enable the tools in a chat with a tool-calling model.

The URL and TLS certificate must work from the Open WebUI backend/container. The configured bearer credential is shared by users allowed to use this connector, so restrict connector access to trusted users.

[Open WebUI MCP documentation](https://docs.openwebui.com/features/tools/mcp/).

#### Custom scripts or other MCP clients

Use Streamable HTTP, not stdio or legacy SSE. Configure:

- URL: `https://iptv.aalay.top/mcp`
- Header: `Authorization: Bearer <agent-token>`
- MCP version: `2025-11-25` (client must support negotiation to this version).

A minimal smoke test from Bash uses curl and reads the token privately. The token is passed through stdin, not curl's process arguments or shell history.

```bash
read -rsp 'Agent token: ' MEDIA_HUB_AGENT_TOKEN; printf '\n'
mcp() {
  printf 'Authorization: Bearer %s\n' "$MEDIA_HUB_AGENT_TOKEN" |
    curl --silent --show-error --fail-with-body \
      -H @- \
      -A 'MediaHub-Test/1.0' \
      -H 'Content-Type: application/json' \
      -H 'Accept: application/json, text/event-stream' \
      -H 'MCP-Protocol-Version: 2025-11-25' \
      --data-binary "$1" https://iptv.aalay.top/mcp
  printf '\n'
}
mcp '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"curl","version":"1"}}}'
mcp '{"jsonrpc":"2.0","method":"notifications/initialized"}'
mcp '{"jsonrpc":"2.0","id":2,"method":"tools/list"}'
mcp '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_clients","arguments":{}}}'
unset MEDIA_HUB_AGENT_TOKEN
```

Expect seven tools and only the TVs authorized for the token. A successful initialized notification has no JSON response body.

### 4. Use it

Try these prompts in your assistant:

- "List my Media Hub TVs."
- "Play Interstellar on Living Room TV."
- "Play the next episode of Breaking Bad on Bedroom TV."
- "Pause Living Room TV." / "Resume it." / "Mute it."
- "What is playing on Living Room TV?"

The assistant discovers TVs with `list_clients`, searches the current cache with `search_media`, uses `play_media` or `play_next_episode`, and controls existing playback with `control_playback`. It reads actual state using `get_playback_status` and polls `get_command_status` after commands. An accepted request does not mean playback succeeded. Ask the user to clarify ambiguous results. Use the current scope and playback generation; never replay an unknown command automatically.

### 5. Troubleshooting and token management

| Symptom | Check |
| --- | --- |
| 404 | MCP enabled and correct /mcp URL |
| 401 | Correct, current agent token |
| 403 | Matching Host, no Origin header, device/profile grant |
| 400 / 406 | Streamable HTTP, supported revision and required headers |
| Empty TV list | TV enrolled, agent granted current profile |
| Offline TV | Listener enabled, connection and TLS healthy |
| No search results | Populate the normal catalog cache first |
| Tools found but not used | Model supports tool calling and assistant allows tools |

Media Hub rejects browser-originated MCP requests. Use a server-side connector or a local agent, not direct browser JavaScript. If discovery fails despite valid bearer auth, check protocol negotiation; the custom adapter is not yet qualified against every MCP SDK or client version. For curl checks through the verified Nginx deployment, use `MediaHub-Test/1.0` as the user agent and send `MCP-Protocol-Version: 2025-11-25`; Maestro Ban Shield blocks curl's default user agent. TLS, unauthenticated 401 rejection and authenticated discovery passed, and a real Codex assistant playback/control workflow passed; other client implementations still need independent verification. See [historical remote-control evidence](https://github.com/vm75/media-hub/blob/bf8db24beba8207ef8f9b3d10d35f1c231100078/docs/verification/REMOTE-CONTROL.md).

Rotate or revoke a credential through the same `remote_admin` function:

```sh
umask 077
printf '%s\n' '{"action":"rotate_agent","agent":"AGENT_ID"}' |
  remote_admin > "$HOME/.config/media-hub/agents/hermes-new.json"
printf '%s\n' '{"action":"revoke_agent","agent":"AGENT_ID"}' |
  remote_admin
```

Rotation invalidates the previous token; update the assistant and reconnect. Revocation is an alternative to rotation when removing access entirely (do not run both unless intended). Keep all credential files owner-only and delete temporary copies after secure import. Use `remove_grant` to withdraw a particular device/profile permission.

See [historical remote-control evidence](https://github.com/vm75/media-hub/blob/bf8db24beba8207ef8f9b3d10d35f1c231100078/docs/verification/REMOTE-CONTROL.md) for the full qualification procedure.


### 6. HTTPS reverse proxy troubleshooting

The TV and MCP share the same TLS endpoint, but only the TV socket at `/api/v1/remote/ws` uses a WebSocket upgrade. MCP at `/mcp` is normal HTTP POST (JSON response in the current stateless adapter), not WebSocket. Do not rewrite it to a different path or force an Upgrade header. Forward the original public Host authority exactly once (including any non-default port), Authorization, Content-Type, Accept and MCP-Protocol-Version; do not synthesize Origin or strip a client-supplied Origin to bypass the server's rejection. The backend must not be directly exposed to the internet. Never log Authorization, request bodies or response bodies.

Illustrative NGINX locations inside an **existing TLS virtual host** (not a complete deployment; keep certificate and other security settings). The upstream address assumes NGINX runs in the same network namespace as the native backend; use the correct private upstream for a containerized proxy.

```nginx
location = /mcp {
    proxy_pass http://127.0.0.1:8080;
    proxy_http_version 1.1;
    proxy_set_header Host $http_host;
    proxy_set_header Authorization $http_authorization;
    proxy_set_header Connection "";
    proxy_buffering off;
    proxy_read_timeout 60s;
}
location = /api/v1/remote/ws {
    proxy_pass http://127.0.0.1:8080;
    proxy_http_version 1.1;
    proxy_set_header Host $http_host;
    proxy_set_header Authorization $http_authorization;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_read_timeout 120s;
}
```

The normal API proxy must also preserve Host and Authorization for enrollment, rename, rotate and DELETE revocation on `/api/v1/remote/devices`. Keep the existing streaming and Range configuration. See [NGINX proxy headers](https://nginx.org/en/docs/http/ngx_http_proxy_module.html#proxy_set_header) and [WebSocket proxying](https://nginx.org/en/docs/http/websocket.html). The public client can negotiate HTTP/2 while the private upstream uses HTTP/1.1.

If direct backend calls work but public requests reset (including both HTTP/2 and HTTP/1.1), isolate proxy routing and upstream connection errors before modifying MCP. Run these probes **without a token**, on the backend machine for the loopback check and from the affected client for HTTPS. Substitute your configured host.

```bash
HOST=iptv.aalay.top
BODY='{"jsonrpc":"2.0","id":1,"method":"tools/list"}'
probe() {
  curl --silent --show-error --max-time 15 -o /dev/null \
    -w 'HTTP %{http_code}\n' \
    -A 'MediaHub-Test/1.0' \
    -H 'Content-Type: application/json' \
    -H 'Accept: application/json, text/event-stream' \
    -H 'MCP-Protocol-Version: 2025-11-25' \
    --data-binary "$BODY" "$@"
}
probe -H "Host: $HOST" http://127.0.0.1:8080/mcp
probe --http1.1 "https://$HOST/mcp"
probe --http2 "https://$HOST/mcp"
```

With MCP enabled and the correct host, all three should return HTTP 401 without authentication. A 403 suggests the Host/Origin policy; a 404 suggests routing or feature configuration; HTTP 000/reset or HTTP/2 PROTOCOL_ERROR indicates no usable HTTP response and requires inspecting the TLS terminator, proxy/WAF logs, upstream reachability and path/method routing. Compare with a working health endpoint. If using NGINX, validate with `nginx -t` before reloading; check the error log for the matching request time. Do not disable TLS verification or authentication to diagnose. Once unauthenticated probes agree, repeat the authenticated initialization and tool discovery in section 3. HTTPS, unauthenticated 401 rejection and authenticated discovery have passed through the current Nginx deployment. The previous curl resets were due to Maestro Ban Shield blocking curl's default user agent; use `MediaHub-Test/1.0` and the MCP protocol header for curl checks. A real Codex assistant workflow through the proxy passed; other agents remain independently unqualified. See [historical remote-control evidence](https://github.com/vm75/media-hub/blob/bf8db24beba8207ef8f9b3d10d35f1c231100078/docs/verification/REMOTE-CONTROL.md).


## Episode refresh recovery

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
   episodes, identities, watch history, favourites or transfers. Old episode
   scopes have no freshness timestamp and will be treated as stale on first
   visit. Do not delete the DB or update `series_coverage.complete` globally.
4. Open an affected show, choose its latest season, and use Refresh episodes
   if necessary. The UI first uses cached records and requests a scoped
   refresh; accepted episode pages become visible while the remaining pages
   load. A separate Refresh all seasons action is available when full
   coverage is required for bulk operations.

### Inspect progress without editing the database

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

### Android TV remote media keys

While playing in Media Hub, Play, Pause and Play/Pause control the current stream.
Rewind/Fast-forward (including media skip keys) seek by ten seconds when the stream is
seekable. Previous/Next navigate cached series episodes in chronological order, across
seasons, or change channels in Live TV. The player also provides on-screen
Previous/Next buttons for episodes and live channels. Each physical press performs one action.

Color keys use the focused item's available actions: red records or downloads, yellow
toggles favourites, green toggles watched status, and blue opens information or reveals
the current playback overlay. Colored dots on supported controls and focused-card hints
identify shortcuts. Unavailable actions, disabled controls and unrelated dialogs do not
fall through to other items. Record and Info keys are aliases for red and blue.
Press Blue on a movie or show card or anywhere in its details to open title
information. Hold OK on an episode for its episode actions. In YouTube, Green
toggles the focused video's watched status or a focused subscription's latest
upload. Yellow toggles the relevant subscription or playlist favourite. Blue and
Red have no YouTube actions.
In fullscreen Live TV, D-pad Up/Down changes channels. With playback settings open, the arrows navigate the controls. In movie and episode playback, the arrows navigate controls and Left/Right adjusts the focused seek bar. Back retains its usual behavior.

YouTube video playback is handed off to the external YouTube app; its media-key and
previous/next behavior is controlled by that app, not Media Hub. In Media Hub's YouTube
browse screen, blue opens video details and green can mark the video watched/unwatched
from its action dialog. Remote key delivery varies by device and physical remote.
