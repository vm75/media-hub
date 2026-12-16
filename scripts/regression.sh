#!/usr/bin/env bash
# Full automated regression suite for the supported server, browser and TV clients.
set -uo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." || exit 1

declare -a passed=() failed=() skipped=()

run() {
    local name=$1
    shift
    printf '\n=== %s ===\n' "$name"
    if "$@"; then
        passed+=("$name")
        return 0
    else
        local status=$?
        failed+=("$name (exit $status)")
        return 1
    fi
}

skip() {
    printf '\n=== SKIPPED: %s (%s) ===\n' "$1" "$2"
    skipped+=("$1 ($2)")
}

# Each independent stage runs even if an earlier test suite fails.
# Dependencies are checked explicitly so a failed build cannot test stale output.
run "Rust backend" cargo test --locked -p media-hub-server -p media-hub-library -p media-hub-core -p media-hub-providers
run "FFmpeg transfer integration" cargo test --locked -p media-hub-core captures_http_movie_hls_episode_and_live_recording -- --ignored
server_ready=false
if run "Server debug build" cargo build --locked -p media-hub-server --target-dir target; then
    server_ready=true
    run "Native dotenv deployment" uv run --no-project python tests/a5_5_native_env.py
    run "A5.6 production remote integration" uv run --script tests/a56_remote_integration.py -v
else
    skip "Native dotenv deployment" "server build failed"
    skip "A5.6 production remote integration" "server build failed"
fi

run "A5.6 P0 WSS fixture" uv run --script scripts/test-a56-p0-fixture.py -v

if run "Web UI dependencies" npm --prefix apps/web-ui ci; then
    browser_ready=false
    if run "Browser production build" npm --prefix apps/web-ui run build:browser; then
        browser_ready=true
    fi
    # CI mode prevents Playwright from reusing an unrelated local dev server.
    run "Shared UI Playwright" env CI=1 npm --prefix apps/web-ui test -- --output=test-results/regression/shared-ui
    if [[ $server_ready == true && $browser_ready == true ]]; then
        run "Production Chromium" env CI=1 MEDIA_HUB_BROWSER_TEST_FORMAT=mp4 npm --prefix apps/web-ui run test:browser -- --browser=chromium --output=test-results/regression/chromium
        run "Production Firefox" env -u PLAYWRIGHT_CHROMIUM_EXECUTABLE CI=1 MEDIA_HUB_BROWSER_TEST_FORMAT=webm npm --prefix apps/web-ui run test:browser -- --browser=firefox --output=test-results/regression/firefox
    else
        skip "Production Chromium" "server or browser build failed"
        skip "Production Firefox" "server or browser build failed"
    fi
    run "Android debug APK and lint" apps/android-tv/gradlew -p apps/android-tv :app:assembleDebug :app:testDebugUnitTest :app:lintDebug
else
    skip "Browser production build" "npm ci failed"
    skip "Shared UI Playwright" "npm ci failed"
    skip "Production Chromium" "npm ci failed"
    skip "Production Firefox" "npm ci failed"
    skip "Android debug APK and lint" "npm ci failed"
fi

printf '\n=== Regression summary ===\n'
for name in "${passed[@]}"; do printf 'PASS  %s\n' "$name"; done
for name in "${failed[@]}"; do printf 'FAIL  %s\n' "$name"; done
for name in "${skipped[@]}"; do printf 'SKIP  %s\n' "$name"; done
printf '\n%d passed, %d failed, %d skipped (stages)\n' "${#passed[@]}" "${#failed[@]}" "${#skipped[@]}"
if (( ${#failed[@]} || ${#skipped[@]} )); then
    exit 1
fi
