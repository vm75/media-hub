# Release versioning and publication

The initial release and deployment phase is complete (owner reports Docker and Android releases deployed; [v0.2.3](https://github.com/vm75/media-hub/releases/tag/v0.2.3) is published). Continue incremental releases. Outstanding real-device, recovery, performance and security qualification is maintained in [known issues](KNOWN-ISSUES.md); publication does not certify every check.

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

Choose the intended release version, for example:

```sh
uv run --no-project python scripts/version.py --set 0.2.2
uv run --no-project python scripts/version.py --check
git diff
```

The helper synchronizes Rust, Python, web/mockup manifests and lockfiles and Android versionName, and increments Android versionCode. Commit the version bump through the normal PR process, wait for PR validation, and squash merge to main. Do not skip CI.

A merge that increases VERSION automatically runs **Tag and dispatch release**. It validates the version, creates the immutable version tag on the exact main push commit, and explicitly dispatches **Publish versioned release** on that tag using the built-in GitHub token. No manual tag, additional token or secret is needed. Merges without a version change do not release. A tag pointing elsewhere is rejected, and a retry reuses a matching tag without dispatching an already existing release run.

Manual stable tag pushes still trigger publication. For recovery, rerun the failed tagging workflow if no publisher run exists, or rerun the failed publisher jobs. If a tag already exists but has no publisher run, you can dispatch it explicitly:

```sh
gh workflow run publish-image.yml --ref v0.2.2
```

Substitute the intended existing tag. Dispatch on a branch cannot publish. It checks main ancestry and version consistency, tests the backend and Docker deployment, signs Android with the production key, and publishes:
- ghcr.io/vm75/media-hub and docker.io/vm75/media-hub: exact version, v-prefixed version, latest, and full commit SHA tags (Linux amd64).
- GitHub Releases: `media-hub-vMAJOR.MINOR.PATCH-armeabi-v7a.apk`, `media-hub-vMAJOR.MINOR.PATCH-arm64-v8a.apk`, and their `.sha256` files.

Release tags are immutable; never move or reuse them. Publish versions in increasing order; latest follows the most recently published stable tag. Pin the exact version on deployment hosts. On a failed run, fix missing credentials and rerun the failed jobs from Actions; do not retag a different commit. Registry pushes and GitHub Releases are separate services, so a failure may leave some artifacts already published. Check both registries and the GitHub release before announcing availability.

PR validation does not publish a release. Only a version-changing push to main or an explicit stable-tag release starts publication. The normal debug APK workflow publishes only CI artifacts, not production release assets. Google OAuth publishing status is separate: [instructions](ANDROID-RELEASE.md#2-move-youtube-oauth-from-testing-to-in-production).

The release image is built once, loaded into Docker, smoke-tested without rebuilding or pulling, and tagged/pushed to both registries. The default-branch Docker and Rust CI workflows warm caches used by later release tags. A cold cache or changed compilation inputs can still require a full build.
