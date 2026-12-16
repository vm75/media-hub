# Media Hub

[![Docker Pulls](https://img.shields.io/docker/pulls/vm75/media-hub)](https://hub.docker.com/r/vm75/media-hub)
[![Docker Image Version](https://img.shields.io/docker/v/vm75/media-hub?sort=semver&label=version)](https://hub.docker.com/r/vm75/media-hub/tags)
[![GitHub Release](https://img.shields.io/github/v/release/vm75/media-hub)](https://github.com/vm75/media-hub/releases)
[![Platform](https://img.shields.io/badge/platform-linux%2Famd64-blue)](https://hub.docker.com/r/vm75/media-hub/tags)
[![Rust](https://img.shields.io/badge/server-Rust-orange?logo=rust)](https://github.com/vm75/media-hub)
[![Podman](https://img.shields.io/badge/rootless-Podman-892CA0?logo=podman)](https://podman.io/)

**A self-hosted media server and player for Android TV and web browsers.**

Media Hub combines a Rust backend with a shared, remote-friendly interface. Run one server and access your media from your TV or browser, with centralized playback history and preferences.

[Source code](https://github.com/vm75/media-hub) · [Android TV APK](https://github.com/vm75/media-hub/releases) · [Documentation](https://github.com/vm75/media-hub/blob/main/docs/DEPLOYMENT.md) · [Report an issue](https://github.com/vm75/media-hub/issues)

## Features

- Stalker IPTV: live TV, movies, series, electronic program guide and provider-supported catch-up.
- Live recordings and movie/episode downloads stored on the server.
- Continue Watching, Watch Next, favorites, search and viewing history.
- Multiple profiles, parental controls and password or token authentication.
- Optional YouTube subscriptions with external YouTube/SmartTube playback, where supported.
- Android TV remote navigation and a responsive browser interface.
- Docker Compose and rootless Podman deployment, with persistent storage and a non-root container user.

Media Hub does not provide IPTV subscriptions, channels or media content. Use your own authorized sources. Browser playback depends on browser codec support; the server does not transcode playback streams.

## Image tags

| Tag | Description |
| --- | --- |
| `latest` | Most recently published stable release |
| `0.1.0`, `v0.1.0` | Example version-pinned release tags |
| Full Git commit SHA | Image from a specific published release commit |

Published images target **Linux x86-64 (`linux/amd64`)**. The same image is also published at `ghcr.io/vm75/media-hub`. Pin a published version for predictable upgrades.

## Installation using Compose

### 1. Choose a container runtime

Use Docker with Compose v2, or Podman installed for your normal Linux user with a Compose provider (such as `podman-compose`).

```sh
# Docker
docker compose version

# OR rootless Podman (no sudo)
podman compose version
podman info --format '{{.Host.Security.Rootless}}'
```

The Podman check should return `true`. All remaining examples work with either runtime. For Podman, replace `docker compose` with `podman compose` in every command, including imports and backups.

### 2. Create the Compose configuration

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

Use literal dotenv values, not shell expressions. Keep `.env` private. For YouTube configuration, see the [Google OAuth guide](https://github.com/vm75/media-hub/blob/main/docs/ANDROID-RELEASE.md). Generate the encryption key once with `openssl rand -hex 32` and preserve it across upgrades.

### 3. Prepare the initial server configuration

The server requires administrator-provisioned client credentials and portal settings on first startup. Create a private staging directory:

```sh
mkdir -m 700 staging
openssl rand -hex 32
```

Save `staging/server.json`, replacing `REPLACE_WITH_TOKEN` with the generated 64-character hexadecimal token. Keep this token private; it is needed to connect your clients.

```json
{
  "listen": "0.0.0.0:8080",
  "database": "library.sqlite",
  "web_ui": "/opt/media-hub/web",
  "accounts": [
    {"id": "home", "label": "Home", "settings": "portal.json"}
  ],
  "clients": [
    {"id": "tv", "token": "REPLACE_WITH_TOKEN", "account": "home", "profile": "Default"}
  ]
}
```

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

For additional settings, see the [server configuration guide](https://github.com/vm75/media-hub/blob/main/docs/verification/SERVER.md#configuration-and-operation).

### 4. Import configuration and start

Run the import **only for a new deployment**. It copies private files into the persistent state volume as the application user.

**Docker:**

```sh
tar -C staging -cf - . | docker compose run --rm -T --no-deps --entrypoint tar media-hub -x --no-same-owner -f - -C /var/lib/media-hub
docker compose up -d --no-build
docker compose ps
```

**Rootless Podman:**

```sh
tar -C staging -cf - . | podman compose run --rm -T --no-deps --entrypoint tar media-hub -x --no-same-owner -f - -C /var/lib/media-hub
podman compose up -d --no-build
podman compose ps
```

Verify the server:

```sh
curl --fail http://127.0.0.1:8080/api/v1/health
```

### 5. Connect your clients

- **Browser:** Open `http://localhost:8080` on the server host and connect with the provisioned token. You can set a password in Settings after connecting.
- **Android TV:** Install the signed APK from [GitHub Releases](https://github.com/vm75/media-hub/releases). Enter the server's HTTPS URL and your provisioned token or configured password.
- **Remote access:** The host port binds to loopback by default. For TV and remote browsers, use a trusted HTTPS reverse proxy on the server host. Forward WebSocket upgrades, the original Host header and Range requests; avoid buffering streaming responses. Redact playback ticket URLs from proxy logs. Do not expose plain HTTP authentication to the network.

## Configuration and storage

| Environment variable | Purpose | Default |
| --- | --- | --- |
| `MEDIA_HUB_IMAGE` | Image and tag in this Compose file | `docker.io/vm75/media-hub:latest` |
| `MEDIA_HUB_BIND_ADDRESS` | Host-side bind address | `127.0.0.1` |
| `MEDIA_HUB_BIND_PORT` | Host-side HTTP port | `8080` |
| `MEDIA_HUB_TRACE` | Detailed diagnostics | `0` |
| `MEDIA_HUB_DOWNLOAD_DIR` | Container download/recording directory | `/media` (set by Compose) |
| `MEDIA_HUB_YOUTUBE_CLIENT_ID` | Optional Google TV OAuth client ID | Unset |
| `MEDIA_HUB_YOUTUBE_CLIENT_SECRET` | Optional OAuth client secret | Unset |
| `MEDIA_HUB_YOUTUBE_TOKEN_KEY` | Optional persistent 64-hex encryption key | Unset |

| Named volume | Container path | Contents |
| --- | --- | --- |
| `state` | `/var/lib/media-hub` | Server JSON, portal settings, SQLite database, caches and encrypted OAuth credentials |
| `media` | `/media` | Recordings and downloads |

The container runs as UID/GID `10001:10001`. Named volumes are recommended for both Docker and rootless Podman because the runtime handles mapped ownership and SELinux labels. Custom bind mounts require appropriate mapped ownership and, on SELinux hosts, private `:Z` labeling. Do not run the application as root or mount a container runtime socket.

For Podman startup after host reboot, configure appropriate user-level systemd startup (for example, Quadlet or a user service) and lingering if needed; Compose restart policy alone is not a portable boot guarantee.

### Rootless Podman bind mounts and log size

For host-owned state/download directories rather than named volumes, add these service settings to your standalone Compose file, replacing the existing service `volumes` list and removing the now-unused top-level named volumes:

```yaml
    userns_mode: "keep-id:uid=10001,gid=10001"
    user: "10001:10001"
    volumes:
      - ./data:/var/lib/media-hub:Z
      - ./downloads:/media:Z
    logging:
      driver: k8s-file
      options:
        max-size: "10kb"
```

Create both directories as the host user (`mkdir -p data downloads`, with a private umask). For a new install copy the staged JSON into `data`; for a migration copy the existing state and media instead, while the server is stopped. Keep the files private and preserve the relative paths, credentials and encryption key. Skip the named-volume import in step 4. The keep-id mapping allows the non-root container user to read/write host-owned files; `:Z` sets private SELinux labels. Use a current Podman/Compose provider that supports these options. If using named volumes, add only the logging block.

For Docker use this logging block instead:

```yaml
    logging:
      driver: json-file
      options:
        max-size: "10k"
        max-file: "1"
```

Apply logging or bind-mount changes by recreating the service with `podman compose up -d --force-recreate` (or the Docker equivalent). Do not delete existing volumes. Log limits affect container output, not all host logs. See the [rootless Podman deployment and troubleshooting guide](https://github.com/vm75/media-hub/blob/main/docs/DEPLOYMENT.md#rootless-podman-with-existing-host-directories).

## Backup and upgrade

Run from the same Compose directory, preserving its project name. Stop the server before taking a consistent backup:

```sh
umask 077
docker compose stop
docker compose run --rm -T --no-deps --entrypoint tar media-hub -cf - -C /var/lib/media-hub . > state.tar
docker compose run --rm -T --no-deps --entrypoint tar media-hub -cf - -C /media . > media.tar
cp .env env.backup

# For a pinned release, edit MEDIA_HUB_IMAGE in .env first.
docker compose pull
docker compose up -d --no-build
curl --fail http://127.0.0.1:8080/api/v1/health
```

For Podman, use `podman compose` in the same commands. Keep both archives and the matching `.env` securely, preferably off-host. Restore to fresh volumes using the [deployment guide](https://github.com/vm75/media-hub/blob/main/docs/DEPLOYMENT.md#backup-and-upgrade).

**Never use `compose down -v` unless you intend to delete the stored data.**

## Migrating from a native server

Stop the native server and back up its complete configuration directory, database, managed portal files, encrypted credentials and existing media. Copy them to a private staging directory; preserve account/client identifiers, tokens and the YouTube encryption key. Adjust the staged server configuration to use the container listen address, browser bundle path and relative state file paths shown above. Import the staging directory using step 4, and import existing media into `/media` with the original directory structure preserved. See the [migration instructions](https://github.com/vm75/media-hub/blob/main/docs/DEPLOYMENT.md#fresh-install--migration).

## Troubleshooting

```sh
docker compose ps
docker compose logs --tail=100 media-hub
docker compose run --rm --no-deps --entrypoint ls media-hub -ld /var/lib/media-hub /media
```

Use the corresponding `podman compose` commands for Podman deployments. Keep tokens, portal credentials and playback URLs out of shared logs. Check that JSON files are owner-only, the state volume contains `server.json`, and the server listens on `0.0.0.0:8080` inside the container.

For help, see [known issues](https://github.com/vm75/media-hub/blob/main/docs/KNOWN-ISSUES.md) or open a [GitHub issue](https://github.com/vm75/media-hub/issues).
