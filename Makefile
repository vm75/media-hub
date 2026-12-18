.PHONY: test-python test-p0 test-remote run-tui run-mock run-server run-server-dev test regression apk-dev apk-install apk-release apk-emulator apk-emulator-install

DEV_APK := apps/android-tv/app/build/outputs/apk/debug/app-debug.apk
APK_INSTALL_SERIAL := $(or $(strip $(DEVICE_ID)),$(strip $(DEVICE_SERIAL)))
ADB := adb $(if $(APK_INSTALL_SERIAL),-s "$(APK_INSTALL_SERIAL)")
EMULATOR_ABI ?= x86_64
EMULATOR_APK := apps/android-tv/app/build/emulator-$(EMULATOR_ABI)/outputs/apk/debug/app-debug.apk
EMULATOR_ADB := adb $(if $(strip $(DEVICE_SERIAL)),-s "$(DEVICE_SERIAL)",-e)

run-tui:
	uv run --locked media-hub-tui

run-mock:
	cd mockup && npm run build && npm run dev

MEDIA_HUB_CONFIG ?= $(HOME)/.config/media-hub/server.json

run-server:
	npm --prefix apps/web-ui run build:browser
	cargo run --locked -p media-hub-server -- "$(MEDIA_HUB_CONFIG)"

run-server-dev:
	node apps/web-ui/run-server-dev.mjs "$(MEDIA_HUB_CONFIG)"

test:
	cargo test --locked --workspace

test-python:
	uv run --locked python -m unittest discover -s tests -q

test-p0:
	uv run --script scripts/test-a56-p0-fixture.py -v

test-remote:
	cargo build --locked -p media-hub-server
	uv run --script tests/a56_remote_integration.py -v

regression:
	bash scripts/regression.sh

apk-dev:
	npm --prefix apps/web-ui ci
	apps/android-tv/gradlew -p apps/android-tv :app:assembleDebug

apk-install:
	@test -f "$(DEV_APK)" || { echo "Run make apk-dev first"; exit 1; }
	$(ADB) install -r "$(DEV_APK)"

# Local Android Studio emulator build (Intel/AMD x86_64 or legacy x86).
apk-emulator:
	@case "$(EMULATOR_ABI)" in x86|x86_64) ;; *) echo "EMULATOR_ABI must be x86 or x86_64"; exit 1;; esac
	npm --prefix apps/web-ui ci
	apps/android-tv/gradlew -p apps/android-tv -PmediaHubEmulatorAbi=$(EMULATOR_ABI) :app:assembleDebug
	@echo "Emulator APK: $(EMULATOR_APK)"

apk-emulator-install:
	@test -f "$(EMULATOR_APK)" || { echo "Run make apk-emulator EMULATOR_ABI=$(EMULATOR_ABI) first"; exit 1; }
	$(EMULATOR_ADB) install -r "$(EMULATOR_APK)"

# Requires a private release keystore and Android SDK build-tools 36.0.0.
apk-release:
	npm --prefix apps/web-ui ci
	apps/android-tv/gradlew -p apps/android-tv -PmediaHubSplitAbis=true :app:assembleRelease
	bash scripts/sign-release-apk.sh

# Synthetic performance checks: no external portal credentials are needed.
.PHONY: test-performance test-performance-browser
test-performance:
	cargo test --locked -p media-hub-server large_catalog_progressive_sync_and_warm_reads_under_contention -- --nocapture
	cargo test --locked -p media-hub-server interrupted_scan_resumes_and_failed_warm_refresh_keeps_snapshot -- --nocapture
	cargo test --locked -p media-hub-server switching_provider_keeps_colliding_catalog_ids_and_progress_separate -- --nocapture

test-performance-browser:
	cargo build --locked -p media-hub-server
	npm --prefix apps/web-ui run build:browser
	MEDIA_HUB_PERF_FIXTURE=1 npm --prefix apps/web-ui run test:browser -- performance.spec.ts
