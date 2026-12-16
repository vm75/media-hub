#!/usr/bin/env bash
# Run only in the trusted mirror workflow; normal CI never writes mirror tags.
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/container-ci-images.env
: "${GHCR_TOKEN:?Missing GHCR token}"
: "${GHCR_USERNAME:?Missing GHCR username}"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
authfile="$tmp/auth.json"
printf '%s' "$GHCR_TOKEN" | skopeo login --authfile "$authfile" --username "$GHCR_USERNAME" --password-stdin ghcr.io
if [[ -n "${DOCKERHUB_USERNAME:-}" && -n "${DOCKERHUB_TOKEN:-}" ]]; then
  printf '%s' "$DOCKERHUB_TOKEN" | skopeo login --authfile "$authfile" --username "$DOCKERHUB_USERNAME" --password-stdin docker.io
fi
mirror() {
  local src="$1" dst="$2"
  skopeo --override-os linux --override-arch amd64 copy --retry-times 3 \
    --authfile "$authfile" "docker://$src" "docker://$dst"
  skopeo inspect --authfile "$authfile" --format '{{.Digest}}' "docker://$dst"
}
mirror docker.io/library/node:22-bookworm-slim "$MEDIA_HUB_NODE_IMAGE"
mirror docker.io/library/rust:1-bookworm "$MEDIA_HUB_RUST_IMAGE"
mirror docker.io/library/debian:bookworm-slim "$MEDIA_HUB_DEBIAN_IMAGE"
mirror docker.io/moby/buildkit:buildx-stable-1 "$MEDIA_HUB_BUILDKIT_IMAGE"
