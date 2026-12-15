#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
: "${MEDIA_HUB_ANDROID_KEYSTORE:?Set MEDIA_HUB_ANDROID_KEYSTORE to your private keystore path}"
: "${MEDIA_HUB_ANDROID_KEY_ALIAS:?Set MEDIA_HUB_ANDROID_KEY_ALIAS}"
sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
: "${sdk:?Set ANDROID_HOME to your Android SDK}"
tools="$sdk/build-tools/36.0.0"
out=apps/android-tv/app/build/outputs/apk/release
metadata="$out/output-metadata.json"
test -f "$metadata"
test -f "$MEDIA_HUB_ANDROID_KEYSTORE"
mapfile -t unsigned_files < <(uv run --no-project python -c '
import json, pathlib, sys
data = json.loads(pathlib.Path(sys.argv[1]).read_text())
for element in data.get("elements", []):
    name = element.get("outputFile", "")
    if name:
        print(name)
' "$metadata")
test "${#unsigned_files[@]}" -gt 0
for unsigned_name in "${unsigned_files[@]}"; do
  test -f "$out/$unsigned_name"
  signed_name="${unsigned_name%-unsigned.apk}.apk"
  test "$signed_name" != "$unsigned_name"
done
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
args=(--ks "$MEDIA_HUB_ANDROID_KEYSTORE" --ks-key-alias "$MEDIA_HUB_ANDROID_KEY_ALIAS")
if [[ -n "${MEDIA_HUB_ANDROID_STORE_PASSWORD:-}" ]]; then
  args+=(--ks-pass env:MEDIA_HUB_ANDROID_STORE_PASSWORD)
fi
if [[ -n "${MEDIA_HUB_ANDROID_KEY_PASSWORD:-}" ]]; then
  args+=(--key-pass env:MEDIA_HUB_ANDROID_KEY_PASSWORD)
fi
rm -f "$out"/app*-release.apk "$out"/app*-release.apk.sha256
for unsigned_name in "${unsigned_files[@]}"; do
  unsigned="$out/$unsigned_name"
  signed_name="${unsigned_name%-unsigned.apk}.apk"
  "$tools/zipalign" -P 16 -f 4 "$unsigned" "$tmp/$signed_name.aligned"
  "$tools/apksigner" sign "${args[@]}" --out "$tmp/$signed_name" "$tmp/$signed_name.aligned"
  "$tools/apksigner" verify --verbose --print-certs "$tmp/$signed_name"
  "$tools/zipalign" -c -P 16 4 "$tmp/$signed_name"
  mv "$tmp/$signed_name" "$out/$signed_name"
  (cd "$out" && sha256sum "$signed_name" > "$signed_name.sha256")
  printf 'Signed APK: %s\n' "$out/$signed_name"
done
