# Repository guide

Media Hub is a media player with Stalker IPTV support and [Android TV](docs/ANDROID-TV.md) and [browser](docs/A4-VERIFICATION.md) clients. The Rust workspace contains a UI-independent backend and a GTK/GStreamer reference client. The browser is the desktop client; develop common features in the shared React UI for both production clients. A desktop wrapper is conditional on unresolved browser playback compatibility and must reuse the UI. The Python/Textual client remains runnable as a protocol and behavior reference. See the [Android TV-first implementation plan](docs/ANDROID-TV-FIRST-IMPLEMENTATION.md) for current architecture and [roadmap](docs/ROADMAP.md) for sequencing. See [known issues](docs/KNOWN-ISSUES.md).

## Required engineering principles

- **KISS (Keep It Simple).** Use the simplest design that meets the current requirements. Follow existing conventions and keep changes focused. Introduce abstractions, dependencies, or configuration only when they solve a concrete problem in the current task.
- **YAGNI (You Aren’t Gonna Need It).** Implement only what the task and current requirements call for. Leave speculative features, extension points, and unrelated refactors out of the change.
- **DRY (Don’t Repeat Yourself).** Give each shared rule, invariant, and documented fact one authoritative home. Search for existing logic before adding any. Reuse code when it represents the same behavior and can change for the same reason. Keep coincidentally similar behavior independent when sharing would add coupling or complexity.

## Repository map

| Path | Responsibility |
| --- | --- |
| `crates/media-hub-providers/` | Stalker transport and request profiles |
| `crates/media-hub-library/` | SQLite schema, migrations, and library queries |
| `crates/media-hub-core/` | Shared application services and typed commands and events |
| `crates/media-hub-server/` | Standalone Axum/Tokio server (A2 accepted) |
| `apps/web-ui/` | Shared React UI, fixtures and client contracts |
| `apps/android-tv/` | Kotlin TV host and Media3 playback |
| `apps/desktop/` | GTK/GStreamer reference only |
| `mockup/` | Approved interactive UI baseline and Playwright visual and workflow tests |
| `src/media_hub_tui/` and `tests/` | Python/Textual client and its unit tests |

Start with targeted searches and read the docs relevant to the change. Keep protocol and library logic UI-independent. Use the shared core interfaces for frontend behavior and keep GTK and GStreamer in the desktop app. Preserve existing user data across schema migrations. Use fixtures with redacted secrets and identifiers, and use authorized portal accounts for live verification.

## Development and verification

- Run the [browser production tests](docs/A4-VERIFICATION.md#build-serve-and-test) and Android/shared UI checks for common changes. Do not duplicate production UI screens per platform. Update the known-issues backlog when new issues are identified.

- Follow the [Android TV guide](docs/ANDROID-TV.md) to build the APK and the [verification record](docs/A0-A1-VERIFICATION.md#re-run-checks) to test the shared UI.
- See [A2 verification](docs/A2-VERIFICATION.md) for server and differential checks; A2 is accepted for the provisioned MAG520 configuration; see the recorded exceptions.
- Run Rust backend tests with `cargo test --locked -p media-hub-core -p media-hub-library -p media-hub-providers`.
- Run `cargo test --locked --workspace` for GTK reference or cross-workspace changes. See the native prerequisites and launch instructions in [Desktop](docs/DESKTOP.md).
- Use `uv` for Python development, scripts and tests; do not create manual virtual environments or use `pip install`. Run the reference client with `uv run --locked media-hub-tui`, and its tests with `make test-python`. Keep project dependencies in `pyproject.toml` and `uv.lock`; use inline script metadata for standalone dependency-bearing tools (for example, `make test-p0`). Use `uv run --no-project python` for standard-library-only helpers.

Before finishing, run the checks relevant to the change, review the diff for scope and unintended effects, and report any checks you could not complete.

## Keep documentation in sync

For every change, check whether it affects documented behavior, commands, configuration, requirements, or status. Update the affected documentation in the same change. Verify commands, examples, and links against the resulting implementation and configuration. Link to the authoritative document when several pages need the same information. Keep docs unchanged when their contents remain accurate.

| What changed | Where to update it |
| --- | --- |
| Project overview or basic usage | [README](README.md) |
| Agent workflow, commands, or repository layout | [AGENTS.md](AGENTS.md) |
| Component boundaries or data flow | [Architecture](docs/ARCHITECTURE.md) |
| SQLite schema, migrations, or persistence behavior | [Database](docs/DATABASE.md) |
| Stalker compatibility or provider behavior | [Protocol](docs/PROTOCOL.md) |
| Android TV setup, behavior or device acceptance | [Android TV](docs/ANDROID-TV.md) and [A3 verification](docs/A3-VERIFICATION.md) |
| GTK reference setup or behavior | [Desktop](docs/DESKTOP.md) |
| CI setup or test scopes | [CI](docs/CI.md) |
| Product requirements, milestone status, or acceptance steps | [Requirements](docs/REQUIREMENTS.md), [Roadmap](docs/ROADMAP.md), or the relevant milestone verification document in `docs/` |
