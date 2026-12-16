# CI

Rust CI runs on demand on Ubuntu 24.04. Choose **backend** for shared Rust service tests or **workspace** for the full Rust test suite, including GTK. The workspace scope installs GTK and GStreamer development packages. Each scope caches its build separately, and a new run cancels older runs of the same scope and ref.

```sh
gh workflow run rust.yml --ref main -f scope=backend
gh workflow run rust.yml --ref main -f scope=workspace
```

GitHub requires manually dispatched workflows to exist on the default branch (`main`). See the [repository guide](../AGENTS.md#development-and-verification) for local Rust and Python test commands and the [mockup guide](../mockup/README.md#validate) for Playwright.

Baseline run 47271497360 spent 130 seconds compiling/testing and 34 seconds installing system dependencies. A builder container is deferred until measured warm-cache workspace runs show native dependency setup is worth optimizing. No container registry credentials or new package publishing permissions are required for the current approach.

Python reference tests use the project lockfile with uv. Standard-library-only helpers run with `uv run --no-project python`; the standalone A5.6 WSS fixture uses inline dependencies and `make test-p0`. CI installs uv before invoking Python helpers. The fixture tests require OpenSSL and run in the A2 server workflow and local regression suite.

## Android TV

Gradle checks Google's Maven Central mirror for JUnit, Hamcrest and JSON test dependencies before Maven Central to reduce rate limiting on cold runners.

The Android TV workflow runs on changes to the TV host, shared UI or mockup on `main` and pull requests, and can also be dispatched manually. It runs Android JVM tests for GitHub release selection and APK integrity, assembles and lints the debug APK, publishes it and its SHA-256 in the `android-tv-debug` artifact, and runs shared UI and approved mockup Playwright checks. If parity fails, the `mockup-parity-failure` artifact contains the comparison images and metrics. Check the complete workflow conclusion before treating the APK as browser-tested. Chromecast playback, rendering, keyboard and remote acceptance are tracked in the [A3 verification record](A3-VERIFICATION.md).

## Browser client

The browser workflow builds the Rust server and production web bundle and runs Playwright against the server with a synthetic portal and generated media. Android TV keeps its APK, bridge and mockup parity checks. See [A4 verification](A4-VERIFICATION.md#build-serve-and-test) for the local commands.

## A5.5 deployment

The container smoke workflow exercises the same Compose file with Docker and rootless Podman. It uses synthetic private JSON and no real credentials. Android CI also exercises release APK signing with an ephemeral test key; never deploy that artifact. Native regression remains independent of container runtimes. See [A5.5 verification](A5.5-VERIFICATION.md).

## Container image publication

Create the Docker Hub repository `vm75/media-hub` and a read/write access token (no delete permission needed). Under GitHub repository Settings → Secrets and variables → Actions add repository variable DOCKERHUB_USERNAME = vm75 and secret DOCKERHUB_TOKEN = the access token. GHCR uses the automatic GITHUB_TOKEN with packages: write permission; link the package to this repository if an existing package blocks the push. Choose package/repository visibility explicitly on each registry. Never add registry credentials to .env or the image. The publishing workflow runs on pushed version tags matching the committed VERSION file (vMAJOR.MINOR.PATCH), on commits already in main. Manual dispatch is also supported when an existing version tag is selected (for example, when a tag was created by GitHub Actions and its push event does not start another workflow). Branch pushes, PRs and dispatch on a branch cannot publish. It tests the backend, builds/signs the per-ABI Android release APKs, runs the Docker smoke test, publishes Linux amd64 images to both registries, then attaches the APKs and SHA-256 files to the GitHub Release. See [release procedure](RELEASE.md). Verify both registry tags and download/verify the APK before deployment.

Android verification and tagged release builds use Gradle's Actions cache and retry dependency HTTP 429 failures up to twice with increasing delays. No lint or compilation checks are bypassed.

## Documentation-only changes

Automatic push and pull-request CI excludes changes limited to `docs/**` or Markdown files (`**/*.md`). Mixed code/configuration and documentation changes still follow each workflow's normal path filters. Manual dispatch and version-tag release publication are unchanged. A skipped workflow is not a successful test result; if a workflow becomes a required branch-protection check, review the path-filter policy because skipped required checks can remain pending.

## Release build reuse

The release job builds and loads one linux/amd64 image, exercises that exact image with `scripts/container-smoke.sh docker --prebuilt`, and then tags and pushes it to both registries. The prebuilt smoke mode disallows pulls and rebuilds, and verifies the running image ID before and after the persistence cycle. Normal `docker` and `podman` smoke invocations still build locally. Docker CI warms the shared BuildKit cache on main; backend CI warms the shared Rust cache on main so subsequent version tags can restore default-branch caches (tag-only caches cannot be shared across distinct tags). PR caches are isolated by GitHub. BuildKit reuses unchanged layers; Rust source changes may invalidate the container Rust compilation layer. Neither main nor PR CI publishes images. The locally loaded single-platform image is pushed using Docker rather than a Buildx-generated manifest with attestations.
