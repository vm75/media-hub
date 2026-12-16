# Repository guide

Media Hub is a media player with Stalker IPTV support and production Android TV and browser clients. The Rust workspace contains a UI-independent backend and a GTK/GStreamer reference client. The browser is the desktop client; develop common features in the shared React UI for both production clients. The Python/Textual client remains runnable as a protocol and behavior reference. See [architecture](docs/ARCHITECTURE.md), [user guide](docs/USER_GUIDE.md), [development reference](docs/DEVELOPMENT.md), [known issues](docs/KNOWN-ISSUES.md) and [TODO](docs/TODO.md).

## Required engineering principles

- **KISS (Keep It Simple).** Use the simplest design that meets the current requirements. Follow existing conventions and keep changes focused. Introduce abstractions, dependencies, or configuration only when they solve a concrete problem in the current task.
- **YAGNI (You Aren’t Gonna Need It).** Implement only what the task and current requirements call for. Leave speculative features, extension points, and unrelated refactors out of the change.
- **DRY (Don’t Repeat Yourself).** Give each shared rule, invariant, and documented fact one authoritative home. Search for existing logic before adding any. Reuse code when it represents the same behavior and can change for the same reason. Keep coincidentally similar behavior independent when sharing would add coupling or complexity.

## Development and verification

- Follow the [repository map](docs/ARCHITECTURE.md#repository-and-responsibilities) and the [development reference](docs/DEVELOPMENT.md) for build, test and release commands. Use the shared React UI for both production clients; keep the mockup aligned.
- Keep protocol and storage logic UI-independent. Preserve existing user data across schema migrations. Use synthetic/redacted fixtures and authorized portal accounts only.
- Use uv for Python scripts and tests, not pip or manually created virtual environments. Keep project dependencies locked; standalone tools use inline dependencies or `uv run --no-project python`.
- Run the checks relevant to the change, review the diff, and report any checks you could not complete. Never claim unrun tests passed.

## Documentation ownership

Update affected documentation in the same change. Preserve reusable decisions, commands and current limitations, not a new document for each feature or verification run.

| What changed | Authoritative document |
| --- | --- |
| Component boundaries, behavior, protocol, schema, navigation | [Architecture](docs/ARCHITECTURE.md) |
| Installation, configuration, operation, recovery | [User guide](docs/USER_GUIDE.md) |
| Build, tests, CI, versioning, release, capture tools | [Development reference](docs/DEVELOPMENT.md) |
| Defects and pending qualification | [Known issues](docs/KNOWN-ISSUES.md) |
| Planned or optional work | [TODO](docs/TODO.md) |

Keep links and examples accurate; leave unaffected documents alone. Historical evidence belongs in Git history/PRs. Do not reintroduce milestone or aspiration files.
