# A2 server foundation — verification

Base: `04d2894c7ed85ac7efccd8a8749fa4ba2cf94812` (accepted A0/A1).
A2 introduces a separate Axum/Tokio composition root. See the
[manual acceptance record](#manual-acceptance-record-december-8-2026) below.

## Configuration and operation

The server uses explicit administrator-provisioned bearer tokens:
one unique client ID and 256-bit random token per account/profile grant. Two
clients may share a profile deliberately; other clients cannot select it by
passing its ID. Account aliases are configured separately from the existing
canonical SQLite account key. The server owns the portal settings and reuses
the existing provider and serialized database workers. There is one worker per
configured account; concurrent provider operations for an account receive 429.

Create a private directory (mode 0700), copy an **authorized** portal's
plaintext settings into it (not a keyring reference), and restrict both the
settings and server JSON to mode 0600. Use a copied legacy database, not the
original desktop database. Stop writers before backing up; keep the entire
database and any associated SQLite WAL/SHM files together. Use a fresh database
path for a fresh install. The existing migrations run during startup.

Example server configuration (replace the placeholder with output of
`openssl rand -hex 32`; never commit real tokens or settings):

```json
{
  "listen": "127.0.0.1:8080",
  "database": "library.sqlite",
  "accounts": [
    {"id": "home", "label": "Home", "settings": "portal.json"}
  ],
  "clients": [
    {"id": "tv", "token": "REPLACE_WITH_64_HEX_CHARACTERS", "account": "home",
     "profile": "Default"}
  ]
}
```

Optional `profile_id` must identify an existing profile in that account.
Relative paths resolve against the server configuration directory. Set `listen`
to `127.0.0.1:8080` for local access, a local interface IP and port for a
specific interface, or `0.0.0.0:8080` for all IPv4 interfaces. The server
serves plain HTTP. Use a TLS reverse proxy when sending bearer tokens over the
network. No media proxy is provided. Browser WebSocket origins are rejected;
native connections use an Authorization header. Browser/TV data integration
is deferred, not simulated.

```sh
cargo run --locked -p iptv-server -- /path/to/server.json
curl http://127.0.0.1:8080/api/v1/health
```

All routes except health require `Authorization: Bearer TOKEN`. Each token is
bound to a single client, account and profile. The administrator manages
credentials, account and profile provisioning by editing the private config
and restarting. No client can modify server-side credentials. Existing profile
IDs may be reused across restarts and migrations.

| Method | Route (prefix /api/v1) | Purpose |
| --- | --- | --- |
| GET | /health, /capabilities | Readiness and implemented features |
| GET | /portals, /profiles | Authorized account and profile |
| GET/POST | /portals/{id}/connection | Status/connect |
| GET | /categories?kind=movie | Cached categories |
| PUT | /categories | Set profile visibility for a cached category with JSON kind, id, hidden |
| POST | /catalog/refresh | JSON kind and optional category |
| POST | /catalog/sync | Queue a background refresh of the granted portal's Live TV, Movies and TV Series catalogs |
| GET | /catalog?kind=movie&limit=50 | Scoped cached rows; category, q, offset optional |
| GET | /live/adjacent?id=ID | Next visible live channel, wrapping within the current list. Accepts category or `favorites`, sort, pin_favorites, filter, and previous. |
| GET | /search?q=title | Global visible search |
| GET | /details?kind=movie&id=ID | Sanitized title details |
| GET | /epg?id=ID | Channel guide; force=true optional |
| GET/POST | /series | Cached hierarchy by id / refresh JSON id |
| GET/PUT | /watch | Entry by kind and id / set watched for a movie by id or for an episode by series catalog id, season, and episode |
| GET/PUT | /favorites | Read / set local favorite (kind, id, value) |
| GET/POST | /portal-favorites | Read / refresh JSON kind; optional toggle explicitly changes portal account favorites |
| GET | /history | Recent viewing history |
| POST | /playback | JSON kind, id; series also requires season, episode |
| GET/PUT/DELETE | /playback/{id} | Read lease / checkpoint JSON position, duration, played, finished / close |
| GET (upgrade) | /events | Native authenticated WebSocket invalidations |

Catalog entries and title details can include a resolved HTTP(S) artwork URL. Entries include the profile's `favorite` flag and the account's cached `portal_favorite` flag.

### Catalog artwork and counts

`GET /api/v1/catalog/counts?kind=live|movie|series` returns `all`, `favorites` and a map of category IDs to cached title counts. Totals use the selected profile’s exclusions and favorites. A title in multiple visible categories counts once in All. Live catalog and favorite rows expose the positive provider `channel_number` when available.

The server loads iptv-org’s public channel and logo feeds without an API key. It keeps a local index alongside the SQLite database, refreshes it daily, and retains the last good index when refresh fails. It uses an explicit catalog ID where the portal supplies one, then tries an unambiguous channel name or alias with country information when available. A match uses an active logo from the catalog. [iptv-org API](https://github.com/iptv-org/api)

The authenticated `/api/v1/artwork` endpoint uses visible catalog items to locate artwork. The browser uses the relay for portal images and matched Live TV logos, preferring portal images. The Android TV relay request is for matched logos and the app caches its direct provider artwork separately. The server caches images next to the database in `browser-artwork` (approved origins) and `public-artwork` (public HTTPS destinations), up to 128 MiB each, with a seven-day freshness window. It checks public destinations on DNS resolution and redirects, and sends no portal credentials with artwork requests.


Playback returns a signed URL, media user agent, numeric lease ID, resume
position and lease duration. These responses are not cacheable. Only the
owning client can checkpoint or close a lease. Use seconds, and send a
checkpoint at least every 30 seconds even when paused; `played` is cumulative
actual playing time. Clients can hold several leases, each with a 120-second inactivity timeout. The [portal's simultaneous-stream setting](A4-VERIFICATION.md#browser-playback-and-input) controls whether provider playback and transfers can overlap. An optional unique Idempotency-Key header on POST /playback allows a retry of the same request to recover its active lease without resolving another stream. Close a lease on stop; shutdown also releases active links using
the resolving portal. Clients never receive API cookies, credentials, or raw
catalog JSON. Signed media URLs are sensitive: do not log or store them.
Provider release is best effort, as in the shared core. A hard kill cannot
guarantee release; restart never restores an in-memory lease.

Events contain account alias, optional profile ID, topic and process-local
revision; after disconnect or a resync message refetch snapshots. Connection
status indicates last successful connection, not a continuous health check.
Account-wide portal favorites changes affect all profiles on that account;
local favorites do not.

## Verification

Run from the repository root:

```sh
cargo test --locked -p iptv-server -p iptv-core -p iptv-library -p iptv-providers
uv sync --locked
uv run --no-sync python -m unittest discover -s tests -q
cargo build --locked -p iptv-providers --example a2_protocol_probe
uv run --no-sync python tests/protocol_differential.py
cargo build --locked -p iptv-server
uv run --no-project python tests/a2_server_integration.py
```

The server suite covers account/profile isolation, cache restart, raw provider
data redaction, actual HTTP provider requests, playback link resolution,
checkpoint/resume/close, client ownership, and authenticated WebSocket
delivery and reconnect. The differential suite runs both actual provider
implementations against the same synthetic responses. Request sequence,
method, path, decoded query fields and selected headers are compared;
timestamps, random tokens and JSON formatting are normalized. Query key order is also checked in the covered operations. The standalone integration runs the manual smoke script against a real server process and synthetic Generic and MAG520 portals, including media reads and MAG520 signed-link cleanup. Byte-identical HTTP encoding, all optional provider operations and live portal compatibility are not proven.

## Manual acceptance on an authorized portal

Use the private configuration above. In one terminal start the server:

```sh
cargo run --locked -p iptv-server -- /path/to/server.json
```

In a second terminal, set the six category/title environment variables
described in [protocol verification](PROTOCOL-VERIFICATION.md#authorized-portal), then run:

```sh
uv run --no-project python tests/a2_server_smoke.py /path/to/server.json tv --media
```

This calls the real server API, refreshes live/movie/series catalogs, fetches
details and EPG, checks series hierarchy, resolves and releases live/movie/
episode links, reads a small media sample, and refreshes portal favorites
without toggling them. Omit `--media` for a catalog and link-only check. Use
`IPTV_M6_SKIP_LIVE_MEDIA=1` only to skip live link resolution. Run for each
available Generic MAG250 and MAG520 configuration. A catalog-only pass is
not playback acceptance. Use authorized accounts only, and keep credentials
and signed URLs out of verification logs.

For manual isolation, use two client grants for the same account with distinct
profiles and a third grant for another account. Compare catalog, local
favorites, resume/history and event delivery. Restart the server and confirm
the database state is retained. Confirm a wrong token returns 401, a different
account connection returns 403, and another client's lease returns 404.

## Acceptance gates and scope

CI must pass for the final implementation commit. Authorized live playback,
manual isolation and restart persistence must be verified. The existing provider
regression suite covers additional protocol regression scenarios (transient failure,
pagination, favorites and release). Differential parity is a normalized
protocol comparison, not full byte-for-byte proof. Pairing and credential
rotation UI, dynamic multi-account/profile selection, downloads/recordings,
catch-up, collections, full episode watch editing and Android TV integration
remain later-phase work; administrative provisioning is sufficient for the
standalone A2 verification. Do not start A3 until A2 is accepted.

## Validation record (December 8, 2026)

Implementation tested at `2111aa72c0af3efdc534824bffb568fde4b9e60c`.

| Check | Result |
| --- | --- |
| A2 Rust regression and server tests | 55 passed. One opt-in transfer test skipped. |
| Full Rust workspace | 57 passed. Three opt-in tests skipped. |
| Python regression | 31 passed. |
| Python/Rust protocol differential | Generic MAG250 and MAG520 fixtures passed, including query-key order. |
| Standalone server integration | Both synthetic portals passed catalog and metadata checks and live, movie and episode media reads. MAG520 signed-link cleanup passed. |
| Playback lease follow-up | A separate Generic fixture check confirmed that a matching idempotent retry returned the same lease, a changed selection returned 409, and a second client on the account received 429 until the lease closed. |
| GitHub Actions | All four A2 test steps passed. [A2 server run 48171633053](https://github.com/vm75/iptv-player/actions/runs/48171633053). |

## Manual acceptance record (December 8, 2026)

The authorized server was running on loopback with one MAG520 account and
one client grant. The smoke ran on that server. The isolation and checkpoint
checks used a disposable SQLite backup, two new profiles on the authorized
account, an additional client sharing the owner profile, and a separately
provisioned offline test account.

| Check | Status | Evidence |
| --- | --- | --- |
| API media discovery | Passed | The API supplied visible category and catalog IDs for live, movie and series. The chosen series had a complete episode hierarchy. |
| Authorized MAG520 smoke with `--media` | Passed | The repository smoke exited successfully. It refreshed the selected catalogs, fetched metadata and the live EPG, verified the series hierarchy, resolved all three playback links, read a nonempty sample from each, and refreshed portal favorites with read-only requests to the portal. |
| Smoke session cleanup and existing viewing history | Passed | All three sessions closed with zero saved progress, and the viewing-history snapshot stayed the same. Their lease IDs returned 404 after restart. The user authorized the MAG520 last-tuned channel update. |
| Authentication and account isolation | Passed | An unknown token received 401. The two provisioned accounts each received 403 for the other's connection route. The offline grant could access its own scope only, returned an empty catalog, and received 404 for the authorized account's movie even when given the other profile ID. |
| Profile and event isolation | Passed | The authorized account's profiles shared the catalog. Local favorites, resume and history stayed within the owner profile and were visible to its second client. Catalog invalidations reached the authorized account's clients. The favorite invalidation reached only clients on the owner profile. The offline account received neither event. |
| Client lease ownership and explicit cleanup | Passed | The owner read the lease and recovered it with an idempotent retry. The other clients received 404 for GET, PUT and DELETE, including the client sharing the owner profile. A same-account playback start received 429 while the lease was active. The owner's DELETE removed the lease, and a subsequent start reopened the movie at the saved 43-second position. |
| Original server restart | Passed | After an approved graceful restart, the original server returned to ready on port 8080. Grants, sampled catalogs, the series hierarchy, watch state, history and favorites matched their pre-restart snapshots. |
| Checkpoint persistence on the backup | Passed | A separate restart preserved the disposable profile's movie checkpoint, history and local favorite. The first movie lease after restart resumed at 43 seconds. |
| Active lease cleanup on shutdown | Passed | The disposable server closed the active movie session during graceful shutdown. After restart the old lease returned 404. |
| Immediate provider-side URL revocation | Failed comparison | The same expiry-bearing movie URL returned HTTP 206 before and after graceful shutdown. Media access persisted at the time of the check. The server performs provider release on a best-effort basis and exposes no acknowledgment. Provider-side release on the authorized portal remains unverified. |
| Exact equality of the combined favorites response across the smoke | Failed comparison | The endpoint combines local favorites and the portal cache that the smoke refreshes. The smoke sent no local favorite writes or portal favorite toggles. The combined snapshot is unsuitable for checking whether local favorites changed. |
| Additional live account and Generic MAG250 | Blocked | No second authorized portal identity or Generic MAG250 grant was provisioned. The offline grant exercised the server's account boundary. Prior fixture results cover both device modes. |

The documented A2 acceptance gates are satisfied for the provisioned MAG520
configuration. CI passed on the implementation commit, and the authorized
media smoke, server-side lease cleanup, isolation and restart checks passed.

**Acceptance decision:** The owner accepted A2 and merged it into main (`36a6684`). A3 may proceed. Provider-side revocation, combined favorites equality, and unprovisioned live configurations remain documented exceptions, not passed checks.
