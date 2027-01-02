# TODO

- [Local Library qualification](#local-library-qualification)
- [Optional aspirations (not committed)](#optional-aspirations-not-committed)

## Local Library qualification

The Local Library redesign, filename-based episode inference, `S01E02` episode labels, and local movie/show metadata editing (**Edit details** dialog) are implemented. See [architecture](ARCHITECTURE.md#local-library) and the [user guide](USER_GUIDE.md) for current behavior, `--library-admin` authorization, API routes, and recovery notes.

Remaining qualification and test follow-ups before enabling Local Library by default for all deployments:

- Physical Android TV playback, seek, resume, remote navigation, image selection, and focus restoration qualification with authorized media.
- Two-volume read-only container deployment qualification (recreating with persistent state, disconnecting and restoring one volume).
- Browser UI tests for direct play, Home resume, and next-episode transitions across local and Stalker sources (season zero, gaps, inferred episodes, missing fields, already-numbered titles, narrow screens, and TV layouts), plus mockup alignment for the `S01E02` and **Edit details** UI changes.
- HTTP integration tests for denied/cross-account metadata edits and invalid artwork uploads.

## Optional aspirations (not committed)

- A minimal desktop wrapper only if browser playback has a demonstrated unresolved limitation; reuse the shared UI.
- External subtitle discovery, caching and language/offset controls, only if needed.

Do not implement speculative functionality as part of routine bug fixes.
