# Release versioning and publication

The shared project version lives in root VERSION (initially 0.1.0, the existing version). Use stable Semantic Versioning MAJOR.MINOR.PATCH: patch for fixes, minor for compatible features, major for incompatible releases; during 0.x the API is not yet stable. Pre-release/build-metadata tags are deliberately not published by this stable-release workflow.

## One-time CI setup

In GitHub repository Settings → Secrets and variables → Actions:

| Type | Name | Value |
| --- | --- | --- |
| Variable | DOCKERHUB_USERNAME | vm75 |
| Secret | DOCKERHUB_TOKEN | Docker Hub read/write access token |
| Secret | ANDROID_KEYSTORE_BASE64 | Base64-encoded production signing keystore |
| Secret | ANDROID_KEY_ALIAS | Release key alias |
| Secret | ANDROID_KEYSTORE_PASSWORD | Keystore password |
| Secret | ANDROID_KEY_PASSWORD | Key password (same as store password for PKCS12 if required) |

Create or reuse the same release keystore described in [Android release](ANDROID-RELEASE.md). Back it up securely; a new key cannot update installations signed with a different key. Do not use a debug or CI fixture key. On Linux, if authenticated with gh:

```sh
base64 -w0 "$HOME/.config/media-hub/signing/media-hub.jks" | gh secret set ANDROID_KEYSTORE_BASE64
gh secret set ANDROID_KEY_ALIAS
gh secret set ANDROID_KEYSTORE_PASSWORD
gh secret set ANDROID_KEY_PASSWORD
```

The last three commands prompt for values. Do not put these secrets in .env, Git, or command-line arguments. GHCR uses the built-in token; see [CI registry setup](CI.md#container-image-publication).

## Cut a release

After accepting A5.5, choose the intended release version. For the first 0.1.0 release, if unused, no bump is necessary. For later releases, e.g. 0.2.0:

```sh
uv run --no-project python scripts/version.py --set 0.2.0
uv run --no-project python scripts/version.py --check
git diff
```

The helper synchronizes Rust, Python, web/mockup manifests and lockfiles and Android versionName, and increments Android versionCode. Commit the version bump through the normal PR and merge process. Do not skip CI. Tag the accepted, tested commit on main, not a feature branch:

```sh
git switch main
git pull --ff-only
uv run --no-project python scripts/version.py --check
version="$(cat VERSION)"
git tag -a "v$version" -m "Media Hub v$version"
git push origin "v$version"
```

A pushed stable version tag matching VERSION triggers the release workflow. If the tag is created by automation using GITHUB_TOKEN, explicitly dispatch the workflow on that existing tag (`gh workflow run publish-image.yml --ref v0.2.0`, substituting the intended tag). Dispatch on a branch cannot publish. It checks main ancestry and version consistency, tests the backend and Docker deployment, signs Android with the production key, and publishes:
- ghcr.io/vm75/media-hub and docker.io/vm75/media-hub: exact version, v-prefixed version, latest, and full commit SHA tags (Linux amd64).
- GitHub Releases: `media-hub-vMAJOR.MINOR.PATCH-armeabi-v7a.apk`, `media-hub-vMAJOR.MINOR.PATCH-arm64-v8a.apk`, and their `.sha256` files.

Release tags are immutable; never move or reuse them. Publish versions in increasing order; latest follows the most recently published stable tag. Pin the exact version on deployment hosts. On a failed run, fix missing credentials and rerun the failed jobs from Actions; do not retag a different commit. Registry pushes and GitHub Releases are separate services, so a failure may leave some artifacts already published. Check both registries and the GitHub release before announcing availability.

CI on PRs and main continues to verify changes; it does not publish a release. The normal debug APK workflow publishes only CI artifacts, not production release assets. Google OAuth publishing status is separate: [instructions](ANDROID-RELEASE.md#2-move-youtube-oauth-from-testing-to-in-production).

The release image is built once, loaded into Docker, smoke-tested without rebuilding or pulling, and tagged/pushed to both registries. The default-branch Docker and Rust CI workflows warm caches used by later release tags. A cold cache or changed compilation inputs can still require a full build.
