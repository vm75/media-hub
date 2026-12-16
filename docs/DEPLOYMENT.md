# Server deployment

Run the server natively or with Docker Compose v2 / Podman with a Compose provider (`podman compose version`). No container runtime is needed for native development or regression. Use Linux rootless Docker or rootless Podman where available. Both use the same OCI Containerfile and Compose file.

## Shared environment

From the repository root:

```sh
umask 077
cp .env.example .env
chmod 600 .env
# Edit .env locally; uncomment all three YouTube values only if configured.
```

Never commit or paste credentials into logs. Use literal dotenv assignments (single-quote secrets, no shell substitutions). The server loads the nearest .env from its current directory or ancestors before starting Tokio; run from the repository root for predictable results. Missing .env is allowed natively. Explicit process variables override .env defaults. Compose reads .env for interpolation and explicitly imports it as the service environment; service environment overrides env_file (the container's media path is /media). For a one-off Compose run, -e KEY=value overrides the service environment. No manual sourcing needed. Move existing exports from dist/env.sh into .env without the export prefix. Preserve the YouTube client ID, secret and token encryption key. Do not set empty values for disabled optional services; comment them out. Compose requires the file; .env.example is intentionally credential-free.

## Native

```sh
npm --prefix apps/web-ui ci
npm --prefix apps/web-ui run build:browser
cargo run --locked -p media-hub-server -- ~/.config/media-hub/server.json
# or make run-server (MEDIA_HUB_CONFIG can override its config path)
```

The native JSON can use 127.0.0.1:8080 and web_ui pointing at the absolute dist-browser path. MEDIA_HUB_DOWNLOAD_DIR is an absolute host path when enabled; FFmpeg and FFprobe must be installed. See [server configuration](verification/SERVER.md#configuration-and-operation).

## Containers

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

The image contains the compiled Rust server, production browser bundle, CA certificates, curl, FFmpeg and FFprobe; no GTK, build tools or credentials. It runs as UID/GID 10001, with no added privileges. HTTP is published on loopback port 8080 by default. The server config must bind 0.0.0.0:8080 inside the container. For TV and remote browsers, use your existing trusted HTTPS reverse proxy. Forward Host, WebSocket Upgrade, Range and streaming responses; redact playback-ticket paths from access logs. Do not expose plain HTTP authentication to the network. See [browser deployment](verification/BROWSER.md#build-serve-and-test).

### Fresh install / migration

Prepare a private staging directory (mode 700, outside the checkout) containing server.json and authorized portal JSON files, following the [existing configuration format](verification/SERVER.md#configuration-and-operation). Keep account/client IDs and tokens identical when migrating. In the staging copy only, set:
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

### Rootless Podman with existing host directories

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

### Limit container logs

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

### Backup and upgrade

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

See [deployment verification](verification/DEPLOYMENT.md) and [Android release and Google OAuth](ANDROID-RELEASE.md).

## Published images

GitHub Actions publishes the same Linux amd64 image to `ghcr.io/vm75/media-hub` and `docker.io/vm75/media-hub` only on pushed stable version tags (vMAJOR.MINOR.PATCH) matching VERSION on main. Each release publishes the plain version, v-prefixed version, latest and full commit SHA tags. Ordinary main pushes never publish. Choose the registry or pin a release using MEDIA_HUB_IMAGE in .env. GHCR is the default. See [registry setup](CI.md#container-image-publication). Private registries require a separate read-only login on the deployment host. No registry credentials belong in the server .env.
