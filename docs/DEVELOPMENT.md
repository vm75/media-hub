# Development reference

The repository uses one Rust server and shared React UI for the production browser and Android TV clients. The Python/Textual client is a protocol and behavior reference implementation. Follow [AGENTS.md](../AGENTS.md) for engineering rules, [Architecture](ARCHITECTURE.md) for invariants and [User Guide](USER_GUIDE.md) for deployment/configuration.

## Prerequisites and local builds

Use Linux/WSL for server development. Install Rust stable/Cargo, Node.js 22.12+ and npm, uv, FFmpeg/FFprobe (libx264/libx265/libvpx for fixtures), OpenSSL, JDK 17 and Android SDK platform/build-tools 36 for Android. Set ANDROID_HOME. Use uv with the checked-in lockfile, not pip or manual virtual environments. Standalone helpers use inline script dependencies or `uv run --no-project python`.

From the repository root:

```sh
uv sync --locked
npm --prefix apps/web-ui ci
npm --prefix apps/web-ui run build:browser
cargo build --locked -p media-hub-server
make run-server MEDIA_HUB_CONFIG="$HOME/.config/media-hub/server.json"
```

For production local builds use `cargo build --release --locked -p media-hub-server`. The server serves the production UI at its own origin; set `web_ui` in private server JSON. Use a copied test DB and authorized portal. Native and container runs share dotenv settings; see [server deployment](USER_GUIDE.md#server-deployment).

### Browser and server development

After installing dependencies with `npm --prefix apps/web-ui ci`, run `make run-server-dev` and open the URL printed when the server is ready. Stop it with Ctrl+C. It uses the same `MEDIA_HUB_CONFIG` (default `~/.config/media-hub/server.json`), database and server environment as `make run-server`. Stop the regular server first or use an isolated config with a different port, database and download directory. Keep private configuration outside `apps/web-ui` and set `web_ui` for browser playback. No prebuilt UI is required.

Both `make run-server` and `make run-server-dev` load `.env` and bind to `listen` in `server.json`. Only Compose uses `MEDIA_HUB_BIND_ADDRESS` and `MEDIA_HUB_BIND_PORT`. In development, Vite owns the configured address and port and forwards API requests and event sockets to Rust on loopback. Restrict access to trusted developers because Vite serves source files without login, particularly when `listen` binds all interfaces.

CSS updates in place and React Fast Refresh preserves state where possible. Some edits reload the page. Run `npm --prefix apps/web-ui run build:browser` separately to type-check and build for production.

Changes to Rust, SQL and TOML files under `crates/` or the workspace Cargo manifest and lockfile trigger a rebuild. A failed build leaves the previous server running until a successful edit. A successful build restarts Rust, which can interrupt playback. Restart the command after changing server configuration.

Vite automatically accepts the HTTPS hostname configured in `MEDIA_HUB_REMOTE_HOST`. If your trusted HTTPS reverse proxy uses a different hostname or you have no remote host configured, set `MEDIA_HUB_DEV_ORIGIN=https://your-dev-host.example` to override the default. Forward all paths to Vite, preserve the Host header and support WebSocket upgrades for `/__vite_hmr` and `/api/v1/browser/events`.

## Android TV build and install

From the repository root, use JDK 17, Android SDK Platform 36, the SDK Platform Tools, Node.js 22.12+ and npm, and FFmpeg with `libx264` and `libx265`. Set `ANDROID_HOME` to the Android SDK directory. The checked-in wrapper can download Gradle and resolves the Android dependencies on the first build.

```sh
npm --prefix apps/web-ui ci
apps/android-tv/gradlew -p apps/android-tv :app:assembleDebug :app:testDebugUnitTest :app:lintDebug
```

Alternatively, use `make apk-dev` to build and `make apk-install DEVICE_ID=TV_IP:5555` to install. Use the serial shown by `adb devices -l`. `DEVICE_ID` takes precedence over `DEVICE_SERIAL`, which remains supported. If both are empty or unset, ADB uses its default device selection.

The installable debug APK is `apps/android-tv/app/build/outputs/apk/debug/app-debug.apk`, which includes `armeabi-v7a` and `arm64-v8a`. Split release builds (`make apk-release` and tagged releases via `-PmediaHubSplitAbis=true`) produce separate `armeabi-v7a` and `arm64-v8a` APKs and omit the bundled fixture media assets. The app targets Android TV and requires Android API 26 or later and a Chromium 105 or newer Android System WebView with AndroidX WebMessageListener support. Use the same debug signing key for in-place upgrades. A signature mismatch requires a matching build or a reinstall that erases locally saved connections.

### Android Studio emulator (local development)

In Device Manager, create and start an Android TV or Google TV virtual device with an Intel Atom x86_64 system image (API 26 or newer, with Chromium 105+ WebView). From the repository root:

```sh
make apk-emulator
make apk-emulator-install
```

The debug APK is written to `apps/android-tv/app/build/emulator-x86_64/outputs/apk/debug/app-debug.apk`. For an older 32-bit Intel Atom image use `make apk-emulator EMULATOR_ABI=x86` and `make apk-emulator-install EMULATOR_ABI=x86`. Check the emulator ABI with `adb -e shell getprop ro.product.cpu.abi`. The install target defaults to the running emulator; specify `DEVICE_SERIAL=emulator-5554` if more than one is running.

The emulator uses `10.0.2.2` to reach the development host's loopback address; configure the app with your reachable server endpoint and its existing TLS settings. These targets are local-only and do not alter the standard debug/release APKs or add a CI workflow.

### Physical Android TV

On Chromecast with Google TV, enable developer options and debugging. With Wireless debugging, use the pairing address while the pairing code is showing and then the separate connection address displayed on the main debugging screen. Some versions expose network debugging directly on port 5555 and require approval on the TV.

```sh
adb pair TV_IP:PAIRING_PORT
adb connect TV_IP:DEBUG_PORT
adb devices -l
adb -s TV_IP:DEBUG_PORT install -r apps/android-tv/app/build/outputs/apk/debug/app-debug.apk
adb -s TV_IP:DEBUG_PORT shell am start -n top.aalay.mediahub/.TvActivity
```

Omit `adb pair` when using the device's direct network debugging mode, and use the serial reported by `adb devices -l` for `-s`. The app appears as **Media Hub** in the TV launcher under application ID `top.aalay.mediahub`.

The square launcher icon uses the density-specific `tv_icon.png` artwork with padding set in [`tv_launcher_icon.xml`](../apps/android-tv/app/src/main/res/drawable/tv_launcher_icon.xml). When updating the artwork, check the square icon in Google TV's **Your apps** row and the separate 320 × 180 banner on launchers that use a wide tile.

## Reference client

The Python/Textual reference preserves protocol behavior. Run `make run-tui` or `uv run --locked media-hub-tui`; it reads Media Hub's `.env` (`MEDIA_HUB_DOWNLOAD_DIR`, `MEDIA_HUB_CONFIG`, `MEDIA_HUB_PORTAL_JSON`) and `$XDG_DATA_HOME/media-hub/portal.json` when no standalone TUI portal config is set, and exposes `o` (Download Opts) / `Probe Tracks` on item details to test `yt-dlp`, `ffmpeg`, and `direct` downloads with or without subtitles. Do not introduce a separate production desktop UI.


## Mockup development

The standalone React/Vite mockup is a visual and interaction baseline, not a production client. Simulated playback/accounts/downloads must not be mistaken for server support. Keep mockup and shared UI aligned.

```sh
npm --prefix mockup ci
npm --prefix mockup run build
npm --prefix mockup run dev
npm --prefix mockup exec playwright -- install chromium
npm --prefix mockup test
```

The visual suite captures 22 screens and five dialogs at 1440 × 810, compares frozen references using bundled LiberationSans, and enforces the existing 1% changed-pixel limit. It emits renders, comparisons and RGB metrics under test-results. Use PLAYWRIGHT_CHROMIUM_EXECUTABLE to select an installed Chromium; inspect and deliberately approve updated baselines before committing. Use `--update-snapshots` only for intended visual changes. The shared UI also has frozen management snapshots. Never weaken a threshold just to pass CI.


## Regression and testing

For Catch-up toolbar changes, run `cargo test --locked -p media-hub-library -p media-hub-server catchup` and add `--grep 'Catch-up'` to the shared UI, mockup and production Chromium Playwright commands. Build the server and browser bundle before the production run. Use `MEDIA_HUB_BROWSER_TEST_FORMAT=mp4` for the focused Chromium fixture.

```sh
npm --prefix apps/web-ui ci
npm --prefix apps/web-ui exec playwright -- install chromium firefox
make regression
make test-python
make test-p0
make test-remote
make test-performance
make test-performance-browser
```

`make regression` runs backend, FFmpeg integration, server build, native dotenv, remote transport/integration, shared UI, production Chromium/Firefox and Android APK/unit/lint checks. It does not require a container runtime. Run Python reference tests and mockup tests separately when affected. The script continues independent stages and reports skipped/failed stages as failures. Tests use synthetic providers/media and never production credentials.

Targeted commands:

```sh
cargo test --locked -p media-hub-server -p media-hub-library -p media-hub-core -p media-hub-providers
cargo test --locked --workspace
cargo test --locked -p media-hub-core captures_http_movie_hls_episode_and_live_recording -- --ignored
cargo build --locked -p media-hub-providers --example a2_protocol_probe
uv run --locked python tests/protocol_differential.py
cargo build --locked -p media-hub-server
uv run --no-project python tests/a2_server_integration.py
npm --prefix apps/web-ui test
npm --prefix apps/web-ui run build:browser
MEDIA_HUB_BROWSER_TEST_FORMAT=mp4 npm --prefix apps/web-ui run test:browser -- --browser=chromium
MEDIA_HUB_BROWSER_TEST_FORMAT=webm npm --prefix apps/web-ui run test:browser -- --browser=firefox
bash scripts/container-smoke.sh docker
bash scripts/container-smoke.sh podman
```

The differential fixture compares actual Rust and Python request traces against the same synthetic portal, including query-key order and decoded values, not proof of exact HTTP byte parity. Check Generic and MAG520 authentication, fallback, request order, headers/cookies, pagination, series hierarchy, playback/release, favourite reconciliation, cancellation, profile isolation and migrations. Use authorized provisioned accounts for opt-in live checks only; record no credentials or raw media links. For server live smoke, build/start a test server with a private config then run `uv run --no-project python tests/a2_server_smoke.py /path/to/server.json tv --media` against that config; choose authorized available media only.

### Physical and performance qualification

These are release/operational checks, not a list of known defects. The owner accepted the implemented performance improvements; synthetic and prior device checks do not establish all real-world results. Re-run relevant checks when affected by a change, and track specific reproducible failures in [Known issues](KNOWN-ISSUES.md).

- On actual TV, verify remote/focus, Home, both browsing directions, Back/scroll restore, modals, login startup, profile isolation, playback, tracks, subtitle/aspect/fullscreen, app background/return and restart. In browsers also verify keyboard, pointer, Back/Forward and codecs. Check saved downloads/recordings, catch-up, YouTube handoff, password/PIN reset and permission enforcement.
- Warm cached titles/guides and repeat navigation while a synthetic upstream stalls. Check local search and mutations, partial episode/catalog coverage, rapid input, concurrent refresh/playback, stale-cache recovery, playback priority and cancellation/lease cleanup. Use large title/episode fixtures and long labels, then qualify large real catalogs and episodes. Test provider concurrency only when authorized; verify single-stream enforcement and expired-credential handling. Measure Live TV tune-to-first-picture in Chrome, Firefox and Android TV, separating upstream and local latency.
- Targets (not measured guarantees): cached API p95 <100 ms, warm screen p95 <200 ms, directional response <50 ms; no unexpected focus loss or background-induced playback lock timeouts. Idle remote process PSS target ≤50 MiB. Separate provider/lock/SQLite/serialization and network/display timing. Count cache hits/misses; don't treat synthetic timings as real-TV measurements.
- For remote control, use disposable enrollment with one agent per assistant, explicit device/profile grants and locked-parental visibility. Test discover/search/play/control/status, stale scope, denied grants, duplicate commands, timeout, network restart, force-stop, permission and revocation. Verify observed playback, not ACK. Synthetic revocation passed; physical logout and local revocation cleanup remain unverified. The owner declined logout to preserve enrollment: revisit only with disposable enrollment or explicit owner approval. An 81-minute idle soak completed without monitor errors or process restarts; a 24-hour soak is optional follow-up, not a release prerequisite.
- Operational verification: offline recovery, expired credentials, server/client restart, migration, backup/restore, persistent storage, reverse-proxy streaming, production OAuth lifetime and signed APK in-place upgrade on target hardware. Verify relevant authorization, profile/parental isolation, relay boundaries and secret redaction for affected releases.
- Run existing mockup parity, navigation, dialog layout, password login, browser history and artwork-placeholder regressions when affected; verify new Android hardware media/color key delivery on a physical remote.

```sh
MEDIA_HUB_TRACE=1 MEDIA_HUB_CONFIG="$HOME/.config/media-hub/server.json" make run-server 2> /tmp/media-hub.trace
adb shell pidof top.aalay.mediahub:remote
adb shell dumpsys meminfo top.aalay.mediahub:remote
adb shell dumpsys procstats --hours 24
adb shell dumpsys power
```

Browser diagnostics: set `sessionStorage.setItem('media-hub-trace', '1')` and reload; remove the setting and reload when done. Keep traces private, redact credentials/IDs/media URLs, and distinguish animation-frame time from physical display latency. Check [Known issues](KNOWN-ISSUES.md) for specific unresolved defects.


## CI

Rust CI runs on demand on Ubuntu 24.04. Choose **backend** for shared Rust service tests or **workspace** for the full Rust workspace test suite (including `media-hub-server`). Each scope caches its build separately, and a new run cancels older runs of the same scope and ref.

```sh
gh workflow run rust.yml --ref main -f scope=backend
gh workflow run rust.yml --ref main -f scope=workspace
```

GitHub requires manually dispatched workflows to exist on the default branch (`main`). See the [engineering guide](../AGENTS.md) for local Rust and Python test commands and the [mockup development](#mockup-development) for Playwright.

Python reference tests use the project lockfile with uv. Standard-library-only helpers run with `uv run --no-project python`; the standalone remote-control WSS fixture uses inline dependencies and `make test-p0`. CI installs uv before invoking Python helpers. The fixture tests require OpenSSL and run in the server workflow and local regression suite.

### Android TV

Gradle checks Google's Maven Central mirror for JUnit, Hamcrest and JSON test dependencies before Maven Central to reduce rate limiting on cold runners.

The Android TV workflow runs for relevant pull requests to `main` (TV host, shared UI or mockup), and can also be dispatched manually. It runs Android JVM tests for GitHub release selection and APK integrity, assembles and lints the debug APK, publishes it and its SHA-256 in the `android-tv-debug` artifact, and runs shared UI and approved mockup Playwright checks. If parity fails, the `mockup-parity-failure` artifact contains the comparison images and metrics. Check the complete workflow conclusion before treating the APK as browser-tested. Chromecast playback, rendering, keyboard and remote acceptance are tracked in the [physical qualification](#physical-and-performance-qualification).

### Browser client

The browser workflow builds the Rust server and production web bundle and runs Playwright against the server with a synthetic portal and generated media. Android TV keeps its APK, bridge and mockup parity checks. See [regression and testing](#regression-and-testing) for the local commands.

### Deployment

The container smoke workflow exercises the same Compose file with Docker and rootless Podman. It uses synthetic private JSON and no real credentials. PRs run this suite only for container/deployment inputs and shared CI orchestration changes; ordinary Rust/UI changes and version-only updates do not select it. Manual dispatch runs it on demand. The tagged publisher always builds and smoke-tests the exact Docker image before publication. Android CI also exercises release APK signing with an ephemeral test key; never deploy that artifact. Native regression remains independent of container runtimes. See [server deployment](USER_GUIDE.md#server-deployment).

### CI base-image mirrors

CI and release builds use four Linux amd64 mirrors in `ghcr.io/vm75/media-hub-ci-base` (Node, Rust, Debian and BuildKit), defined in `scripts/container-ci-images.env`. Local builds continue to use the original upstream defaults. The trusted **Refresh CI base images** workflow copies the upstream images with Skopeo every Monday and on manual dispatch. It reuses the existing Docker Hub credentials if configured; CI readers use the repository's automatic GitHub token with packages: read. Only the refresh workflow and release publication need packages: write. No Docker Hub pulls are required for normal container builds; refreshing mirrors and pushing releases to Docker Hub still require that registry.

Before the first PR using the mirrors can pass, populate them once from the trusted PR branch using the existing publisher's mirror-only manual mode (does not create a release):

```sh
gh workflow run publish-image.yml --repo vm75/media-hub --ref refactor/close-a5-docs-disable-library -f refresh_base_images=true
```

After merge, use `gh workflow run mirror-base-images.yml --repo vm75/media-hub` for on-demand refreshes. If GHCR denies reads, open package `media-hub-ci-base` → Package settings → Manage Actions access and grant `vm75/media-hub` read access (or make the package public if desired). The mirror package is separate from the published product image. Do not grant write access to PR jobs or use pull_request_target. The mirror tags track the existing upstream version tags, not immutable digest pins; record the resulting digests from the mirror job logs. If refresh fails, the last successfully copied tags remain usable. A missing mirror fails the build explicitly, without anonymous fallback.

### Container image publication

Create the Docker Hub repository `vm75/media-hub` and a read/write access token (no delete permission needed). Under GitHub repository Settings → Secrets and variables → Actions add repository variable DOCKERHUB_USERNAME = vm75 and secret DOCKERHUB_TOKEN = the access token. GHCR uses the automatic GITHUB_TOKEN with packages: write permission; link the package to this repository if an existing package blocks the push. Choose package/repository visibility explicitly on each registry. Never add registry credentials to .env or the image. The publishing workflow runs on pushed version tags matching the committed VERSION file (vMAJOR.MINOR.PATCH), on commits already in main. Manual dispatch is also supported when an existing version tag is selected (for example, when a tag was created by GitHub Actions and its push event does not start another workflow). PRs and ordinary branch pushes do not publish. A VERSION-changing push to main automatically tags the exact commit and dispatches the tag publisher; dispatching the publisher on a branch cannot publish. It tests the backend, builds/signs the per-ABI Android release APKs, runs the Docker smoke test, publishes Linux amd64 images to both registries, then attaches the APKs and SHA-256 files to the GitHub Release. See [release procedure](#release-versioning-and-publication). Verify both registry tags and download/verify the APK before deployment.

Android verification and tagged release builds use Gradle's Actions cache and retry dependency HTTP 429 failures up to twice with increasing delays. No lint or compilation checks are bypassed.

### PR-only validation

Open a PR to `main` and wait for **Pull request CI / PR validation** before squash merging. There are no automatic branch-push CI runs. The PR workflow checks the synthetic merge against the base commit, selects suites with `scripts/ci-scope.py`, and requires every selected suite to pass. Documentation-only changes run the lightweight selector and gate, not the product tests. A change limited to an individual CI workflow selects its own suite and workflow lint; the manual Rust workflow selects lint only. Release workflow edits select backend, Android, container and version checks plus lint (no publishing). Shared routing or unknown workflow changes conservatively select all suites. Unknown non-documentation source paths select server, browser, Android and version checks; unknown workflow or shared routing changes still select all suites. Containerfile, Compose, ignore files, deployment smoke scripts and GHCR mirror configuration select container checks.

Manual dispatch of `ci.yml` runs all suites and workflow lint; the individual workflows also support manual dispatch. Rust remains separately available on demand. Manual tag-triggered releases remain supported; version-changing merges to main also trigger automatic tagging and release dispatch. Run the selector tests locally with `uv run --no-project python scripts/ci-scope.py --self-test`.

#### Configure GitHub

After the first PR with the new workflow has run, open repository Settings → Rules → Rulesets and create (or update) an active branch ruleset targeting `main`. Require a pull request before merging, allow squash merges, require status checks, and select the GitHub Actions check **PR validation** (shown under Pull request CI). Require branches to be up to date before merging. Block force pushes and deletions; use no bypass actors. For a solo maintainer, zero required approvals is acceptable. Remove old individual required checks from existing protection rules once the new gate is available, so deliberately skipped suites cannot block merging. Do not enable merge queue with this workflow (it does not handle merge_group). Under Settings → General → Pull Requests, enable squash merging and disable merge commits and rebase merging if enforcing the squash-only model.

Merge version bumps through the required PR gate; automatic tagging and release dispatch follow the [release procedure](#cut-a-release). Do not use skip-CI commit messages for normal PRs.

### Release build reuse

The release job builds and loads one linux/amd64 image, exercises that exact image with `scripts/container-smoke.sh docker --prebuilt`, and then tags and pushes it to both registries. The prebuilt smoke mode disallows pulls and rebuilds, and verifies the running image ID before and after the persistence cycle. Normal `docker` and `podman` smoke invocations still build locally. PR caches are isolated by GitHub. With automatic main-push CI removed, release builds may have colder caches; individual main-branch CI workflows can still be dispatched manually to warm default-branch caches when useful. Tag-only caches cannot be shared across distinct tags. BuildKit reuses unchanged layers; Rust source changes may invalidate the container Rust compilation layer. PR CI and ordinary main changes do not publish images; the version-triggered publisher does. The locally loaded single-platform image is pushed using Docker rather than a Buildx-generated manifest with attestations.


## Release versioning and publication

The initial release and deployment phase is complete (owner reports Docker and Android releases deployed; [v0.2.3](https://github.com/vm75/media-hub/releases/tag/v0.2.3) is published). Continue incremental releases. Outstanding real-device, recovery, performance and security qualification is described in [physical and performance qualification](#physical-and-performance-qualification); publication does not certify every check.

The shared project version lives in root VERSION (initially 0.1.0, the existing version). Use stable Semantic Versioning MAJOR.MINOR.PATCH: patch for fixes, minor for compatible features, major for incompatible releases; during 0.x the API is not yet stable. Pre-release/build-metadata tags are deliberately not published by this stable-release workflow.

### One-time CI setup

In GitHub repository Settings → Secrets and variables → Actions:

| Type | Name | Value |
| --- | --- | --- |
| Variable | DOCKERHUB_USERNAME | vm75 |
| Secret | DOCKERHUB_TOKEN | Docker Hub read/write access token |
| Secret | ANDROID_KEYSTORE_BASE64 | Base64-encoded production signing keystore |
| Secret | ANDROID_KEY_ALIAS | Release key alias |
| Secret | ANDROID_KEYSTORE_PASSWORD | Keystore password |
| Secret | ANDROID_KEY_PASSWORD | Key password (same as store password for PKCS12 if required) |

Create or reuse the same release keystore described in [Android signing](#android-release-signing). Back it up securely; a new key cannot update installations signed with a different key. Do not use a debug or CI fixture key. On Linux, if authenticated with gh:

```sh
base64 -w0 "$HOME/.config/media-hub/signing/media-hub.jks" | gh secret set ANDROID_KEYSTORE_BASE64
gh secret set ANDROID_KEY_ALIAS
gh secret set ANDROID_KEYSTORE_PASSWORD
gh secret set ANDROID_KEY_PASSWORD
```

The last three commands prompt for values. Do not put these secrets in .env, Git, or command-line arguments. GHCR uses the built-in token; see [CI registry setup](#container-image-publication).

### Cut a release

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

PR validation does not publish a release. Only a version-changing push to main or an explicit stable-tag release starts publication. The normal debug APK workflow publishes only CI artifacts, not production release assets. Google OAuth publishing status is separate: [instructions](USER_GUIDE.md#google-youtube-oauth).

The release image is built once, loaded into Docker, smoke-tested without rebuilding or pulling, and tagged/pushed to both registries. Manually dispatched default-branch Docker/Rust workflows can warm caches used by later release tags. A cold cache or changed compilation inputs can still require a full build.


## Android release signing

Install JDK 17, Node 22, FFmpeg, Android SDK platform 36 and build-tools 36.0.0 as in the [Android TV guide](#android-tv-build-and-install). Use the existing application ID top.aalay.mediahub. Use the [shared versioning procedure](#release-versioning-and-publication) to update versionName and increment versionCode together.

Create a signing key **once** (skip if you already have the release key):

```sh
umask 077
mkdir -p "$HOME/.config/media-hub/signing"
keytool -genkeypair -v -keystore "$HOME/.config/media-hub/signing/media-hub.jks" \
  -alias media-hub -keyalg RSA -keysize 3072 -validity 10000
```

Keep the key and passwords in secure offline backups; never commit them. Losing the key prevents in-place upgrades of sideloaded installations. Set paths, then build and sign:

```sh
export ANDROID_HOME="$HOME/Android/Sdk" # adjust to your SDK
export MEDIA_HUB_ANDROID_KEYSTORE="$HOME/.config/media-hub/signing/media-hub.jks"
export MEDIA_HUB_ANDROID_KEY_ALIAS=media-hub
make apk-release
```

GitHub Actions also builds signed per-ABI release APKs on version tags and attaches them and their checksums to GitHub Releases. Configure the signing secrets in [release setup](#release-versioning-and-publication) before pushing a release tag. The signing tool prompts for passwords (for unattended signing, inject MEDIA_HUB_ANDROID_STORE_PASSWORD and MEDIA_HUB_ANDROID_KEY_PASSWORD through a private secret manager; do not put them in Git or the shared server .env). The target compiles the shared UI and split release APKs, aligns, signs, verifies the certificate and writes:
- apps/android-tv/app/build/outputs/apk/release/app-armeabi-v7a-release.apk
- apps/android-tv/app/build/outputs/apk/release/app-armeabi-v7a-release.apk.sha256
- apps/android-tv/app/build/outputs/apk/release/app-arm64-v8a-release.apk
- apps/android-tv/app/build/outputs/apk/release/app-arm64-v8a-release.apk.sha256

Verify the checksums from the output directory, check the target device ABI (`adb -s DEVICE_SERIAL shell getprop ro.product.cpu.abilist`, e.g. `armeabi-v7a` on 32-bit Chromecast with Google TV), and deploy the matching APK:

```sh
cd apps/android-tv/app/build/outputs/apk/release
sha256sum -c app-armeabi-v7a-release.apk.sha256 app-arm64-v8a-release.apk.sha256
adb devices
adb -s DEVICE_SERIAL install -r app-armeabi-v7a-release.apk
```

A debug-signed installation cannot be upgraded by a different release key. Confirm the release certificate, then uninstall the debug package (this clears local app settings and connection credentials) only if necessary, and install the signed APK. Server-side data remains intact. Subsequent releases signed by the same key support in-place updates. Test remote navigation, playback, reconnection and YouTube on the physical device. Do not distribute unsigned or debug APKs as releases.

If Google Play publication is desired later, build a signed AAB and enroll in Play App Signing; the Play Console production track, store listing and applicable testing/review requirements are separate. See [Android signing](https://developer.android.com/studio/publish/app-signing) and [command-line build](https://developer.android.com/build/building-cmdline).

## IPTV packet capture and analysis

Capture only traffic from your own authorized devices/accounts. Raw captures, extracted credentials and identifiable messaging stay private and out of Git.

### Sanitized Stalker protocol references

Anonymized, sanitized protocol references extracted from private baseline captures live under `docs/reference/stalker/`. Both documents separate observed wire behavior (headers, parameter order, response envelopes, schemas, and timing/concurrency measurements) from inferred Media Hub strategies:

- [StbEmu anonymized Stalker protocol reference](reference/stalker/stbemu-protocol-reference.md) — portal shell redirect bootstrap, `prehash` authentication, bulk/favourite live channels, short EPG, VOD/series drill-down, playback teardown (`vod/del_link`, `vod/set_not_ended`), and `stb/log` telemetry.
- [OTT Navigator anonymized Stalker protocol reference](reference/stalker/ott-navigator-protocol-reference.md) — direct API handshake/profile flow, warm handshake epochs, category-scoped VOD pagination, bulk vs per-channel EPG fallback ordering, series traversal, and concurrent request profiles.

Use only these sanitized documents or synthetic fixtures for regression comparisons; keep raw PCAPs (`captures/`, `capture/`) private and out of Git.

`capture-iptv.sh` captures and analyzes OTT Navigator or STBEmu traffic on a non-rooted Android TV. It uses ADB to control PCAPdroid's VPN capture API, then runs Tshark and extracts observed Stalker Portal protocol parameters. No `su`, `adb root`, device-side `tcpdump`, or manual PCAPdroid start/stop operation is required.

### 1. Workspace layout

Existing repository layout:

```text
workspace-root/
├── scripts/
│   ├── capture-iptv.sh
│   └── (see this development reference)
└── captures/                         # generated, not committed
    ├── ottnav/
    │   └── YYYYMMDD_HHMMSS_XXXXXX/
    └── stbemu/
        └── YYYYMMDD_HHMMSS_XXXXXX/
```

Run commands in this guide **from the workspace root**:

```bash
chmod +x scripts/capture-iptv.sh
./scripts/capture-iptv.sh --help
```

The default capture root is `$PWD/captures`, where `$PWD` is the working directory when the script is invoked, not the location of the script. Each capture or offline analysis gets a fresh timestamped directory with a random suffix under its target. Existing runs are not overwritten. A failed run may leave partial output for troubleshooting.

Use `--output DIR` to override the capture root. Relative paths are resolved from the current working directory. The target and unique run subdirectories are still appended.

### 2. Prerequisites

The script checks host commands and prints installation instructions if any are missing. It does not install dependencies or require `sudo` itself.

#### Debian / Ubuntu

```bash
sudo apt update
sudo apt install adb tshark wireshark-common python3 gawk coreutils grep
```

#### Arch Linux

```bash
sudo pacman -Syu --needed android-tools wireshark-cli python gawk coreutils grep
```

Offline analysis does not require ADB or an Android device.

#### Android TV

Install the selected IPTV application and [PCAPdroid](https://github.com/emanuele-f/PCAPdroid/releases). The script checks for PCAPdroid versionCode 89 or newer (full-payload API support; version 1.8.6 or newer recommended).

Package names:

| Application | Package |
| --- | --- |
| OTT Navigator | `studio.scillarium.ottnavigator` |
| STBEmu Free | `com.mvas.stb.emu.free` |
| STBEmu Pro | `com.mvas.stb.emu.pro` |
| PCAPdroid | `com.emanuelef.remote_capture` |

If PCAPdroid is missing, download an appropriate release APK and install it on the authorized TV:

```bash
adb install /path/to/PCAPdroid.apk
```

Android may prompt for initial VPN authorization, storage permissions, or PCAPdroid API control consent. Accept these on the TV when required. Start/stop requests are issued by ADB; there is no need to open PCAPdroid to manually start a capture. Another VPN or existing capture may prevent this workflow from running.

### 3. Pair and connect ADB

Enable Developer options and Wireless debugging on the TV. For devices supporting pairing codes, select **Pair device with pairing code**, then run:

```bash
adb pair TV_IP:PAIRING_PORT
adb connect TV_IP:CONNECTION_PORT
adb devices -l
```

Replace the placeholders with actual values shown on the TV. The pairing and connection ports are normally different. Enter the pairing code when prompted. A usable device must show `device`, not `offline` or `unauthorized`.

For older Android TV devices that support network debugging on port 5555, enable it and run `adb connect TV_IP:5555`. Some devices require authorized USB debugging and `adb tcpip 5555` first. Availability varies by device. Use a trusted network and disable wireless debugging when finished.

The script automatically selects a single authorized device. If none are available, it prints connection instructions. If multiple devices are present, specify `--serial SERIAL`.

### 4. Capture traffic

```bash
./scripts/capture-iptv.sh ottnav
./scripts/capture-iptv.sh stbemu
```

Run these separately, not concurrently. Select a specific STBEmu variant when both are installed:

```bash
./scripts/capture-iptv.sh stbemu --package com.mvas.stb.emu.pro
```

Connect to an already paired device or select a connected device:

```bash
./scripts/capture-iptv.sh ottnav --connect 192.168.1.100:5555
./scripts/capture-iptv.sh stbemu --serial 192.168.1.100:5555
```

The addresses above are examples; use the TV's actual address and port. `--connect` does not perform pairing.

### Optional PCAPdroid API key

Configure an API key once in PCAPdroid's control permissions settings (if supported by the installed version). To avoid saving the key in shell history:

```bash
read -rs -p 'PCAPdroid API key: ' PCAPDROID_API_KEY
export PCAPDROID_API_KEY
echo
./scripts/capture-iptv.sh ottnav
unset PCAPDROID_API_KEY
```

An API key can reduce control consent prompts, but Android VPN authorization may still be required. Do not share the key.

### Capture sequence

The script checks dependencies, connection, application packages, and whether a capture is already active. It then stops installed IPTV apps without clearing their data, starts an app-filtered non-root capture via ADB, waits for the named capture file, launches the requested app, and prints instructions for the TV.

Use the same authorized provider and comparable actions for both apps:

1. Refresh provider data and allow portal authentication/initialization to finish.
2. Browse live TV categories and channel listings; open EPG.
3. Play one live channel for 5–10 seconds, switch to another briefly.
4. Browse VOD categories and movie details; briefly play a movie.
5. Browse series, seasons and episodes; briefly play an episode.
6. Stop playback and press Enter in the host terminal.

The script stops the target app and capture, pulls the PCAP, validates it, and runs the analysis. Captures are also retained on the device under `/sdcard/Download/PCAPdroid/`. If interrupted, the script attempts to stop the capture gracefully. Check the device and recovery path printed in the terminal if cleanup fails.

### 5. Analyze existing PCAPs

Use the same pipeline without an Android TV:

```bash
./scripts/capture-iptv.sh ottnav --analyze-only captures.ottnav/ottnav_baseline.pcap
./scripts/capture-iptv.sh stbemu --analyze-only captures.stbemu/stbemu_baseline.pcap
```

The legacy paths above are examples for older captures. Supply any existing readable PCAP path, including one inside the new `captures/` directory. The original file is copied into a fresh target run directory and not modified.

### 6. Options

| Option | Purpose |
| --- | --- |
| `--serial SERIAL` | Select an authorized ADB device. Defaults to `ANDROID_SERIAL` or automatic selection. |
| `--connect IP:PORT` | Connect to an already paired/enabled ADB endpoint. |
| `--package PACKAGE` | Select an installed variant of the requested app. |
| `--output DIR` | Override the capture root (default `$PWD/captures`). |
| `--http-port PORT` | Force HTTP dissection on an additional TCP port; repeatable. |
| `--max-stream-mib N` | Skip portal streams exceeding N MiB of TCP payload (default 8); 0 disables reconstruction. |
| `--full` | Generate verbose packet reports and export HTTP objects; can be large. |
| `--analyze-only PCAP` | Copy and analyze a pre-existing capture without ADB. |
| `--help` | Display usage. |

Examples:

```bash
./scripts/capture-iptv.sh ottnav --max-stream-mib 0
./scripts/capture-iptv.sh stbemu --max-stream-mib 32
./scripts/capture-iptv.sh ottnav --http-port 8080 --full
./scripts/capture-iptv.sh ottnav --output /path/to/private/captures
```

### 7. Analysis output

Typical run directory: `captures/ottnav/20261204_023500_aB3dE7/`.

| File or directory | Contents |
| --- | --- |
| `<target>_baseline.pcap` | Original capture or copy of offline input. |
| `protocol_params.json` | Structured observed parameters, provenance, portal endpoints, action counts. |
| `protocol_params.txt` | Human-readable parameter summary. |
| `stalker_requests.tsv`, `stalker_responses.tsv` | Recognizable portal API requests and linked responses. |
| `actions.txt`, `action_counts.txt` | Ordered actions and frequency counts. |
| `http_requests.tsv`, `http_responses.tsv` | Plaintext HTTP metadata and request fields. |
| `connections.txt`, `protocols.txt` | TCP/UDP conversations, endpoints, protocol hierarchy and traffic statistics. |
| `dns.tsv`, `tls.tsv` | Observed DNS and TLS handshake metadata. |
| `tcp_stream_sizes.tsv` | TCP payload size estimates by stream. |
| `http_stream_ids.txt`, `stalker_stream_ids.txt` | HTTP and recognized portal stream IDs. |
| `followed_stream_ids.txt`, `skipped_stream_ids.txt` | Stream reconstruction decisions. |
| `stalker_streams/`, `stalker_streams.txt` | Individual and combined ASCII portal streams (when available). |
| `profile_response_frames.txt`, `request_index.json`, `profile_response_bodies.tsv` | Response linkage and selected authentication/profile bodies (where available). |
| `capinfos.txt`, `run_info.txt` | Capture metadata and run status. |
| `analysis_errors.log`, `adb_capture.log`, `adb_launch.log` | Diagnostics; ADB logs are live-capture only. |
| `packets.txt`, `http.txt`, `http_objects/`, `http_export.log` | Optional `--full` outputs. |

The parameter extractor looks for MAC, device ID, device ID 2, serial number, STB type, hardware/software version, API version, user agent, cookies, timezone, language, authentication-related fields, and nested device metrics. It reports only values observed in recognizable plaintext requests or selected responses. The summary redacts known credential and token fields, but device IDs and MACs remain visible.

### Comparing two runs

Substitute real run directory names:

```bash
OTT_RUN=captures/ottnav/OTT_RUN_DIRECTORY
STB_RUN=captures/stbemu/STB_RUN_DIRECTORY

diff -u "$STB_RUN/action_counts.txt" "$OTT_RUN/action_counts.txt"
diff -u "$STB_RUN/protocol_params.txt" "$OTT_RUN/protocol_params.txt"
```

A nonzero `diff` exit code can simply indicate that the files differ. Compare request order, endpoints, device identity fields and profile parameters using `stalker_requests.tsv` and `protocol_params.json`.

### 8. Performance and troubleshooting

- Keep playback short. Media payloads make PCAPs large and slow to analyze.
- Tshark disables name resolution and JSON dissection to avoid expensive processing. It follows only recognized portal streams, in batches of 16, with an 8 MiB per-stream threshold by default. Multiple analysis passes still read the PCAP.
- Use `--max-stream-mib 0` if stream reconstruction is slow. Avoid `--full` unless verbose dumps and extracted objects are needed.
- If the app does not launch or capture does not start, inspect ADB logs and permission prompts on the TV. If pulling fails, inspect the named file in `/sdcard/Download/PCAPdroid/` and the terminal recovery information.
- If no Stalker requests are detected, refresh provider data, check `tls.tsv` for HTTPS, or use `--http-port` for nonstandard plaintext HTTP ports.
- If analysis fails, inspect `analysis_errors.log` and `run_info.txt`; the PCAP is retained for offline analysis.

### 9. Limitations and data privacy

PCAPdroid's VPN capture is not physical-interface packet capture. TLS decryption is intentionally disabled; HTTPS payloads cannot be read by these reports. Cached data, incomplete captures, nonstandard portal APIs and Tshark dissection limitations can cause missing parameters. Portal detection and parameter extraction are heuristic, not proof that a parameter is required. The live ADB/PCAPdroid workflow needs validation on your own TV.

Capture only your own authorized traffic. Raw files, logs, URLs and HTTP bodies may contain credentials, session tokens, device identifiers and private provider information. The summary is not guaranteed to be fully anonymized. Keep every run private.

Add this to the workspace root `.gitignore` manually:

```gitignore
/captures/
/captures.ottnav/
/captures.stbemu/
```

The last two entries cover legacy capture directories. Do not commit captures or API keys. The script does not modify Git or upload any results.
