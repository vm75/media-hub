# TODO

- [Local Library qualification](#local-library-qualification)
- [Optional aspirations (not committed)](#optional-aspirations-not-committed)

## Local Library qualification

The Local Library redesign is implemented and manually validated on the browser client. See [architecture](ARCHITECTURE.md#local-library) and the [user guide](USER_GUIDE.md) for current behavior, `--library-admin` authorization, API routes, and recovery notes.

Remaining release qualification before enabling Local Library by default for all deployments:

- Physical Android TV playback, seek, resume, and remote navigation qualification with authorized media.
- Two-volume read-only container deployment qualification (recreating with persistent state, disconnecting and restoring one volume).

## Optional aspirations (not committed)

- A minimal desktop wrapper only if browser playback has a demonstrated unresolved limitation; reuse the shared UI.
- External subtitle discovery, caching and language/offset controls, only if needed.

Do not implement speculative functionality as part of routine bug fixes.
