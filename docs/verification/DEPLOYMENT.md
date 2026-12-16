# verification

Status: implementation on a5.5-containerization; CI and owner acceptance pending. Do not interpret a successful build as production/device acceptance.

- [ ] Native cargo run works with missing .env, automatic .env loading, and explicit environment overrides.
- [ ] Existing native regression passes without Docker or Podman.
- [ ] Docker Compose build, health, browser UI, non-root UID, FFmpeg, stop/recreate and persistent state/media smoke test.
- [ ] Rootless Podman Compose repeats the same smoke test; verify volume permissions and SELinux on target host.
- [ ] Rootless Docker Compose on target host.
- [ ] Migrate a backup of the existing deployment: portal identity, profile/watch/favorite state, password sessions, YouTube tokens, cached artwork, saved recordings and downloads. Verify real saved-media paths and playback on both clients.
- [ ] Build/sign/verify release APK with owner key, install on Chromecast and check upgrade behavior.
- [ ] Google OAuth Audience status In production, reauthorize relevant profiles, verify access after restart and beyond the seven-day testing window.
- [ ] Check backup/restore and rollback, absence of credential material in build context/image/logs, and TLS reverse proxy behavior.

- [ ] Configure Docker Hub Actions credentials and verify the same published image at GHCR and Docker Hub after pushing a release tag.

- [ ] Version consistency CI passes; mismatched or non-main release tags are rejected; untagged commits do not publish.
- [ ] Configure Android signing secrets, verify tagged release APK/checksum, certificate and upgrade code.

Run the native dotenv test after building the server: `uv run --no-project python tests/a5_5_native_env.py`. Install uv for the Python test and container smoke helper. Run container tests with `bash scripts/container-smoke.sh docker` or `bash scripts/container-smoke.sh podman`.

See [deployment](../DEPLOYMENT.md) and [Android release](../ANDROID-RELEASE.md).
