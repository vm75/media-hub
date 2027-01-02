# Media Hub

Media Hub is a self-hosted TV platform for Android TV and web browsers, designed to be simple and consistent to use across devices. It brings media from multiple sources into one Rust server and shared React interface, using the browser as the desktop client. Use only your own authorized media sources.

## Features

- **Unified Home** — Continue Watching, Watch Next, and quick access to live channels, movies, and TV shows across sources.
- **Live TV & Catch-up** — Channel browsing, electronic program guides (EPG), fast channel switching, and catch-up playback where supported.
- **Profiles & Personalization** — Multiple profiles with isolated favourites, watch history, watched state, and PIN-protected parental controls.
- **Designed for TV & Desktop** — One shared UI built for Android TV remotes, keyboards, desktop browsers, and mobile screens.
- **Fast Browsing & Search** — Cached catalogs, grid and list views, sorting, pinned favourites, category filtering, and combined search.
- **Local Library Management** — Browse read-only media folders, infer episode order from filenames, and edit movie/show details and artwork without modifying source files.
- **Downloads & Recordings** — Optional server-side downloads and recordings for supported streams.
- **Authenticated Remote Control** — Optional remote control for enrolled TV devices.

## Supported Sources

- Stalker IPTV
- YouTube
- Local library

## Getting Started

Deploy the server using Docker, rootless Podman Compose, or native Cargo. Install the signed Android TV APKs from [GitHub Releases](https://github.com/vm75/media-hub/releases).

## Documentation

- [User guide](docs/USER_GUIDE.md) — installation, deployment, operation, MCP and troubleshooting.
- [Architecture](docs/ARCHITECTURE.md) — implemented system, protocol, storage, playback and navigation decisions.
- [Development reference](docs/DEVELOPMENT.md) — build, testing, CI, releases and protocol capture.
- [Known issues](docs/KNOWN-ISSUES.md) — defects and outstanding verification.
- [TODO](docs/TODO.md) — planned maintenance and optional future work.

Contributors: follow [AGENTS.md](AGENTS.md).
