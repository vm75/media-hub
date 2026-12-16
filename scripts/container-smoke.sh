#!/usr/bin/env bash
# Synthetic fixture only. Never use the operator's real .env or volumes.
set -euo pipefail
cd "$(dirname "$0")/.."
engine="${1:-docker}"
case "$engine" in docker|podman) ;; *) exit 2 ;; esac
mode="${2:-}"
if [[ -n "$mode" && ( "$mode" != --prebuilt || "$engine" != docker ) ]] || [[ "$#" -gt 2 ]]; then
  echo "Usage: $0 [docker|podman] [--prebuilt (Docker only)]" >&2
  exit 2
fi
run_flags=()
up_flags=()
tmp="$(mktemp -d)"
project="mediahub-smoke-$$"
export MEDIA_HUB_IMAGE=localhost/media-hub:smoke
export MEDIA_HUB_ENV_FILE="$tmp/fixture.env"
export MEDIA_HUB_BIND_ADDRESS=127.0.0.1
export MEDIA_HUB_BIND_PORT="$(uv run --no-project python -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')"
printf 'MEDIA_HUB_TRACE=1\n' > "$MEDIA_HUB_ENV_FILE"
compose() { "$engine" compose --env-file "$MEDIA_HUB_ENV_FILE" -p "$project" "$@"; }
cleanup() { compose down -v --remove-orphans >/dev/null 2>&1 || true; rm -rf "$tmp"; }
trap cleanup EXIT
if [[ "$mode" == --prebuilt ]]; then
  image_id="$(docker image inspect --format '{{.Id}}' "$MEDIA_HUB_IMAGE")"
  run_flags=(--pull never)
  up_flags=(--no-build --pull never)
else
  compose build
  # Some Compose providers report success after a failed underlying build.
  # Do not try to pull a nonexistent localhost image in that case.
  "$engine" image inspect "$MEDIA_HUB_IMAGE" >/dev/null
fi
verify_image() {
  if [[ "$mode" == --prebuilt ]]; then
    test "$(docker inspect --format '{{.Image}}' "$(compose ps -q media-hub)")" = "$image_id"
    test "$(docker image inspect --format '{{.Id}}' "$MEDIA_HUB_IMAGE")" = "$image_id"
  fi
}
compose run "${run_flags[@]}" --rm -T --no-deps --entrypoint /bin/sh media-hub -c '
  set -eu
  test "$(id -u)" = 10001
  test "$MEDIA_HUB_TRACE" = 1
  test "$MEDIA_HUB_DOWNLOAD_DIR" = /media
  umask 077
  cat > /var/lib/media-hub/server.json <<EOF
{"listen":"0.0.0.0:8080","database":"library.sqlite","web_ui":"/opt/media-hub/web","accounts":[{"id":"home","label":"Home","settings":"portal.json"}],"clients":[{"id":"tv","token":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","account":"home","profile":"Default"}]}
EOF
  cat > /var/lib/media-hub/portal.json <<EOF
{"endpoint":"http://127.0.0.1:1","mac":"02:00:00:00:00:01","serial":"FIXTURESERIAL","device_id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","device_id2":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","signature":"fixture-signature","prehash":"cccccccccccccccccccccccccccccccccccccccc","hw_version_2":"dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd","adid":"fixture-adid","profile":"Default","mag520":false}
EOF
  printf smoke > /media/persistence-fixture
  ffmpeg -version >/dev/null
  ffprobe -version >/dev/null
'
ready() {
  for ((i=0;i<60;i++)); do
    if curl -fsS "http://127.0.0.1:$MEDIA_HUB_BIND_PORT/api/v1/health" | grep -q '"status":"ready"'; then return; fi
    sleep 2
  done
  echo "Server readiness failed" >&2
  return 1
}
compose up -d "${up_flags[@]}"
ready
verify_image
curl -fsS "http://127.0.0.1:$MEDIA_HUB_BIND_PORT/" | grep -qi '<html'
compose exec -T media-hub /bin/sh -c 'test -s /var/lib/media-hub/library.sqlite && test -f /media/persistence-fixture && test "$(id -u)" = 10001'
compose down
compose up -d "${up_flags[@]}"
ready
verify_image
compose exec -T media-hub /bin/sh -c 'test -s /var/lib/media-hub/library.sqlite && test "$(cat /media/persistence-fixture)" = smoke'
echo "$engine Compose deployment smoke passed"
