# Media Hub

Media Hub is a media player with Stalker IPTV support, a Rust server and one shared React interface for Android TV and browsers. The browser is the desktop client; GTK/GStreamer and Python/Textual are retained only as runnable references. A0–A4, A5.1–A5.4, A5.6 and A5.7 are accepted; A5.8 Local Library is deferred indefinitely. See the [roadmap](docs/ROADMAP.md) for remaining release qualification. A5.2a adds parental controls, Watch Next controls and unified favorites; see its [verification record](docs/A5.2a-VERIFICATION.md). The [Android TV-first plan](docs/ANDROID-TV-FIRST-IMPLEMENTATION.md) uses the [interactive mockup](mockup/README.md) as its UI baseline.

- Deploy the Rust server and browser with [Docker or Podman Compose, or native Cargo](docs/DEPLOYMENT.md).
- Connect local assistants to Android TV using the [MCP bearer authentication guide](docs/MCP-USAGE.md) (A5.6 accepted; remaining release checks tracked under A6).
- Build and install the Android TV APK using the [Android TV guide](docs/ANDROID-TV.md), or follow [release APK signing and Google OAuth production](docs/ANDROID-RELEASE.md).
- Install [uv](https://docs.astral.sh/uv/getting-started/installation/) for Python tools. Run the reference with `uv run --locked media-hub-tui`, its tests with `make test-python`, and the A5.6 fixture tests with `make test-p0` (requires OpenSSL).
- Run GTK with `cargo run --locked -p media-hub-desktop` after installing the [desktop prerequisites](docs/DESKTOP.md).
- Run all supported-client automated regression suites with `make regression` (Rust, FFmpeg, native deployment, P0 fixture, shared UI, Chromium, Firefox, Android APK/lint). See [regression prerequisites and details](docs/A5.2-VERIFICATION.md#verification-commands).
- Run the Rust backend tests with `cargo test --locked -p media-hub-core -p media-hub-library -p media-hub-providers`. With the desktop build dependencies installed, use `cargo test --locked --workspace` for the full Rust suite.

See the [requirements](docs/REQUIREMENTS.md), [current architecture](docs/ARCHITECTURE.md), [database](docs/DATABASE.md), [roadmap](docs/ROADMAP.md), and [protocol migration status](docs/PROTOCOL.md).

Build and serve the browser client using the [A4 verification guide](docs/A4-VERIFICATION.md#build-serve-and-test). See the [known issues](docs/KNOWN-ISSUES.md). A desktop wrapper is conditional on unresolved browser playback limitations, not a planned separate interface.

Release versioning, container publishing and signed APK distribution: [release procedure](docs/RELEASE.md).
