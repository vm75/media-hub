# CI

Rust CI runs on demand on Ubuntu 24.04. Choose **backend** for shared Rust service tests or **workspace** for the full Rust test suite, including GTK. The workspace scope installs GTK and GStreamer development packages. Each scope caches its build separately, and a new run cancels older runs of the same scope and ref.

```sh
gh workflow run rust.yml --ref main -f scope=backend
gh workflow run rust.yml --ref main -f scope=workspace
```

GitHub requires manually dispatched workflows to exist on the default branch (`main`). See the [repository guide](../AGENTS.md#development-and-verification) for local Rust and Python test commands and the [mockup guide](../mockup/README.md#validate) for Playwright.

Baseline run 47271497360 spent 130 seconds compiling/testing and 34 seconds installing system dependencies. A builder container is deferred until measured warm-cache workspace runs show native dependency setup is worth optimizing. No container registry credentials or new package publishing permissions are required for the current approach.

Python reference tests use the project lockfile with uv. Standard-library-only helpers run with `uv run --no-project python`; the standalone remote-control WSS fixture uses inline dependencies and `make test-p0`. CI installs uv before invoking Python helpers. The fixture tests require OpenSSL and run in the server workflow and local regression suite.

## Android TV

Gradle checks Google's Maven Central mirror for JUnit, Hamcrest and JSON test dependencies before Maven Central to reduce rate limiting on cold runners.

The Android TV workflow runs for relevant pull requests to `main` (TV host, shared UI or mockup), and can also be dispatched manually. It runs Android JVM tests for GitHub release selection and APK integrity, assembles and lints the debug APK, publishes it and its SHA-256 in the `android-tv-debug` artifact, and runs shared UI and approved mockup Playwright checks. If parity fails, the `mockup-parity-failure` artifact contains the comparison images and metrics. Check the complete workflow conclusion before treating the APK as browser-tested. Chromecast playback, rendering, keyboard and remote acceptance are tracked in the [Android TV verification record](verification/ANDROID-TV.md).

## Browser client

The browser workflow builds the Rust server and production web bundle and runs Playwright against the server with a synthetic portal and generated media. Android TV keeps its APK, bridge and mockup parity checks. See [browser verification](verification/BROWSER.md#build-serve-and-test) for the local commands.

## Deployment

The container smoke workflow exercises the same Compose file with Docker and rootless Podman. It uses synthetic private JSON and no real credentials. Android CI also exercises release APK signing with an ephemeral test key; never deploy that artifact. Native regression remains independent of container runtimes. See [deployment verification](verification/DEPLOYMENT.md).

## Container image publication

Create the Docker Hub repository `vm75/media-hub` and a read/write access token (no delete permission needed). Under GitHub repository Settings → Secrets and variables → Actions add repository variable DOCKERHUB_USERNAME = vm75 and secret DOCKERHUB_TOKEN = the access token. GHCR uses the automatic GITHUB_TOKEN with packages: write permission; link the package to this repository if an existing package blocks the push. Choose package/repository visibility explicitly on each registry. Never add registry credentials to .env or the image. The publishing workflow runs on pushed version tags matching the committed VERSION file (vMAJOR.MINOR.PATCH), on commits already in main. Manual dispatch is also supported when an existing version tag is selected (for example, when a tag was created by GitHub Actions and its push event does not start another workflow). PRs and ordinary branch pushes do not publish. A VERSION-changing push to main automatically tags the exact commit and dispatches the tag publisher; dispatching the publisher on a branch cannot publish. It tests the backend, builds/signs the per-ABI Android release APKs, runs the Docker smoke test, publishes Linux amd64 images to both registries, then attaches the APKs and SHA-256 files to the GitHub Release. See [release procedure](RELEASE.md). Verify both registry tags and download/verify the APK before deployment.

Android verification and tagged release builds use Gradle's Actions cache and retry dependency HTTP 429 failures up to twice with increasing delays. No lint or compilation checks are bypassed.

## PR-only validation

Open a PR to `main` and wait for **Pull request CI / PR validation** before squash merging. There are no automatic branch-push CI runs. The PR workflow checks the synthetic merge against the base commit, selects suites with `scripts/ci-scope.py`, and requires every selected suite to pass. Documentation-only changes run the lightweight selector and gate, not the product tests. A change limited to an individual CI workflow selects its own suite and workflow lint; the manual Rust workflow selects lint only. Release workflow edits select backend, Android, container and version checks plus lint (no publishing). Shared routing or unknown workflow changes conservatively select all suites. Unknown non-documentation paths select all product suites.

Manual dispatch of `ci.yml` runs all suites and workflow lint; the individual workflows also support manual dispatch. Rust remains separately available on demand. Manual tag-triggered releases remain supported; version-changing merges to main also trigger automatic tagging and release dispatch. Run the selector tests locally with `uv run --no-project python scripts/ci-scope.py --self-test`.

### Configure GitHub

After the first PR with the new workflow has run, open repository Settings → Rules → Rulesets and create (or update) an active branch ruleset targeting `main`. Require a pull request before merging, allow squash merges, require status checks, and select the GitHub Actions check **PR validation** (shown under Pull request CI). Require branches to be up to date before merging. Block force pushes and deletions; use no bypass actors. For a solo maintainer, zero required approvals is acceptable. Remove old individual required checks from existing protection rules once the new gate is available, so deliberately skipped suites cannot block merging. Do not enable merge queue with this workflow (it does not handle merge_group). Under Settings → General → Pull Requests, enable squash merging and disable merge commits and rebase merging if enforcing the squash-only model.

Merge version bumps through the required PR gate; automatic tagging and release dispatch follow the [release procedure](RELEASE.md#cut-a-release). Do not use skip-CI commit messages for normal PRs.

## Release build reuse

The release job builds and loads one linux/amd64 image, exercises that exact image with `scripts/container-smoke.sh docker --prebuilt`, and then tags and pushes it to both registries. The prebuilt smoke mode disallows pulls and rebuilds, and verifies the running image ID before and after the persistence cycle. Normal `docker` and `podman` smoke invocations still build locally. PR caches are isolated by GitHub. With automatic main-push CI removed, release builds may have colder caches; individual main-branch CI workflows can still be dispatched manually to warm default-branch caches when useful. Tag-only caches cannot be shared across distinct tags. BuildKit reuses unchanged layers; Rust source changes may invalidate the container Rust compilation layer. PR CI and ordinary main changes do not publish images; the version-triggered publisher does. The locally loaded single-platform image is pushed using Docker rather than a Buildx-generated manifest with attestations.
