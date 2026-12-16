# Optional aspiration: Local Library support

**Deferred indefinitely.** This is not a release requirement or scheduled milestone. Settings are disabled in the production UI and mockup. Existing downloads, recordings and saved-media playback are unaffected.

If explicitly reopened:

- Let administrators configure multiple server-local folder roots, each classified as Movies or TV Shows. Support Jellyfin-style organization and existing folder metadata/artwork without requiring a Jellyfin server.
- Perform incremental, cancellable scans with durable coverage and stable media IDs. Handle unavailable mounts, duplicate roots, renames, deletions and symlinks; prevent traversal outside configured roots.
- Reuse authorized catalog, search, detail, playback and profile-watch services on both clients. Use HTTP Range, correct MIME, scoped tickets and seek support; prefer direct playback.
- Preserve user files. Removing a root only removes index entries. Require explicit confirmation for actual file deletion, and preserve existing transfer storage.
- Re-enable Settings only after real backend integration, permission checks, migration and both-client regression and real-media validation.

No implementation or timing is committed.
