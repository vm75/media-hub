# TODO

The initial product is implemented and deployed. New work is incremental and unscheduled unless prioritized by the owner. Observed defects are tracked in [known issues](KNOWN-ISSUES.md); release qualification is covered in the [development reference](DEVELOPMENT.md#physical-and-performance-qualification).

## Optional aspirations (not committed)

- **Local Library support — indefinitely deferred.** Only reopen with explicit owner approval; Settings remain disabled in production and mockup. Existing downloads, recordings and saved-media playback are unaffected. If reopened, support multiple administrator-configured movie/TV folder roots, Jellyfin-style metadata/artwork without a Jellyfin dependency, cancellable incremental scans, stable media IDs, missing mounts/renames/symlinks and traversal protection. Reuse scoped catalog/search/playback/profile services with Range/seek support. Removing a root removes index entries only; actual file deletion requires confirmation. Re-enable settings only after backend, authorization, migrations and both-client regression/real-media validation.
- A minimal desktop wrapper only if browser playback has a demonstrated unresolved limitation; reuse the shared UI.
- External subtitle discovery, caching and language/offset controls, only if needed.

Do not implement speculative functionality as part of routine bug fixes.
