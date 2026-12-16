# Media Hub

Media Hub is a media player for Stalker IPTV and YouTube, with a Rust server and a shared React interface for Android TV and web browsers. The browser is the desktop client.

- [Deploy the server](docs/DEPLOYMENT.md) with Docker, Podman Compose (including rootless), or native Cargo.
- [Install and configure Android TV](docs/ANDROID-TV.md) using the APKs on [GitHub Releases](https://github.com/vm75/media-hub/releases).
- [Connect an AI assistant](docs/MCP-USAGE.md) to control Android TV playback through authenticated MCP.
- [Build, test and contribute](AGENTS.md); see the [CI and regression guide](docs/CI.md).

## Documentation

- [Architecture](docs/ARCHITECTURE.md) — implemented system and component boundaries.
- [Requirements](docs/REQUIREMENTS.md) and [UI navigation](docs/UI_NAVIGATION.md) — supported product behavior.
- [Known issues](docs/KNOWN-ISSUES.md) — defects and remaining qualification checks.
- [Documentation index](docs/README.md) — deployment, development, technical reference and maintenance.

Release versioning, container publication and signed APK distribution are described in the [release procedure](docs/RELEASE.md).
