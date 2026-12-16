# TODO

The initial product is implemented and deployed. New work is incremental and unscheduled unless prioritized by the owner. Observed defects and remaining release qualification are tracked separately in [known issues](KNOWN-ISSUES.md).

## Engineering cleanup

- Remove the GTK/GStreamer reference application (`apps/desktop`), including its workspace member, dependencies, build commands, CI and documentation. Preserve the Rust backend and Python protocol reference; confirm no shared functionality or user data depends on GTK before removal.

## Protocol reference captures

- Anonymize the existing STBEmu and OTT Navigator PCAP captures and retain sanitized request/response messages as protocol reference fixtures. Keep raw PCAPs private and out of Git. Remove credentials, tokens, cookies, MAC/device/account identifiers, IPs/hostnames, signed media URLs and any personal content. Use consistent synthetic identifiers so message relationships remain intact. Preserve message sequence, methods, parameter names/order, response shapes, status/error codes, and session/playback lifecycle. Document client versions and capture scenarios where known. Review the sanitized output for secrets before committing; use only sanitized or synthetic messages for future regression comparisons.

## Optional aspirations (not committed)

- **Local Library support — indefinitely deferred.** Only reopen with explicit owner approval; Settings remain disabled in production and mockup. Existing downloads, recordings and saved-media playback are unaffected. If reopened, support multiple administrator-configured movie/TV folder roots, Jellyfin-style metadata/artwork without a Jellyfin dependency, cancellable incremental scans, stable media IDs, missing mounts/renames/symlinks and traversal protection. Reuse scoped catalog/search/playback/profile services with Range/seek support. Removing a root removes index entries only; actual file deletion requires confirmation. Re-enable settings only after backend, authorization, migrations and both-client regression/real-media validation.
- A minimal desktop wrapper only if browser playback has a demonstrated unresolved limitation; reuse the shared UI.
- External subtitle discovery, caching and language/offset controls, only if needed.

Do not implement speculative functionality as part of routine bug fixes.
